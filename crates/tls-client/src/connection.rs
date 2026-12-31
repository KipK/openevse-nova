//! `embedded-tls` behind a gate: data passes only after the verifier accepted the server.

use embassy_futures::yield_now;
use embedded_io_async::{ErrorType, Read, Write};
use embedded_tls::{
    Aes128GcmSha256, CryptoProvider, CryptoRng, CryptoRngCore, TlsConfig, TlsContext, TlsVerifier,
};
use p256::elliptic_curve::rand_core::{Error, RngCore};
use p256::SecretKey;

use crate::verifier::Verifier;
use crate::TlsError;

/// A TLS connection over `Socket`.
///
/// # What must not be dropped
///
/// No call should be dropped before its end, in a `select` for instance: `embedded-tls` would
/// lose bytes it was reading, or use a nonce twice after a write. A connection whose
/// [`open`](Self::open), [`read`](Self::read), [`write`](Self::write) or [`flush`](Self::flush)
/// was dropped is therefore over: every later call returns [`TlsError::NotOpen`], and the socket
/// must be aborted.
///
/// # Time
///
/// No call has a time limit of its own, [`close`](Self::close) included: a server that no longer
/// answers can hold any of them. The caller sets one, and drops the call.
///
/// # Errors
///
/// The first error of any call ends the connection in the same way. The end of the stream is
/// always an error: [`TlsError::ConnectionClosed`] when the server closed in order,
/// [`TlsError::ConnectionCut`] when the socket ended without it.
pub struct TlsConnection<'a, Socket: Read + Write + 'a> {
    library: embedded_tls::TlsConnection<'a, Sharing<Socket>, Aes128GcmSha256>,
    state: State,
}

/// The library is only asked for data in `Open`, which only [`TlsConnection::open`] sets.
#[derive(PartialEq, Eq)]
enum State {
    New,
    Open,
    Over,
}

impl<'a, Socket: Read + Write + 'a> TlsConnection<'a, Socket> {
    /// `record_read_buf` bounds the records and the handshake messages that can be received.
    /// `record_write_buf` holds one record to send, up to 128 bytes of it being kept by TLS; the
    /// first message needs about 200 bytes and the name of the server.
    ///
    /// Without room for the first message, [`open`](Self::open) fails. The library also panics, in
    /// a debug build, with a `record_write_buf` of 128 bytes or less.
    pub fn new(
        socket: Socket,
        record_read_buf: &'a mut [u8],
        record_write_buf: &'a mut [u8],
    ) -> Self {
        Self {
            library: embedded_tls::TlsConnection::new(
                Sharing(socket),
                record_read_buf,
                record_write_buf,
            ),
            state: State::New,
        }
    }

    /// Does the handshake, once. Without an error, the server is the one `verifier` asks for.
    ///
    /// `now_s` is the time in seconds since 1970, `None` while the clock is not set.
    /// `fill_random` is called once, before anything is sent: it fills the bytes from a generator
    /// that cannot be guessed, or returns `false` if there is none yet. The same bytes given twice
    /// would let someone replay the answers of an earlier connection.
    pub async fn open(
        &mut self,
        verifier: &mut Verifier<'_>,
        now_s: Option<u64>,
        fill_random: fn(&mut [u8; 64]) -> bool,
    ) -> Result<(), TlsError> {
        if self.state != State::New {
            return Err(TlsError::NotOpen);
        }
        self.state = State::Over;
        verifier.start(now_s)?;
        let mut random = Drawn::new(fill_random).ok_or(TlsError::Random)?;
        // Without `enable_rsa_signatures`, a server with an RSA key would have nothing to choose.
        let mut config = TlsConfig::new().enable_rsa_signatures();
        if let Some(name) = verifier.server_name() {
            config = config.with_server_name(name);
        }
        let provider = Provider {
            random: &mut random,
            verifier: &mut *verifier,
        };
        let opened = self.library.open(TlsContext::new(&config, provider)).await;
        if let Some(refusal) = verifier.refusal() {
            return Err(refusal);
        }
        if random.overdrawn {
            return Err(TlsError::Random);
        }
        opened.map_err(translate)?;
        // The library also succeeds when the server sent no certificate, or no proof.
        if !verifier.is_proven() {
            return Err(TlsError::InvalidSignature);
        }
        self.state = State::Open;
        Ok(())
    }

    /// Reads at least one byte, unless `buf` is empty. Must not be dropped, see above.
    pub async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        if buf.is_empty() {
            return Ok(0);
        }
        self.start()?;
        let result = self.library.read(buf).await;
        self.finish(result)
    }

    /// Takes at least one byte of `buf`, unless it is empty, and returns how many. They are sent
    /// when the buffer is full, or by [`flush`](Self::flush). Must not be dropped, see above.
    pub async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        // The library would open a record with nothing in it.
        if buf.is_empty() {
            return Ok(0);
        }
        self.start()?;
        let result = self.library.write(buf).await;
        self.finish(result)
    }

    /// Sends all that was written, and flushes the socket. Must not be dropped, see above.
    pub async fn flush(&mut self) -> Result<(), TlsError> {
        self.start()?;
        let result = self.library.flush().await;
        self.finish(result)
    }

    /// Sends all that was written, then the notice that nothing follows.
    pub async fn close(mut self) -> Result<(), TlsError> {
        self.start()?;
        match self.library.close().await {
            Ok(_) => Ok(()),
            Err((_, error)) => Err(translate(error)),
        }
    }

    /// Over until [`finish`](Self::finish), so that a call dropped at any wait leaves it so.
    fn start(&mut self) -> Result<(), TlsError> {
        match core::mem::replace(&mut self.state, State::Over) {
            State::Open => Ok(()),
            State::New | State::Over => Err(TlsError::NotOpen),
        }
    }

    fn finish<T>(&mut self, result: Result<T, embedded_tls::TlsError>) -> Result<T, TlsError> {
        if result.is_ok() {
            self.state = State::Open;
        }
        result.map_err(translate)
    }
}

impl<'a, Socket: Read + Write + 'a> ErrorType for TlsConnection<'a, Socket> {
    type Error = TlsError;
}

impl<'a, Socket: Read + Write + 'a> Read for TlsConnection<'a, Socket> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, TlsError> {
        TlsConnection::read(self, buf).await
    }
}

impl<'a, Socket: Read + Write + 'a> Write for TlsConnection<'a, Socket> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, TlsError> {
        TlsConnection::write(self, buf).await
    }

    async fn flush(&mut self) -> Result<(), TlsError> {
        TlsConnection::flush(self).await
    }
}

/// Lets the other tasks run before each read. A socket that already holds the whole answer never
/// waits, and the library, which reads record by record, would compute the certificates, the proof
/// and the end of the handshake in one go.
struct Sharing<Socket>(Socket);

impl<Socket: ErrorType> ErrorType for Sharing<Socket> {
    type Error = Socket::Error;
}

impl<Socket: Read> Read for Sharing<Socket> {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize, Socket::Error> {
        yield_now().await;
        self.0.read(buf).await
    }
}

impl<Socket: Write> Write for Sharing<Socket> {
    async fn write(&mut self, buf: &[u8]) -> Result<usize, Socket::Error> {
        self.0.write(buf).await
    }

    async fn flush(&mut self) -> Result<(), Socket::Error> {
        self.0.flush().await
    }
}

fn translate(error: embedded_tls::TlsError) -> TlsError {
    use embedded_tls::TlsError as Library;
    match error {
        Library::ConnectionClosed => TlsError::ConnectionClosed,
        Library::IoError => TlsError::ConnectionCut,
        Library::Io(kind) => TlsError::Io(kind),
        Library::InsufficientSpace | Library::EncodeError => TlsError::InsufficientSpace,
        Library::HandshakeAborted(_, alert) => TlsError::Alert(alert as u8),
        Library::CryptoError => TlsError::BadRecordMac,
        Library::InvalidSignature => TlsError::InvalidSignature,
        _ => TlsError::Protocol,
    }
}

/// The random bytes of one connection, drawn before it starts, because the generator the library
/// takes cannot fail. It asks for 32 bytes that it sends, then 32 for the secret key of the
/// exchange.
struct Drawn {
    bytes: [u8; 64],
    used: usize,
    /// More was asked than drawn: the connection is refused.
    overdrawn: bool,
}

impl Drawn {
    fn new(fill_random: fn(&mut [u8; 64]) -> bool) -> Option<Self> {
        let mut bytes = [0; 64];
        if !fill_random(&mut bytes) {
            return None;
        }
        // Zero or too large, all but impossible unless the generator gave nothing: the library
        // would ask again, for ever.
        SecretKey::from_slice(bytes.split_last_chunk::<32>()?.1).ok()?;
        Some(Self {
            bytes,
            used: 0,
            overdrawn: false,
        })
    }
}

impl RngCore for Drawn {
    fn next_u32(&mut self) -> u32 {
        let mut bytes = [0; 4];
        self.fill_bytes(&mut bytes);
        u32::from_le_bytes(bytes)
    }

    fn next_u64(&mut self) -> u64 {
        let mut bytes = [0; 8];
        self.fill_bytes(&mut bytes);
        u64::from_le_bytes(bytes)
    }

    fn fill_bytes(&mut self, out: &mut [u8]) {
        for to in out {
            if let Some(byte) = self.bytes.get(self.used) {
                *to = *byte;
                self.used += 1;
            } else {
                // Not zero, which a search for a secret key would refuse for ever.
                *to = 1;
                self.overdrawn = true;
            }
        }
    }

    fn try_fill_bytes(&mut self, out: &mut [u8]) -> Result<(), Error> {
        self.fill_bytes(out);
        Ok(())
    }
}

impl CryptoRng for Drawn {}

struct Provider<'r, 'v, 'a> {
    random: &'r mut Drawn,
    verifier: &'v mut Verifier<'a>,
}

impl CryptoProvider for Provider<'_, '_, '_> {
    type CipherSuite = Aes128GcmSha256;
    /// Of a client certificate, which Nova does not have.
    type Signature = p256::ecdsa::DerSignature;

    fn rng(&mut self) -> impl CryptoRngCore {
        &mut *self.random
    }

    fn verifier(
        &mut self,
    ) -> Result<&mut impl TlsVerifier<Aes128GcmSha256>, embedded_tls::TlsError> {
        Ok(&mut *self.verifier)
    }
}
