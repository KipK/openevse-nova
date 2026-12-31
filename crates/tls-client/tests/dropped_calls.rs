//! A call dropped before its end ends the connection: `embedded-tls` cannot take it up again
//! (fact A15, documentation of `TlsConnection`).

mod common;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use common::certificates::NOW;
use common::server::{Wire, DATA};
use common::{block_on, same_random, Setup, HOST, PASSWORD};
use tls_client::{authority, TlsConnection, TlsError, Trust, Verifier};

#[derive(Debug, Clone, Copy)]
enum Call {
    Open,
    Read,
    Write,
    Flush,
}

/// Polls once, then drops, as a `select` that another branch wins.
fn poll_once<F: Future>(future: F) -> Option<F::Output> {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

#[test]
fn a_dropped_call_ends_the_connection() {
    let setup = Setup::good();
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    let trust = Trust {
        authorities: &authorities,
        certificate: None,
    };
    for dropped in [Call::Open, Call::Read, Call::Write, Call::Flush] {
        let mut wire = Wire::new(|s| {
            setup.answer(s);
            s.seal(DATA, b"hello");
        });
        // Every other call of the network waits.
        wire.slow = true;
        let mut verifier = Verifier::new(HOST, trust).unwrap();
        let (mut reception, mut emission) = ([0; 6144], [0; 260]);
        let mut connection = TlsConnection::new(&mut wire, &mut reception, &mut emission);
        if let Call::Open = dropped {
            let open = connection.open(&mut verifier, Some(NOW), same_random);
            assert_eq!(poll_once(open), None);
        } else {
            block_on(connection.open(&mut verifier, Some(NOW), same_random)).unwrap();
        }
        match dropped {
            Call::Open => {}
            Call::Read => assert_eq!(poll_once(connection.read(&mut [0; 8])), None),
            // More than the buffer holds: a record goes out inside `write`.
            Call::Write => assert_eq!(poll_once(connection.write(&[7; 200])), None),
            Call::Flush => {
                block_on(connection.write(PASSWORD)).unwrap();
                assert_eq!(poll_once(connection.flush()), None);
            }
        }
        let over = Err(TlsError::NotOpen);
        assert_eq!(block_on(connection.read(&mut [0; 8])), over, "{dropped:?}");
        assert_eq!(block_on(connection.write(PASSWORD)), over, "{dropped:?}");
        assert_eq!(block_on(connection.flush()), Err(TlsError::NotOpen));
        let again = connection.open(&mut verifier, Some(NOW), same_random);
        assert_eq!(block_on(again), Err(TlsError::NotOpen));
        assert_eq!(block_on(connection.close()), Err(TlsError::NotOpen));
    }
}
