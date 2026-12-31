#![allow(dead_code)] // Each test file uses a part of it.

pub mod certificates;
pub mod server;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use certificates::{Certificate, Key, NOW};
use server::{Session, Wire, DATA};
use tls_client::{authority, TlsConnection, TlsError, Trust, Verifier};

pub const HOST: &str = "broker.test";
pub const PASSWORD: &[u8] = b"PASSWORD";

/// Runs to the end, and counts how many times the other tasks got a turn.
pub fn block_on<F: Future>(future: F) -> (F::Output, u32) {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    for turns in 0..1_000_000 {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return (output, turns);
        }
    }
    panic!("the future never ends");
}

/// The same bytes each time, so that a session can be replayed.
pub fn same_random(random: &mut [u8; 64]) -> bool {
    random.fill(0x17);
    true
}

/// A host to reach, who is trusted for it, and the server that answers.
pub struct Setup {
    pub host: String,
    pub authorities: Vec<Vec<u8>>,
    pub certificate: Option<Vec<u8>>,
    pub now_s: Option<u64>,
    pub fill_random: fn(&mut [u8; 64]) -> bool,
    pub chain: Vec<Vec<u8>>,
    pub key: Key,
}

impl Setup {
    /// A P-256 server certificate signed by the P-256 key of the trusted authority.
    pub fn good() -> Self {
        Self::with(|_| {})
    }

    /// The same, with something changed in the server's certificate before it is signed.
    pub fn with(change: impl FnOnce(&mut Certificate)) -> Self {
        let (root_key, key) = (Key::p256(1), Key::p256(2));
        let root = Certificate::authority("Root", "Root").sign(&root_key, &root_key);
        let mut server = Certificate::server(HOST, "Root");
        change(&mut server);
        Self {
            host: HOST.into(),
            authorities: vec![root],
            certificate: None,
            now_s: Some(NOW),
            fill_random: same_random,
            chain: vec![server.sign(&key, &root_key)],
            key,
        }
    }

    /// A server behind this many intermediate authorities, all P-256.
    pub fn chain(intermediates: usize) -> Self {
        let mut setup = Self::good();
        let mut signer = Key::p256(1);
        let mut issuer = String::from("Root");
        let mut chain = Vec::new();
        for i in 0..intermediates {
            let (key, name) = (Key::p256(100 + i as u64), format!("Intermediate {i}"));
            chain.push(Certificate::authority(&name, &issuer).sign(&key, &signer));
            (signer, issuer) = (key, name);
        }
        chain.push(Certificate::server(HOST, &issuer).sign(&setup.key, &signer));
        chain.reverse();
        setup.chain = chain;
        setup
    }

    /// The answer of the good server.
    pub fn answer(&self, session: &mut Session) {
        session.server_hello();
        session.flight(&self.chain, &self.key);
    }

    pub fn run(&self, behaviour: impl FnMut(&mut Session)) -> Outcome {
        self.run_on(Wire::new(behaviour))
    }

    /// Opens, sends the password, and reads once.
    pub fn run_on(&self, mut wire: Wire<'_>) -> Outcome {
        let authorities: Vec<_> = self.authorities.iter().map(|der| der[..].into()).collect();
        let authorities: Vec<_> = authorities
            .iter()
            .map(|der| authority(der).unwrap())
            .collect();
        let trust = Trust {
            authorities: &authorities,
            certificate: self.certificate.as_deref(),
        };
        let mut verifier = Verifier::new(&self.host, trust).unwrap();
        let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
        let mut connection = TlsConnection::new(&mut wire, &mut reception, &mut emission);
        let (opened, turns) =
            block_on(connection.open(&mut verifier, self.now_s, self.fill_random));
        let mut buf = [0; 6144];
        let read = opened.and_then(|()| {
            block_on(async {
                assert_eq!(connection.write(PASSWORD).await?, PASSWORD.len());
                connection.flush().await?;
                let len = connection.read(&mut buf).await?;
                Ok(buf[..len].to_vec())
            })
            .0
        });
        if let Err(error) = &read {
            assert_ne!(*error, TlsError::NotOpen);
            // Nothing goes on after an error.
            assert_eq!(
                block_on(connection.write(b"more")).0,
                Err(TlsError::NotOpen)
            );
            assert_eq!(
                block_on(connection.read(&mut [0])).0,
                Err(TlsError::NotOpen)
            );
            assert_eq!(block_on(connection.close()).0, Err(TlsError::NotOpen));
        }
        if opened.is_ok() {
            let received = wire.session.as_mut().unwrap().received(&wire.from_client);
            assert_eq!(received, [(DATA, PASSWORD.to_vec())]);
        } else {
            // The hello, and nothing else.
            assert!(server::records(&wire.from_client).len() <= 1);
        }
        Outcome {
            opened,
            read,
            turns,
            signatures: verifier.signatures(),
        }
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub opened: Result<(), TlsError>,
    pub read: Result<Vec<u8>, TlsError>,
    pub turns: u32,
    pub signatures: u8,
}
