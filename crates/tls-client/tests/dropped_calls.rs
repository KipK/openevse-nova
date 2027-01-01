//! Calls dropped before their end, as a `select` does when another branch wins: a read, a write or a
//! flush goes on at the next call, and nothing is lost or sent twice (`m6-tls-client` 1.8, facts A15 and
//! A25). A dropped `open` ends the connection.

mod common;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use common::certificates::NOW;
use common::server::{message, Session, Wire, DATA, HANDSHAKE};
use common::{block_on, same_random, Setup, HOST, PASSWORD};
use proptest::prelude::*;
use tls_client::{authority, TlsConnection, TlsError, Trust, Verifier};

/// Drops the call after this many polls.
fn poll<F: Future>(future: F, polls: usize) -> Option<F::Output> {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    (0..polls).find_map(|_| match future.as_mut().poll(&mut context) {
        Poll::Ready(output) => Some(output),
        Poll::Pending => None,
    })
}

/// A connection over `wire` to a good server, not open yet.
fn with_connection<T>(
    setup: &Setup,
    wire: &mut Wire<'_>,
    test: impl FnOnce(&mut Verifier<'_>, TlsConnection<'_, &mut Wire<'_>>) -> T,
) -> T {
    let der = setup.authorities[0][..].into();
    let trust = Trust {
        authorities: &[authority(&der).unwrap()],
        certificate: None,
    };
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    // Small, for more records to send.
    let (mut reception, mut emission) = ([0; 6144], [0; 260]);
    let connection = TlsConnection::new(wire, &mut reception, &mut emission);
    test(&mut verifier, connection)
}

#[test]
fn a_dropped_open_ends_the_connection() {
    let setup = Setup::good();
    let opened = |polls: usize| {
        let mut wire = Wire::new(|s| setup.answer(s));
        // Every other call of the network waits.
        wire.slow = true;
        let opened = with_connection(&setup, &mut wire, |verifier, mut connection| {
            let opened = poll(connection.open(verifier, Some(NOW), same_random), polls);
            if opened.is_none() {
                let over = Err(TlsError::NotOpen);
                assert_eq!(block_on(connection.read(&mut [0; 8])), over, "{polls}");
                assert_eq!(block_on(connection.write(PASSWORD)), over, "{polls}");
                assert_eq!(block_on(connection.flush()), Err(TlsError::NotOpen));
                let again = connection.open(verifier, Some(NOW), same_random);
                assert_eq!(block_on(again), Err(TlsError::NotOpen));
                assert_eq!(block_on(connection.close()), Err(TlsError::NotOpen));
            }
            opened
        });
        if let Some(session) = &wire.session {
            session.received_no_data(&wire.from_client);
        }
        opened
    };
    let polls = (1..100).find(|polls| opened(*polls).is_some()).unwrap();
    assert!(polls > 10, "{polls}");
    assert_eq!(opened(polls), Some(Ok(())));
}

#[derive(Debug, Clone, Copy)]
enum Call {
    Read(usize),
    Write(usize),
    Flush,
}

/// What the server says: records of every size, one without data, tickets between them.
fn said(s: &mut Session, data: &[u8]) {
    let ticket = message(4, &[0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 1, 7, 0, 0]);
    let mut rest = data;
    for len in (1..).map(|i| i * 13 % 90) {
        let (now, later) = rest.split_at(len.min(rest.len()));
        s.seal(DATA, now);
        if len % 4 == 0 {
            s.seal(HANDSHAKE, &ticket);
        }
        if later.is_empty() {
            break;
        }
        rest = later;
    }
}

/// Makes `calls` again and again, each dropped after its number of polls, until 1,000 bytes have gone
/// each way. The network moves `chunk` bytes at most per call, and every other call of it waits: a call
/// polled once is dropped at each of its waits in turn.
///
/// Returns how many reads, writes and flushes were dropped.
fn exchange(chunk: usize, calls: &[(Call, usize)]) -> [u32; 3] {
    let setup = Setup::good();
    let from_server: Vec<u8> = (0..1000_u32).map(|i| (i % 251) as u8).collect();
    let from_client: Vec<u8> = (0..1000_u32).map(|i| (i % 241) as u8).collect();
    let mut wire = Wire::new(|s| {
        setup.answer(s);
        said(s, &from_server);
    });
    (wire.chunk, wire.slow) = (chunk, true);
    let mut dropped = [0; 3];
    with_connection(&setup, &mut wire, |verifier, mut connection| {
        block_on(connection.open(verifier, Some(NOW), same_random)).unwrap();
        let (mut read, mut to_write) = (Vec::new(), &from_client[..]);
        for (call, polls) in calls.iter().cycle() {
            match *call {
                Call::Read(len) if read.len() < from_server.len() => {
                    let mut buf = vec![0; len];
                    match poll(connection.read(&mut buf), *polls) {
                        Some(len) => read.extend_from_slice(&buf[..len.unwrap()]),
                        None => dropped[0] += 1,
                    }
                }
                Call::Write(len) if !to_write.is_empty() => {
                    let now = &to_write[..len.min(to_write.len())];
                    match poll(connection.write(now), *polls) {
                        Some(len) => to_write = &to_write[len.unwrap()..],
                        None => dropped[1] += 1,
                    }
                }
                Call::Flush => match poll(connection.flush(), *polls) {
                    Some(result) => result.unwrap(),
                    None => dropped[2] += 1,
                },
                _ => {}
            }
            if read.len() >= from_server.len() && to_write.is_empty() {
                break;
            }
        }
        block_on(connection.flush()).unwrap();
        assert_eq!(read, from_server);
        // The end of the stream is an error, and not a wait.
        let end = block_on(connection.read(&mut [0; 8]));
        assert_eq!(end, Err(TlsError::ConnectionCut));
    });
    assert_eq!(wire.flushed, wire.from_client.len());
    // The server opens each record with the number of its own count: one sent twice would not open.
    let received = wire.session.as_mut().unwrap().received(&wire.from_client);
    assert!(received.iter().all(|(kind, _)| *kind == DATA));
    let received: Vec<u8> = received.into_iter().flat_map(|(_, data)| data).collect();
    assert_eq!(received, from_client);
    dropped
}

#[test]
fn reads_writes_and_flushes_go_on_after_a_drop_at_any_wait() {
    for chunk in [1, 3, 7, 100, usize::MAX] {
        let calls = [(Call::Read(33), 1), (Call::Write(70), 1), (Call::Flush, 1)];
        let dropped = exchange(chunk, &calls);
        assert!(dropped.iter().all(|n| *n > 5), "{chunk} {dropped:?}");
    }
}

fn call() -> impl Strategy<Value = (Call, usize)> {
    let call = prop_oneof![
        (1..100_usize).prop_map(Call::Read),
        (1..300_usize).prop_map(Call::Write),
        Just(Call::Flush),
    ];
    (call, 1..5_usize)
}

proptest! {
    // The library looks for `src/lib.rs` next to the test, and would leave its file here.
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_order_of_dropped_calls(
        chunk in prop_oneof![1..10_usize, 1..400_usize],
        mut calls in proptest::collection::vec(call(), 0..12),
    ) {
        // So that it ends.
        calls.extend([(Call::Read(50), 1), (Call::Write(50), 1)]);
        exchange(chunk, &calls);
    }
}
