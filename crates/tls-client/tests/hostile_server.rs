//! A server that encrypts correctly and breaks one rule at a time (design D1, D1b; facts A20 and
//! A21). Each refusal first opens the same connection without the breach, so that it is refused
//! for the breach and nothing else. `Setup::run` checks that a refused server received no data,
//! and that the client will not take any.

mod common;

use common::certificates::{Certificate, Key};
use common::server::{message, Session, Wire, ALERT, CHANGE_CIPHER, DATA, HANDSHAKE};
use common::{Outcome, Setup, HOST};
use proptest::prelude::*;
use sha2::{Digest, Sha256};
use tls_client::TlsError;

/// The good session, on which every breach is built.
fn opens(setup: &Setup) -> Outcome {
    let outcome = setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"hello");
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
    outcome
}

/// The handshake does not open with this answer.
fn refused(answer: impl Fn(&Setup, &mut Session)) -> TlsError {
    let setup = Setup::good();
    opens(&setup);
    let outcome = setup.run(|s| {
        answer(&setup, s);
        s.seal(DATA, b"hello");
    });
    outcome.opened.unwrap_err()
}

/// The four messages with something changed, in one record.
fn refused_flight(change: impl Fn(&Setup, &mut Session) -> Vec<Vec<u8>>) -> TlsError {
    refused(|setup, s| {
        s.server_hello();
        let flight = change(setup, s).concat();
        s.seal(HANDSHAKE, &flight);
        s.open();
    })
}

/// The open session ends at what comes instead of data.
fn ends(more: impl Fn(&mut Session)) -> TlsError {
    let setup = Setup::good();
    opens(&setup);
    let outcome = setup.run(|s| {
        setup.answer(s);
        more(s);
        s.seal(DATA, b"hello");
    });
    assert_eq!(outcome.opened, Ok(()));
    outcome.read.unwrap_err()
}

/// Fact A20: `embedded-tls` 0.19.0 opened a connection with each of the first of these.
#[test]
fn scenario_server_that_sends_no_certificate() {
    let unproven = TlsError::Protocol;
    let error = refused_flight(|_, s| vec![s.encrypted_extensions(), s.finished()]);
    assert_eq!(error, unproven);
    // A certificate that is accepted, without the proof of its key.
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.finished(),
        ]
    });
    assert_eq!(error, unproven);
    // The proof without the certificate.
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate_verify(&setup.key),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::Protocol);
    // Nothing but the end, in clear.
    let error = refused(|_, s| {
        s.server_hello();
        let finished = s.finished();
        s.clear(HANDSHAKE, &finished);
        s.open();
    });
    assert_eq!(error, unproven);
    // An empty list of certificates, and an empty certificate.
    for chain in [vec![], vec![vec![]]] {
        let error = refused_flight(|setup, s| {
            vec![
                s.encrypted_extensions(),
                s.certificate(&chain),
                s.certificate_verify(&setup.key),
                s.finished(),
            ]
        });
        assert!(matches!(error, TlsError::Certificate(_)), "{error:?}");
    }
}

/// The count of signatures is the connection's: a second certificate message would not start it
/// again, and is refused before anything is computed.
#[test]
fn a_second_certificate() {
    let setup = Setup::good();
    for proven in [false, true] {
        let outcome = setup.run(|s| {
            s.server_hello();
            let mut flight = vec![s.encrypted_extensions(), s.certificate(&setup.chain)];
            if proven {
                flight.push(s.certificate_verify(&setup.key));
            }
            flight.push(s.certificate(&setup.chain));
            flight.push(s.certificate_verify(&setup.key));
            flight.push(s.finished());
            s.seal(HANDSHAKE, &flight.concat());
        });
        let expected = (Err(TlsError::Protocol), 1);
        assert_eq!((outcome.opened, outcome.signatures), expected);
    }
}

#[test]
fn scenario_copied_certificate() {
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.certificate_verify(&Key::p256(666)),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::InvalidSignature);
}

#[test]
fn proof_of_another_handshake() {
    // Signed for a server that said something else before.
    let error = refused_flight(|setup, s| {
        let proof = setup.key.prove(&s.to_prove());
        vec![
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.certificate_verify_with(proof),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::InvalidSignature);
}

#[test]
fn wrong_signature_scheme() {
    for scheme in [0x0503, 0x0804, 0x0401, 0x0807, 0x0203] {
        let error = refused_flight(|setup, s| {
            let (before, certificate) = (s.encrypted_extensions(), s.certificate(&setup.chain));
            let (_, signature) = setup.key.prove(&s.to_prove());
            let verify = s.certificate_verify_with((scheme, signature));
            vec![before, certificate, verify, s.finished()]
        });
        assert_eq!(error, TlsError::InvalidSignature, "{scheme:04x}");
    }
}

/// PKCS#1 v1.5 is offered for the certificates, and TLS 1.3 forbids it as the proof of the key.
#[test]
fn pkcs1_as_the_proof_of_the_key() {
    let root = Key::p256(1);
    let mut setup = Setup::good();
    setup.chain = vec![Certificate::server(HOST, "Root").sign(Key::rsa(), &root)];
    let run = |pkcs1: bool| {
        setup.run(|s| {
            s.server_hello();
            let (before, certificate) = (s.encrypted_extensions(), s.certificate(&setup.chain));
            let proof = if pkcs1 {
                Key::rsa().prove_pkcs1(&s.to_prove())
            } else {
                Key::rsa().prove(&s.to_prove())
            };
            let verify = s.certificate_verify_with(proof);
            let flight = [before, certificate, verify, s.finished()].concat();
            s.seal(HANDSHAKE, &flight);
        })
    };
    assert_eq!(run(false).opened, Ok(()));
    assert_eq!(run(true).opened, Err(TlsError::InvalidSignature));
}

/// A `close_notify` in clear is believed (fact A21): it ends the connection, as the others do.
#[test]
fn scenario_record_in_clear_in_an_open_session() {
    for (kind, data, expected) in [
        (ALERT, &[1, 0][..], TlsError::ConnectionClosed),
        (ALERT, &[2, 40], TlsError::Protocol),
        (CHANGE_CIPHER, &[1], TlsError::Protocol),
        (DATA, &[7; 50], TlsError::BadRecordMac),
    ] {
        assert_eq!(ends(|s| s.clear(kind, data)), expected, "{kind} {data:?}");
    }
}

/// Fact A21, a panic in `embedded-tls` 0.19.0: an encrypted record that holds nothing, or nothing but
/// its padding.
#[test]
fn an_empty_encrypted_record() {
    for inner in [&[][..], &[0], &[0; 50]] {
        let during_the_handshake = refused(|_, s| {
            s.server_hello();
            s.seal_inner(inner);
        });
        assert_eq!(during_the_handshake, TlsError::Protocol);
        assert_eq!(ends(|s| s.seal_inner(inner)), TlsError::Protocol);
    }
}

/// Fact A21, a panic in `embedded-tls` 0.19.0, in clear or not.
#[test]
fn a_handshake_message_in_an_open_session() {
    let extensions = message(8, &[0, 0]);
    assert_eq!(
        ends(|s| s.clear(HANDSHAKE, &extensions)),
        TlsError::Protocol
    );
    assert_eq!(ends(|s| s.seal(HANDSHAKE, &extensions)), TlsError::Protocol);
}

#[test]
fn scenario_cut_in_the_middle_of_an_answer() {
    let setup = Setup::good();
    opens(&setup);
    let outcome = setup.run(|s| setup.answer(s));
    assert_eq!(outcome.opened, Ok(()));
    assert_eq!(outcome.read, Err(TlsError::ConnectionCut));
    let outcome = setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"hello");
        s.out.pop();
    });
    assert_eq!(outcome.read, Err(TlsError::ConnectionCut));
}

#[test]
fn a_record_larger_than_the_buffer() {
    let setup = Setup::good();
    let run = |len: usize| {
        setup.run(|s| {
            setup.answer(s);
            s.seal(DATA, &vec![7; len]);
        })
    };
    // The buffer holds the content, its type and the tag.
    assert_eq!(run(6144 - 17).read, Ok(vec![7; 6144 - 17]));
    assert_eq!(run(6144 - 16).read, Err(TlsError::InsufficientSpace));
}

#[test]
fn scenario_long_chain() {
    let good = Setup::with(|server| server.padding = 4000);
    assert_eq!(opens(&good).signatures, 1);
    let long = Setup::with(|server| server.padding = 9000);
    let outcome = long.run(|s| long.answer(s));
    assert_eq!(outcome.opened, Err(TlsError::InsufficientSpace));
}

/// Fact A8: refused, and nothing worse.
#[test]
fn a_message_split_over_two_records() {
    let error = refused(|setup, s| {
        s.server_hello();
        let flight = [
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.certificate_verify(&setup.key),
            s.finished(),
        ]
        .concat();
        s.seal(HANDSHAKE, &flight[..200]);
        s.seal(HANDSHAKE, &flight[200..]);
        s.open();
    });
    assert_eq!(error, TlsError::Protocol);
}

/// The whole answer of a good server, data included.
fn stream(setup: &Setup) -> Vec<u8> {
    let mut out = Vec::new();
    setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"hello");
        out = s.out.clone();
    });
    out
}

/// The client gives the same hello each time (`random` is fixed in the tests), so an answer
/// recorded once stays good, and can be damaged afterwards.
fn replay(setup: &Setup, answer: &[u8]) -> Outcome {
    setup.run(|s| {
        // For the keys only, to read what the client sends.
        s.server_hello();
        s.flight(&setup.chain, &setup.key);
        s.out = answer.to_vec();
    })
}

#[test]
fn scenario_malformed_records_cut_at_every_byte() {
    let setup = Setup::good();
    let good = stream(&setup);
    assert_eq!(replay(&setup, &good).read, Ok(b"hello".to_vec()));
    for len in 0..good.len() {
        let read = replay(&setup, &good[..len]).read;
        assert_eq!(read, Err(TlsError::ConnectionCut), "{len}");
    }
}

#[derive(Debug, Clone)]
enum Edit {
    Remove(usize),
    Repeat(usize, usize),
    Swap(usize, usize),
    Insert(usize, u8),
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0..4_usize).prop_map(Edit::Remove),
        (0..4_usize, 0..5_usize).prop_map(|(a, b)| Edit::Repeat(a, b)),
        (0..4_usize, 0..4_usize).prop_map(|(a, b)| Edit::Swap(a, b)),
        (0..5_usize, any::<u8>()).prop_map(|(a, b)| Edit::Insert(a, b)),
    ]
}

/// The messages of a handshake, by their type.
const ORDER: [u8; 4] = [8, 11, 15, 20];

proptest! {
    // The library looks for `src/lib.rs` next to the test, and would leave its file here.
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// However the messages are mixed and spread over the records, a connection opens only after
    /// the certificate, the proof that follows it, and the end of the handshake. The library
    /// takes other messages around them.
    #[test]
    fn order_of_the_messages(
        edits in proptest::collection::vec(edit(), 0..3),
        cuts in proptest::collection::vec(any::<bool>(), 8),
    ) {
        let setup = Setup::good();
        let mut order = ORDER.to_vec();
        for edit in edits {
            let len = order.len();
            match edit {
                Edit::Remove(at) if at < len => drop(order.remove(at)),
                Edit::Repeat(from, to) if from < len => order.insert(to.min(len), order[from]),
                Edit::Swap(a, b) if a < len && b < len => order.swap(a, b),
                Edit::Insert(at, kind) => order.insert(at.min(len), kind),
                _ => {}
            }
        }
        let outcome = setup.run(|s| {
            s.check_sent = order == ORDER;
            s.server_hello();
            let mut record = Vec::new();
            for (i, kind) in order.iter().enumerate() {
                let said = match kind {
                    8 => s.encrypted_extensions(),
                    11 => s.certificate(&setup.chain),
                    15 => s.certificate_verify(&setup.key),
                    20 => s.finished(),
                    other => s.say(message(*other, &[0, 0])),
                };
                record.extend(said);
                if cuts[i % cuts.len()] {
                    s.seal(HANDSHAKE, &record);
                    record.clear();
                }
            }
            if !record.is_empty() {
                s.seal(HANDSHAKE, &record);
            }
            if order.contains(&20) {
                s.open();
            }
            s.seal(DATA, b"hello");
        });
        let proven = order.windows(2).any(|pair| pair == [11, 15]) && order.contains(&20);
        prop_assert!(outcome.opened.is_err() || proven, "{:?} {:?}", order, outcome);
        if order == ORDER {
            prop_assert_eq!(outcome.read, Ok(b"hello".to_vec()));
        }
    }

    /// Bytes of the network changed at any place never pass.
    #[test]
    fn damaged_stream(at in any::<proptest::sample::Index>(), flip in 1..=255_u8) {
        let setup = Setup::good();
        let mut answer = stream(&setup);
        let at = at.index(answer.len());
        answer[at] ^= flip;
        let read = replay(&setup, &answer).read;
        // The version of a record in clear is to be ignored (RFC 8446, section 5.1).
        prop_assert_eq!(read.is_ok(), at == 1 || at == 2, "{} {:?}", at, read);
    }

    /// Random bytes, in clear or well encrypted, as the first answer, during the handshake and
    /// in an open session.
    #[test]
    fn random_bytes(
        bytes in proptest::collection::vec(any::<u8>(), 0..300),
        kind in prop_oneof![Just(DATA), Just(HANDSHAKE), Just(ALERT), any::<u8>()],
        place in 0..6,
    ) {
        let setup = Setup::good();
        let outcome = setup.run(|s| {
            match place {
                0 => return s.out.extend(&bytes),
                1 => return s.clear(kind, &bytes),
                _ => s.server_hello(),
            }
            match place {
                2 => return s.out.extend(&bytes),
                3 => return s.seal(kind, &bytes),
                _ => s.flight(&setup.chain, &setup.key),
            }
            match place {
                4 => s.out.extend(&bytes),
                _ => s.seal(kind, &bytes),
            }
        });
        // Only data of an open session gets through.
        if place == 5 && kind == DATA && !bytes.is_empty() {
            prop_assert_eq!(outcome.read, Ok(bytes));
        } else {
            prop_assert!(outcome.read.is_err(), "{:?}", outcome);
            prop_assert_eq!(outcome.opened.is_ok(), place >= 4);
        }
    }

    /// The same inside each message, which gets past the first bytes of the parsers.
    #[test]
    fn random_content(
        which in 0..4_usize,
        bytes in proptest::collection::vec(prop_oneof![Just(0), 0..4_u8, any::<u8>()], 0..80),
    ) {
        let setup = Setup::good();
        let kind = ORDER[which];
        let outcome = setup.run(|s| {
            s.server_hello();
            let mut flight = Vec::new();
            if which > 0 {
                flight.extend(s.encrypted_extensions());
            }
            if which > 1 {
                flight.extend(s.certificate(&setup.chain));
            }
            if which > 2 {
                flight.extend(s.certificate_verify(&setup.key));
            }
            flight.extend(s.say(message(kind, &bytes)));
            s.seal(HANDSHAKE, &flight);
        });
        prop_assert!(outcome.opened.is_err());
    }
}

#[test]
fn an_alert_during_the_handshake_is_reported() {
    let error = refused(|_, s| {
        s.server_hello();
        s.seal(ALERT, &[2, 80]);
    });
    // The library tells the alert of an encrypted one apart from nothing else.
    assert_eq!(error, TlsError::Protocol);
    let error = refused(|_, s| s.clear(ALERT, &[2, 70]));
    assert_eq!(error, TlsError::Alert(70));
}

/// The library cannot answer it: the connection ends, and no second hello is sent.
#[test]
fn a_server_that_asks_for_another_hello() {
    // The random number that says so, and a curve in place of a key (RFC 8446, section 4.1.4).
    let retry = Sha256::digest(b"HelloRetryRequest").into();
    let error = refused(|setup, s| {
        let hello = s.hello_with(|hello| {
            hello.random = retry;
            hello.extensions[1] = (51, vec![0, 0x18]);
        });
        s.clear(HANDSHAKE, &hello);
        s.flight(&setup.chain, &setup.key);
    });
    assert_eq!(error, TlsError::Protocol);
}

/// As if an earlier session was resumed, which needs no certificate. Nova never offers it.
#[test]
fn a_server_that_resumes_a_session() {
    let error = refused(|_, s| {
        let hello = s.hello_with(|hello| hello.extensions.push((41, vec![0, 0])));
        s.clear(HANDSHAKE, &hello);
        let flight = [s.encrypted_extensions(), s.finished()].concat();
        s.seal(HANDSHAKE, &flight);
        s.open();
    });
    assert_eq!(error, TlsError::Protocol);
}

#[test]
fn certificates_in_clear() {
    let error = refused(|setup, s| {
        s.server_hello();
        let flight = [s.encrypted_extensions(), s.certificate(&setup.chain)].concat();
        s.clear(HANDSHAKE, &flight);
        let flight = [s.certificate_verify(&setup.key), s.finished()].concat();
        s.seal(HANDSHAKE, &flight);
        s.open();
    });
    assert_eq!(error, TlsError::Protocol);
}

/// What a good server may send before its data.
#[test]
fn tickets_and_empty_data_before_the_data() {
    let setup = Setup::good();
    let ticket = message(4, &[0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 1, 7, 0, 0]);
    let outcome = setup.run(|s| {
        setup.answer(s);
        s.seal(HANDSHAKE, &ticket);
        s.seal(DATA, b"");
        s.seal(HANDSHAKE, &ticket);
        s.seal(DATA, b"hello");
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
}

/// What the specification asks to refuse and the library passes over (`m6-tls-client` D1). Nothing of it
/// reaches the caller.
#[test]
fn records_that_are_passed_over() {
    let setup = Setup::good();
    let ticket = message(4, &[0, 0, 0, 9, 0, 0, 0, 1, 0, 0, 1, 7, 0, 0]);
    let outcome = setup.run(|s| {
        s.server_hello();
        s.seal(HANDSHAKE, b"");
        s.flight(&setup.chain, &setup.key);
        s.seal(HANDSHAKE, b"");
        s.clear(HANDSHAKE, &ticket);
        s.seal(DATA, b"hello");
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
}

/// The network cuts where it wants, and makes every other call wait.
#[test]
fn a_session_in_small_pieces() {
    let setup = Setup::good();
    for chunk in [1, 3, 100] {
        let mut wire = Wire::new(|s| {
            setup.answer(s);
            s.seal(DATA, b"hello");
        });
        (wire.chunk, wire.slow) = (chunk, true);
        assert_eq!(setup.run_on(wire).read, Ok(b"hello".to_vec()), "{chunk}");
    }
}
