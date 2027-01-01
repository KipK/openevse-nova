//! The other tasks run between two records of the server, even when its whole answer is already
//! there: the certificates, then the proof of the key, never both in one go (design D1b).

mod common;

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use common::certificates::NOW;
use common::server::{Session, Wire, DATA, HANDSHAKE};
use common::{block_on, same_random, Setup, HOST};
use tls_client::{authority, TlsConnection, Trust, Verifier};

/// Counts how many times the task is asked to run again.
#[derive(Default)]
struct Count(AtomicUsize);

impl Wake for Count {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Relaxed);
    }
}

/// How many times the opening let the other tasks run, on a socket that never waits.
fn breaks(setup: &Setup, answer: impl Fn(&mut Session)) -> usize {
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    let trust = Trust {
        authorities: &authorities,
        certificate: None,
    };
    let mut wire = Wire::new(answer);
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
    let mut connection = TlsConnection::new(&mut wire, &mut reception, &mut emission);
    let mut open = pin!(connection.open(&mut verifier, Some(NOW), same_random));
    let woken = Arc::new(Count::default());
    let waker = woken.clone().into();
    let mut context = Context::from_waker(&waker);
    for count in 0..1000 {
        if let Poll::Ready(opened) = open.as_mut().poll(&mut context) {
            opened.unwrap();
            return count;
        }
        assert_eq!(woken.0.load(Relaxed), count + 1, "the task would sleep");
    }
    panic!("the handshake never ends");
}

#[test]
fn each_record_is_handled_apart() {
    let setup = Setup::good();
    let together = breaks(&setup, |s| setup.answer(s));
    let apart = breaks(&setup, |s| {
        s.server_hello();
        let message = s.encrypted_extensions();
        s.seal(HANDSHAKE, &message);
        let message = s.certificate(&setup.chain);
        s.seal(HANDSHAKE, &message);
        let message = s.certificate_verify(&setup.key);
        s.seal(HANDSHAKE, &message);
        let message = s.finished();
        s.seal(HANDSHAKE, &message);
        s.open();
    });
    // Header and content of the two records, then of the three more.
    assert_eq!((together, apart), (4, 10));
}

/// Once the connection is open, data that is there is read by the first poll: a `select` with something
/// else that is always ready would else never read.
#[test]
fn data_that_is_there_is_read_at_once() {
    let setup = Setup::good();
    let der = setup.authorities[0][..].into();
    let trust = Trust {
        authorities: &[authority(&der).unwrap()],
        certificate: None,
    };
    let mut wire = Wire::new(|s| {
        setup.answer(s);
        s.seal(DATA, b"first");
        s.seal(DATA, b"second");
    });
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
    let mut connection = TlsConnection::new(&mut wire, &mut reception, &mut emission);
    block_on(connection.open(&mut verifier, Some(NOW), same_random)).unwrap();
    for expected in [&b"first"[..], b"second"] {
        let mut buf = [0; 16];
        let mut context = Context::from_waker(Waker::noop());
        let read = pin!(connection.read(&mut buf)).poll(&mut context);
        assert_eq!(read, Poll::Ready(Ok(expected.len())));
        assert!(buf.starts_with(expected));
    }
}
