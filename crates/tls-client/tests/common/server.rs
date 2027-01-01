//! A TLS 1.3 server that encrypts correctly and says whatever a test wants. Its key schedule is
//! written on its own, and shares no code with the client.

use std::collections::VecDeque;

use aes_gcm::{AeadInPlace, Aes128Gcm, KeyInit};
use hmac::{Hmac, Mac};
use p256_13::elliptic_curve::sec1::ToEncodedPoint;
use p256_13::{PublicKey, SecretKey};
use sha2::{Digest, Sha256};

use super::certificates::Key;

pub const CHANGE_CIPHER: u8 = 20;
pub const ALERT: u8 = 21;
pub const HANDSHAKE: u8 = 22;
pub const DATA: u8 = 23;

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).unwrap();
    parts.iter().for_each(|part| mac.update(part));
    mac.finalize().into_bytes().into()
}

fn expand(secret: &[u8], label: &str, context: &[u8], len: usize) -> Vec<u8> {
    let label = format!("tls13 {label}");
    let info = [
        &[0, len as u8, label.len() as u8],
        label.as_bytes(),
        &[context.len() as u8],
        context,
    ]
    .concat();
    // No output here is longer than one block.
    hmac(secret, &[&info, &[1]])[..len].to_vec()
}

#[derive(Clone)]
pub struct Direction {
    pub secret: Vec<u8>,
    key: Vec<u8>,
    iv: Vec<u8>,
    counter: u64,
}

impl Direction {
    fn new(secret: Vec<u8>) -> Self {
        Self {
            key: expand(&secret, "key", b"", 16),
            iv: expand(&secret, "iv", b"", 12),
            secret,
            counter: 0,
        }
    }

    fn nonce(&mut self) -> [u8; 12] {
        let mut nonce: [u8; 12] = self.iv.clone().try_into().unwrap();
        for (i, byte) in self.counter.to_be_bytes().iter().enumerate() {
            nonce[4 + i] ^= byte;
        }
        self.counter += 1;
        nonce
    }

    pub fn seal(&mut self, inner: &[u8]) -> Vec<u8> {
        let len = (inner.len() + 16) as u16;
        let header = [&[DATA, 3, 3][..], &len.to_be_bytes()].concat();
        let mut sealed = inner.to_vec();
        let tag = Aes128Gcm::new_from_slice(&self.key)
            .unwrap()
            .encrypt_in_place_detached(&self.nonce().into(), &header, &mut sealed)
            .unwrap();
        [&header[..], &sealed, &tag].concat()
    }

    fn open(&mut self, record: &[u8]) -> Option<Vec<u8>> {
        let (header, sealed) = record.split_at(5);
        let (sealed, tag) = sealed.split_at(sealed.len() - 16);
        let mut inner = sealed.to_vec();
        Aes128Gcm::new_from_slice(&self.key)
            .unwrap()
            .decrypt_in_place_detached(&self.nonce().into(), header, &mut inner, tag.into())
            .ok()?;
        Some(inner)
    }
}

pub fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    let len = (body.len() as u32).to_be_bytes();
    [&[kind], &len[1..], body].concat()
}

pub fn clear_record(kind: u8, data: &[u8]) -> Vec<u8> {
    [&[kind, 3, 3], &(data.len() as u16).to_be_bytes()[..], data].concat()
}

fn extension(kind: u16, data: &[u8]) -> Vec<u8> {
    [
        &kind.to_be_bytes()[..],
        &(data.len() as u16).to_be_bytes(),
        data,
    ]
    .concat()
}

/// The records of a client's stream.
pub fn records(mut stream: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    while stream.len() >= 5 {
        let len = 5 + usize::from(u16::from_be_bytes([stream[3], stream[4]]));
        if stream.len() < len {
            break;
        }
        let (record, rest) = stream.split_at(len);
        out.push(record.to_vec());
        stream = rest;
    }
    out
}

/// One connection, seen from the server.
pub struct Session {
    pub client_hello: Vec<u8>,
    transcript: Vec<u8>,
    handshake_secret: [u8; 32],
    pub reading: Option<Direction>,
    pub writing: Option<Direction>,
    /// The keys of the open session, the server's first.
    application: Option<(Direction, Direction)>,
    /// The client's Finished was read.
    finished: bool,
    /// What the client's Finished covers.
    finished_hash: [u8; 32],
    /// Cleared by a test that says messages after its Finished: the library's keys and Finished
    /// then cover them too, and what it sends is not for this server to read.
    pub check_sent: bool,
    /// To send.
    pub out: Vec<u8>,
}

impl Session {
    pub fn new(client_hello: &[u8]) -> Self {
        Self {
            client_hello: client_hello.to_vec(),
            transcript: client_hello.to_vec(),
            handshake_secret: [0; 32],
            reading: None,
            writing: None,
            application: None,
            finished: false,
            finished_hash: [0; 32],
            check_sent: true,
            out: Vec::new(),
        }
    }

    fn hash(&self) -> [u8; 32] {
        Sha256::digest(&self.transcript).into()
    }

    /// Adds a message to the transcript, and gives it back.
    pub fn say(&mut self, message: Vec<u8>) -> Vec<u8> {
        self.transcript.extend(&message);
        message
    }

    /// The ServerHello made of these parts, and the keys that follow from it.
    pub fn hello_with(&mut self, change: impl FnOnce(&mut Hello)) -> Vec<u8> {
        let at = self
            .client_hello
            .windows(5)
            .position(|bytes| bytes == [0, 0x17, 0, 0x41, 4])
            .unwrap();
        let peer = PublicKey::from_sec1_bytes(&self.client_hello[at + 4..at + 69]).unwrap();
        let secret = SecretKey::from_slice(&[0x42; 32]).unwrap();
        let public = secret.public_key().to_encoded_point(false);
        let mut hello = Hello {
            version: 0x0303,
            random: [0x11; 32],
            session_id: vec![],
            cipher_suite: 0x1301,
            compression: 0,
            extensions: vec![
                (43, vec![3, 4]),
                (51, [&[0, 0x17, 0, 0x41], public.as_bytes()].concat()),
            ],
        };
        change(&mut hello);
        let message = self.say(hello.encode());

        let shared = p256_13::ecdh::diffie_hellman(secret.to_nonzero_scalar(), peer.as_affine());
        let empty: [u8; 32] = Sha256::digest(b"").into();
        let early = hmac(&[0; 32], &[&[0; 32]]);
        let salt = expand(&early, "derived", &empty, 32);
        self.handshake_secret = hmac(&salt, &[shared.raw_secret_bytes()]);
        let hash = self.hash();
        let direction = |label| Direction::new(expand(&self.handshake_secret, label, &hash, 32));
        let (writing, reading) = (direction("s hs traffic"), direction("c hs traffic"));
        (self.writing, self.reading) = (Some(writing), Some(reading));
        message
    }

    pub fn server_hello(&mut self) {
        let hello = self.hello_with(|_| {});
        self.clear(HANDSHAKE, &hello);
    }

    pub fn encrypted_extensions(&mut self) -> Vec<u8> {
        self.say(message(8, &[0, 0]))
    }

    pub fn certificate(&mut self, chain: &[Vec<u8>]) -> Vec<u8> {
        let mut entries = Vec::new();
        for der in chain {
            entries.extend_from_slice(&(der.len() as u32).to_be_bytes()[1..]);
            entries.extend_from_slice(der);
            entries.extend_from_slice(&[0, 0]);
        }
        let len = (entries.len() as u32).to_be_bytes();
        self.say(message(11, &[&[0], &len[1..], &entries].concat()))
    }

    /// What the proof of the key signs.
    pub fn to_prove(&self) -> Vec<u8> {
        [
            &[0x20; 64][..],
            b"TLS 1.3, server CertificateVerify\0",
            &self.hash(),
        ]
        .concat()
    }

    pub fn certificate_verify(&mut self, key: &Key) -> Vec<u8> {
        let proof = key.prove(&self.to_prove());
        self.certificate_verify_with(proof)
    }

    pub fn certificate_verify_with(&mut self, (scheme, signature): (u16, Vec<u8>)) -> Vec<u8> {
        let len = signature.len() as u16;
        let body = [&scheme.to_be_bytes()[..], &len.to_be_bytes(), &signature].concat();
        self.say(message(15, &body))
    }

    pub fn finished(&mut self) -> Vec<u8> {
        let key = expand(&self.writing.as_ref().unwrap().secret, "finished", b"", 32);
        let body = hmac(&key, &[&self.hash()]);
        let message = self.say(message(20, &body));
        if self.application.is_some() {
            return message; // Only the first one counts.
        }

        let empty: [u8; 32] = Sha256::digest(b"").into();
        let salt = expand(&self.handshake_secret, "derived", &empty, 32);
        let master = hmac(&salt, &[&[0; 32]]);
        let hash = self.hash();
        let direction = |label| Direction::new(expand(&master, label, &hash, 32));
        self.application = Some((direction("s ap traffic"), direction("c ap traffic")));
        self.finished_hash = hash;
        message
    }

    /// From here on the server writes with the keys of the open session.
    pub fn open(&mut self) {
        self.writing = Some(self.application.as_ref().unwrap().0.clone());
    }

    /// The four messages of a good handshake, in one record.
    pub fn flight(&mut self, chain: &[Vec<u8>], key: &Key) {
        let flight = [
            self.encrypted_extensions(),
            self.certificate(chain),
            self.certificate_verify(key),
            self.finished(),
        ]
        .concat();
        self.seal(HANDSHAKE, &flight);
        self.open();
    }

    pub fn clear(&mut self, kind: u8, data: &[u8]) {
        self.out.extend(clear_record(kind, data));
    }

    pub fn seal(&mut self, kind: u8, data: &[u8]) {
        self.seal_inner(&[data, &[kind]].concat());
    }

    /// A record with this inside, the type of the content and the padding included.
    pub fn seal_inner(&mut self, inner: &[u8]) {
        // Without a ServerHello there are no keys, and no one to read it.
        if let Some(keys) = &mut self.writing {
            self.out.extend(keys.seal(inner));
        }
    }

    /// After its hello, the client sent the end of the handshake at most, or an alert.
    pub fn received_no_data(&self, sent: &[u8]) {
        let records = records(sent);
        assert_eq!(records.concat(), sent, "a record sent in part");
        let mut reading = self.reading.clone();
        for record in &records[1..] {
            if record[0] != DATA {
                assert!(matches!(record[0], ALERT | CHANGE_CIPHER), "{record:?}");
                continue;
            }
            let mut inner = reading
                .as_mut()
                .and_then(|keys| keys.open(record))
                .expect("a record that is not of the handshake");
            match inner.pop() {
                Some(HANDSHAKE) => assert_eq!(inner[0], 20, "not a Finished"),
                kind => assert_eq!(kind, Some(ALERT)),
            }
        }
    }

    /// The content of the records that the client sent after its hello, each with its type.
    pub fn received(&mut self, sent: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let records = records(sent);
        assert_eq!(records.concat(), sent, "a record sent in part");
        let after_hello = records[1..].iter();
        after_hello.filter_map(|record| self.read(record)).collect()
    }

    /// The next record of the client after its hello. The first is its Finished, which is checked.
    pub fn read(&mut self, record: &[u8]) -> Option<(u8, Vec<u8>)> {
        let keys = self.reading.as_mut().unwrap();
        let mut inner = keys.open(record).unwrap();
        let kind = inner.pop().unwrap();
        if self.finished {
            return Some((kind, inner));
        }
        let key = expand(&keys.secret, "finished", b"", 32);
        assert_eq!(kind, HANDSHAKE);
        assert_eq!(inner, message(20, &hmac(&key, &[&self.finished_hash])));
        self.reading = Some(self.application.as_ref().unwrap().1.clone());
        self.finished = true;
        None
    }
}

pub struct Hello {
    pub version: u16,
    pub random: [u8; 32],
    pub session_id: Vec<u8>,
    pub cipher_suite: u16,
    pub compression: u8,
    pub extensions: Vec<(u16, Vec<u8>)>,
}

impl Hello {
    fn encode(&self) -> Vec<u8> {
        let extensions: Vec<u8> = self
            .extensions
            .iter()
            .flat_map(|(kind, data)| extension(*kind, data))
            .collect();
        let body = [
            &self.version.to_be_bytes()[..],
            &self.random,
            &[self.session_id.len() as u8],
            &self.session_id,
            &self.cipher_suite.to_be_bytes(),
            &[self.compression],
            &(extensions.len() as u16).to_be_bytes(),
            &extensions,
        ]
        .concat();
        message(2, &body)
    }
}

type Behaviour<'s> = Box<dyn FnMut(&mut Session) + 's>;

/// The network between the client and a [`Session`], which writes all it has to say when it
/// gets the ClientHello. The stream then ends.
pub struct Wire<'s> {
    behaviour: Behaviour<'s>,
    pub session: Option<Session>,
    pub to_client: VecDeque<u8>,
    pub from_client: Vec<u8>,
    /// How much of it was there at the last flush.
    pub flushed: usize,
    /// The most bytes moved by one call.
    pub chunk: usize,
    /// Every other call has to wait.
    pub slow: bool,
    waited: bool,
}

impl<'s> Wire<'s> {
    pub fn new(behaviour: impl FnMut(&mut Session) + 's) -> Self {
        Self {
            behaviour: Box::new(behaviour),
            session: None,
            to_client: VecDeque::new(),
            from_client: Vec::new(),
            flushed: 0,
            chunk: usize::MAX,
            slow: false,
            waited: false,
        }
    }

    async fn wait(&mut self) {
        std::future::poll_fn(|_| {
            self.waited = self.slow && !self.waited;
            if self.waited {
                std::task::Poll::Pending
            } else {
                std::task::Poll::Ready(())
            }
        })
        .await;
    }
}

impl embedded_io_async::ErrorType for Wire<'_> {
    type Error = std::convert::Infallible;
}

impl embedded_io_async::Read for Wire<'_> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        self.wait().await;
        assert!(!buf.is_empty());
        let len = buf.len().min(self.chunk).min(self.to_client.len());
        for (to, from) in buf.iter_mut().zip(self.to_client.drain(..len)) {
            *to = from;
        }
        Ok(len)
    }
}

impl embedded_io_async::Write for Wire<'_> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Self::Error> {
        self.wait().await;
        assert!(!buf.is_empty());
        let len = buf.len().min(self.chunk);
        self.from_client.extend(&buf[..len]);
        if self.session.is_none() {
            if let Some(hello) = records(&self.from_client).first() {
                assert_eq!(hello[0], HANDSHAKE);
                let mut session = Session::new(&hello[5..]);
                (self.behaviour)(&mut session);
                self.to_client.extend(session.out.drain(..));
                self.session = Some(session);
            }
        }
        Ok(len)
    }

    async fn flush(&mut self) -> Result<(), Self::Error> {
        self.wait().await;
        self.flushed = self.from_client.len();
        Ok(())
    }
}
