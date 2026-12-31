//! What may be dropped (documentation of `TlsConnection`; fact A15).

mod common;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use common::certificates::NOW;
use common::server::{Wire, ALERT, DATA, HANDSHAKE};
use common::{block_on, same_random, Setup, HOST};
use tls_client::{authority, TlsConnection, TlsError, Trust, Verifier};

/// Polls once, then drops, as a `select` that another branch wins.
fn poll_once<F: Future>(future: F) -> Option<F::Output> {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    }
}

/// Opens a connection over a network that makes every other call wait, and gives it to `test`.
fn with_connection(
    wire: &mut Wire<'_>,
    setup: &Setup,
    test: impl FnOnce(&mut TlsConnection<'_, &mut Wire<'_>>),
) {
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    let trust = Trust {
        authorities: &authorities,
        certificate: None,
    };
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    // Small, for many records.
    let (mut reception, mut emission) = ([0; 6144], [0; 260]);
    let mut connection = TlsConnection::new(wire, &mut reception, &mut emission);
    block_on(connection.open(&mut verifier, Some(NOW), same_random))
        .0
        .unwrap();
    test(&mut connection);
}

#[test]
fn reads_dropped_at_every_wait() {
    let setup = Setup::good();
    let data: Vec<u8> = (0..700_u32).map(|i| (i * 7) as u8).collect();
    for chunk in [1, 2, 3, 4, 5, 6, 7, 100] {
        let mut wire = Wire::new(|s| {
            setup.answer(s);
            for part in data.chunks(123) {
                s.seal(DATA, part);
                s.seal(HANDSHAKE, &common::server::message(4, &[0; 9]));
            }
        });
        (wire.chunk, wire.slow) = (chunk, true);
        with_connection(&mut wire, &setup, |connection| {
            let (mut got, mut dropped) = (Vec::<u8>::new(), 0);
            while got.len() < data.len() {
                let mut buf = [0; 50];
                match poll_once(connection.read(&mut buf)) {
                    Some(len) => got.extend(&buf[..len.unwrap()]),
                    None => dropped += 1,
                }
            }
            assert_eq!(got, data);
            assert!(dropped > 10, "{dropped}");
        });
    }
}

#[test]
fn writes_dropped_at_every_wait() {
    let setup = Setup::good();
    let data: Vec<u8> = (0..700_u32).map(|i| (i * 11) as u8).collect();
    for chunk in [1, 2, 7, 100] {
        let mut wire = Wire::new(|s| {
            setup.answer(s);
            s.seal(DATA, b"hello");
        });
        (wire.chunk, wire.slow) = (chunk, true);
        with_connection(&mut wire, &setup, |connection| {
            let (mut left, mut dropped) = (&data[..], 0);
            while !left.is_empty() {
                match poll_once(connection.write(&left[..left.len().min(90)])) {
                    Some(len) => left = &left[len.unwrap()..],
                    None => dropped += 1,
                }
                // Something else in between, as MQTT does.
                let mut buf = [0; 8];
                let _ = poll_once(connection.read(&mut buf[..0]));
            }
            while poll_once(connection.flush()).is_none() {
                dropped += 1;
            }
            assert!(dropped > 3, "{dropped}");
            assert_eq!(block_on(connection.close()).0, Ok(()));
            assert_eq!(block_on(connection.write(b"x")).0, Err(TlsError::NotOpen));
        });
        // Every record can be decrypted, in order: none was sent in part or under a nonce used
        // before.
        let received = wire.session.as_mut().unwrap().received(&wire.from_client);
        let (close, sent) = received.split_last().unwrap();
        assert_eq!(close, &(ALERT, vec![1, 0]));
        assert!(sent.iter().all(|(kind, _)| *kind == DATA));
        let sent: Vec<u8> = sent.iter().flat_map(|(_, data)| data.clone()).collect();
        assert_eq!(sent, data);
    }
}

/// The connection is over from the first wait on, whatever was sent.
#[test]
fn close_dropped_at_every_wait() {
    let setup = Setup::good();
    for polls in 1.. {
        let mut wire = Wire::new(|s| setup.answer(s));
        (wire.chunk, wire.slow) = (10, true);
        let mut closed = false;
        with_connection(&mut wire, &setup, |connection| {
            block_on(connection.write(b"not flushed")).0.unwrap();
            {
                let mut close = pin!(connection.close());
                let mut context = Context::from_waker(Waker::noop());
                closed = (0..polls).any(|_| close.as_mut().poll(&mut context).is_ready());
            }
            let not_open = Err(TlsError::NotOpen);
            assert_eq!(block_on(connection.write(b"more")).0, not_open);
            assert_eq!(block_on(connection.read(&mut [0])).0, not_open);
            assert_eq!(block_on(connection.flush()).0, Err(TlsError::NotOpen));
            assert_eq!(block_on(connection.close()).0, Err(TlsError::NotOpen));
        });
        if closed {
            assert!(polls > 5, "{polls}");
            let received = wire.session.as_mut().unwrap().received(&wire.from_client);
            let data = (DATA, b"not flushed".to_vec());
            assert_eq!(received, [data, (ALERT, vec![1, 0])]);
            return;
        }
    }
}

#[test]
fn a_handshake_dropped_at_every_wait_is_over() {
    let setup = Setup::good();
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    let trust = Trust {
        authorities: &authorities,
        certificate: None,
    };
    for polls in 1.. {
        let mut wire = Wire::new(|s| setup.answer(s));
        (wire.chunk, wire.slow) = (100, true);
        let mut verifier = Verifier::new(HOST, trust).unwrap();
        let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
        let mut connection = TlsConnection::new(wire, &mut reception, &mut emission);
        let opened = {
            let mut open = pin!(connection.open(&mut verifier, Some(NOW), same_random));
            let mut context = Context::from_waker(Waker::noop());
            (0..polls).any(|_| open.as_mut().poll(&mut context).is_ready())
        };
        if opened {
            assert!(polls > 10, "{polls}");
            return;
        }
        assert_eq!(block_on(connection.write(b"x")).0, Err(TlsError::NotOpen));
        assert_eq!(block_on(connection.flush()).0, Err(TlsError::NotOpen));
        assert_eq!(
            block_on(connection.read(&mut [0])).0,
            Err(TlsError::NotOpen)
        );
        let again = block_on(connection.open(&mut verifier, Some(NOW), same_random)).0;
        assert_eq!(again, Err(TlsError::NotOpen));
    }
}

/// What a connection takes besides its buffers (design D4). A PC has pointers twice as large as
/// the ESP32: these are upper bounds.
#[test]
fn sizes() {
    let setup = Setup::good();
    let trust = Trust {
        authorities: &[],
        certificate: setup.certificate.as_deref(),
    };
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    let mut wire = Wire::new(|_| {});
    let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
    let mut connection = TlsConnection::new(&mut wire, &mut reception, &mut emission);
    let state = size_of_val(&connection);
    let verifier_size = size_of_val(&verifier);
    let future = size_of_val(&connection.open(&mut verifier, Some(NOW), same_random));
    println!("state {state}, verifier {verifier_size}, handshake {future}");
    assert!(state <= 256, "{state}");
    assert!(state + verifier_size + future <= 3_520, "{future}");
}
