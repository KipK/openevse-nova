//! A server that encrypts correctly and breaks one rule at a time (design D1, facts A20 to A22).
//! Each refusal first opens the same connection without the breach, so that it is refused for
//! the breach and nothing else. `Setup::run` checks that a refused server received nothing after
//! the ClientHello.

mod common;

use common::certificates::{Certificate, Key};
use common::server::{message, Session, ALERT, CHANGE_CIPHER, DATA, HANDSHAKE};
use common::{Outcome, Setup, HOST};
use proptest::prelude::*;
use tls_client::{CertificateError, TlsError};

const TICKET: u8 = 4;
const CERTIFICATE_REQUEST: u8 = 13;
const KEY_UPDATE: u8 = 24;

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

#[test]
fn a_good_server_in_every_layout_of_records() {
    let setup = Setup::good();
    // One message a record, a ChangeCipherSpec, padding.
    let outcome = setup.run(|s| {
        s.server_hello();
        s.clear(CHANGE_CIPHER, &[1]);
        let extensions = s.encrypted_extensions();
        s.seal(HANDSHAKE, &extensions);
        let certificate = s.certificate(&setup.chain);
        s.seal_inner(&[&certificate[..], &[HANDSHAKE], &[0; 100]].concat());
        let verify = s.certificate_verify(&setup.key);
        s.seal(HANDSHAKE, &verify);
        let finished = s.finished();
        s.seal(HANDSHAKE, &finished);
        s.open();
        s.seal_inner(&[b"hello", &[DATA][..], &[0; 300]].concat());
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
}

#[test]
fn extensions_a_server_may_send() {
    let setup = Setup::good();
    let outcome = setup.run(|s| {
        s.server_hello();
        let body = [&[0, 12][..], &[0, 0, 0, 0], &[0, 10, 0, 4, 0, 2, 0, 0x17]].concat();
        let extensions = s.say(message(8, &body));
        let rest = [
            s.certificate(&setup.chain),
            s.certificate_verify(&setup.key),
            s.finished(),
        ];
        s.seal(HANDSHAKE, &[extensions, rest.concat()].concat());
        s.open();
        s.seal(DATA, b"hello");
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
}

#[test]
fn scenario_server_that_sends_no_certificate() {
    let error = refused_flight(|_, s| vec![s.encrypted_extensions(), s.finished()]);
    assert_eq!(error, TlsError::UnexpectedMessage);
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate_verify(&setup.key),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
    // An empty list of certificates.
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate(&[]),
            s.certificate_verify(&setup.key),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::DecodeError);
    // An empty certificate.
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate(&[vec![]]),
            s.certificate_verify(&setup.key),
            s.finished(),
        ]
    });
    assert_eq!(error, TlsError::DecodeError);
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
    for scheme in [0x0503, 0x0804, 0x0401, 0x0807, 0x0203, 0] {
        let error = refused_flight(|setup, s| {
            let (before, certificate) = (s.encrypted_extensions(), s.certificate(&setup.chain));
            let (_, signature) = setup.key.prove(&s.to_prove());
            let verify = s.certificate_verify_with((scheme, signature));
            vec![before, certificate, verify, s.finished()]
        });
        assert_eq!(error, TlsError::IllegalParameter, "{scheme:04x}");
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
    assert_eq!(run(true).opened, Err(TlsError::IllegalParameter));
}

#[test]
fn wrong_end_of_handshake() {
    let error = refused_flight(|setup, s| {
        let mut flight = vec![
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.certificate_verify(&setup.key),
            s.finished(),
        ];
        *flight[3].last_mut().unwrap() ^= 1;
        flight
    });
    assert_eq!(error, TlsError::InvalidSignature);
    // Cut short, and empty: a comparison over what is there would accept them.
    for len in [31, 0] {
        let error = refused_flight(|setup, s| {
            let mut flight = vec![
                s.encrypted_extensions(),
                s.certificate(&setup.chain),
                s.certificate_verify(&setup.key),
                s.finished(),
            ];
            flight[3] = message(20, &flight[3][4..4 + len]);
            flight
        });
        assert_eq!(error, TlsError::InvalidSignature);
    }
}

#[test]
fn certificate_request() {
    let request = [&[0, 0, 8][..], &[0, 13, 0, 4, 0, 2, 4, 3]].concat();
    let error = |at: usize| {
        refused_flight(|setup, s| {
            let mut flight = Vec::new();
            for i in 0..4 {
                if i == at {
                    flight.push(s.say(message(CERTIFICATE_REQUEST, &request)));
                }
                flight.push(match i {
                    0 => s.encrypted_extensions(),
                    1 => s.certificate(&setup.chain),
                    2 => s.certificate_verify(&setup.key),
                    _ => s.finished(),
                });
            }
            flight
        })
    };
    assert_eq!(error(1), TlsError::ClientCertificateRequested);
    // Out of its place it is an unexpected message like any other.
    for at in [0, 2, 3] {
        assert_eq!(error(at), TlsError::UnexpectedMessage);
    }
}

#[test]
fn extensions_that_were_not_asked_for() {
    // Early data, ALPN, a raw public key, an unknown one.
    for kind in [42_u16, 16, 20, 0xaaaa] {
        let body = [&[0, 4], &kind.to_be_bytes()[..], &[0, 0]].concat();
        let error = refused_flight(|setup, s| {
            vec![
                s.say(message(8, &body)),
                s.certificate(&setup.chain),
                s.certificate_verify(&setup.key),
                s.finished(),
            ]
        });
        assert_eq!(error, TlsError::IllegalParameter);
    }
}

#[test]
fn a_message_longer_than_its_content() {
    // The byte too many is in the transcript of both sides.
    for at in 0..3 {
        let error = refused(|setup, s| {
            s.server_hello();
            let good = |s: &mut Session, i| match i {
                0 => message(8, &[0, 0]),
                1 => s.fork().certificate(&setup.chain),
                _ => s.fork().certificate_verify(&setup.key),
            };
            let mut flight = Vec::new();
            for i in 0..3 {
                let mut said = good(s, i);
                if i == at {
                    said = message(said[0], &[&said[4..], &[0]].concat());
                }
                flight.extend(s.say(said));
            }
            flight.extend(s.finished());
            s.seal(HANDSHAKE, &flight);
        });
        assert_eq!(error, TlsError::DecodeError);
    }
}

#[test]
fn anything_after_the_end_of_the_handshake_in_its_record() {
    let error = refused_flight(|setup, s| {
        vec![
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.certificate_verify(&setup.key),
            s.finished(),
            message(TICKET, &[0; 20]),
        ]
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
}

#[test]
fn server_hello_that_chooses_what_was_not_offered() {
    let share = |group: u16, key: &[u8]| {
        let len = key.len() as u16;
        [&group.to_be_bytes()[..], &len.to_be_bytes(), key].concat()
    };
    let changes: [&dyn Fn(&mut common::server::Hello); 14] = [
        &|hello| hello.version = 0x0302,
        &|hello| hello.session_id = vec![1; 32],
        &|hello| hello.cipher_suite = 0x1302,
        &|hello| hello.compression = 1,
        &|hello| hello.extensions[0].1 = vec![3, 3],
        &|hello| hello.extensions[1].1[1] = 0x1d,
        &|hello| drop(hello.extensions.remove(0)),
        &|hello| drop(hello.extensions.remove(1)),
        &|hello| hello.extensions.clear(),
        // Twice.
        &|hello| hello.extensions.push((43, vec![3, 4])),
        // A shared key that Nova never proposed.
        &|hello| hello.extensions.push((41, vec![0, 0])),
        // Not a point of the curve, and the point at infinity.
        &|hello| hello.extensions[1].1[40] ^= 1,
        &|hello| hello.extensions[1].1 = share(0x17, &[0]),
        &|hello| hello.extensions[1].1 = share(0x17, &[]),
    ];
    for (i, change) in changes.iter().enumerate() {
        let error = refused(|setup, s| {
            let hello = s.hello_with(change);
            s.clear(HANDSHAKE, &hello);
            s.flight(&setup.chain, &setup.key);
        });
        assert_eq!(error, TlsError::IllegalParameter, "{i}");
    }
}

#[test]
fn a_second_client_hello_is_not_supported() {
    let error = refused(|_, s| {
        let hello = s.hello_with(|hello| hello.extensions[1].1 = vec![0, 0x17]);
        s.clear(HANDSHAKE, &hello);
    });
    assert_eq!(error, TlsError::DecodeError);
}

#[test]
fn more_in_the_record_of_server_hello() {
    let error = refused(|setup, s| {
        let hello = s.hello_with(|_| {});
        s.clear(HANDSHAKE, &[&hello[..], &message(8, &[0, 0])].concat());
        s.flight(&setup.chain, &setup.key);
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
}

#[test]
fn the_first_answer_is_not_a_server_hello() {
    for (kind, data, expected) in [
        (DATA, &[1; 40][..], TlsError::UnexpectedMessage),
        (CHANGE_CIPHER, &[1], TlsError::UnexpectedMessage),
        (HANDSHAKE, &[], TlsError::DecodeError),
        (HANDSHAKE, &[8, 0, 0, 2, 0, 0], TlsError::UnexpectedMessage),
        (HANDSHAKE, &[2, 0, 0], TlsError::DecodeError),
        (
            HANDSHAKE,
            &[2, 0xff, 0xff, 0xff, 3, 3],
            TlsError::DecodeError,
        ),
        (ALERT, &[2, 70], TlsError::Alert(70)),
        (ALERT, &[1, 0], TlsError::ConnectionClosed),
        (ALERT, &[2], TlsError::DecodeError),
        (0, &[1], TlsError::DecodeError),
        (99, &[1], TlsError::DecodeError),
    ] {
        assert_eq!(
            refused(|_, s| s.clear(kind, data)),
            expected,
            "{kind} {data:?}"
        );
    }
}

#[test]
fn a_record_in_clear_during_the_handshake() {
    let extensions = message(8, &[0, 0]);
    for (kind, data) in [
        (HANDSHAKE, &extensions[..]),
        (ALERT, &[1, 0]),
        (ALERT, &[2, 40]),
        (CHANGE_CIPHER, &[2]),
        (CHANGE_CIPHER, &[1, 1]),
        (CHANGE_CIPHER, &[]),
        (HANDSHAKE, &[]),
    ] {
        let error = refused(|setup, s| {
            s.server_hello();
            s.clear(kind, data);
            s.flight(&setup.chain, &setup.key);
        });
        assert_eq!(error, TlsError::UnexpectedMessage, "{kind} {data:?}");
    }
    // The whole flight in clear.
    let error = refused(|setup, s| {
        s.server_hello();
        let flight = [
            s.encrypted_extensions(),
            s.certificate(&setup.chain),
            s.certificate_verify(&setup.key),
            s.finished(),
        ];
        s.clear(HANDSHAKE, &flight.concat());
        s.open();
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
    // A second ChangeCipherSpec.
    let error = refused(|setup, s| {
        s.server_hello();
        s.clear(CHANGE_CIPHER, &[1]);
        s.clear(CHANGE_CIPHER, &[1]);
        s.flight(&setup.chain, &setup.key);
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
}

#[test]
fn scenario_record_in_clear_in_an_open_session() {
    for (kind, data) in [
        (ALERT, &[1, 0][..]),
        (ALERT, &[2, 40]),
        (HANDSHAKE, &[8, 0, 0, 2, 0, 0]),
        (HANDSHAKE, &[TICKET, 0, 0, 0]),
        (HANDSHAKE, &[]),
        (CHANGE_CIPHER, &[1]),
    ] {
        let error = ends(|s| s.clear(kind, data));
        assert_eq!(error, TlsError::UnexpectedMessage, "{kind} {data:?}");
    }
    assert_eq!(ends(|s| s.clear(DATA, b"in clear")), TlsError::DecodeError);
    assert_eq!(ends(|s| s.clear(DATA, &[7; 50])), TlsError::BadRecordMac);
    assert_eq!(ends(|s| s.clear(99, &[7; 50])), TlsError::DecodeError);
}

#[test]
fn scenario_unexpected_encrypted_message() {
    let inside: [(&[u8], TlsError); 11] = [
        // Without a type: empty, or with nothing but padding.
        (&[], TlsError::DecodeError),
        (&[0], TlsError::DecodeError),
        (&[0; 64], TlsError::DecodeError),
        // No content before the type.
        (&[HANDSHAKE], TlsError::DecodeError),
        (&[ALERT], TlsError::DecodeError),
        // An unknown type, a ChangeCipherSpec, alerts.
        (&[1, 99], TlsError::DecodeError),
        (&[1, CHANGE_CIPHER], TlsError::UnexpectedMessage),
        (&[1, 0, ALERT], TlsError::ConnectionClosed),
        (&[2, 40, ALERT], TlsError::Alert(40)),
        // A message cut short, one that is unknown.
        (&[8, 0, HANDSHAKE], TlsError::DecodeError),
        (&[77, 0, 0, 0, HANDSHAKE], TlsError::UnexpectedMessage),
    ];
    for (inner, expected) in inside {
        let during = refused(|setup, s| {
            s.server_hello();
            s.seal_inner(inner);
            s.flight(&setup.chain, &setup.key);
        });
        // A type is looked at before the length: 8 is the message awaited here only.
        assert_eq!(during, expected, "{inner:?}");
        let after = ends(|s| s.seal_inner(inner));
        if inner != [8, 0, HANDSHAKE] {
            assert_eq!(after, expected, "{inner:?}");
        }
    }
}

/// RFC 8446, section 5.1, allows them.
#[test]
fn empty_application_data() {
    let setup = Setup::good();
    let outcome = setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"");
        // Padding alone.
        s.seal_inner(&[&[DATA][..], &[0; 30]].concat());
        s.seal(HANDSHAKE, &message(TICKET, &[0; 30]));
        s.seal(DATA, b"");
        s.seal(DATA, b"hello");
        s.seal(DATA, b"");
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
    // Not data for the reader, nor the end of the stream.
    let outcome = setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"");
    });
    assert_eq!(outcome.read, Err(TlsError::ConnectionCut));
    // During the handshake it has no place, before any message.
    for at in 0..4 {
        let error = refused(|setup, s| {
            s.server_hello();
            for i in 0..4 {
                if i == at {
                    s.seal(DATA, b"");
                }
                let said = match i {
                    0 => s.encrypted_extensions(),
                    1 => s.certificate(&setup.chain),
                    2 => s.certificate_verify(&setup.key),
                    _ => s.finished(),
                };
                s.seal(HANDSHAKE, &said);
            }
            s.open();
        });
        assert_eq!(error, TlsError::UnexpectedMessage);
    }
}

#[test]
fn handshake_messages_in_an_open_session() {
    for kind in [1, 2, 8, 11, CERTIFICATE_REQUEST, 15, 20, KEY_UPDATE, 254] {
        let error = ends(|s| s.seal(HANDSHAKE, &message(kind, &[0])));
        assert_eq!(error, TlsError::UnexpectedMessage, "{kind}");
        // After a ticket, which has its place.
        let both = [message(TICKET, &[0; 30]), message(kind, &[0])].concat();
        let error = ends(|s| s.seal(HANDSHAKE, &both));
        assert_eq!(error, TlsError::UnexpectedMessage, "{kind}");
    }
}

#[test]
fn application_data_before_the_end_of_the_handshake() {
    let error = refused(|setup, s| {
        s.server_hello();
        s.seal(DATA, b"hello");
        s.flight(&setup.chain, &setup.key);
    });
    assert_eq!(error, TlsError::UnexpectedMessage);
}

#[test]
fn tickets_are_ignored() {
    let setup = Setup::good();
    let outcome = setup.run(|s| {
        setup.answer(s);
        let ticket = message(TICKET, &[7; 200]);
        s.seal(HANDSHAKE, &ticket);
        s.seal(HANDSHAKE, &[&ticket[..], &ticket].concat());
        s.seal(DATA, b"hello");
    });
    assert_eq!(outcome.read, Ok(b"hello".to_vec()));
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

/// Fact A8, kept as in the original: refused, and nothing worse.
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
    assert_eq!(error, TlsError::DecodeError);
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

    /// Only the right messages, once each and in order, open a connection, however they are
    /// spread over the records.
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
        prop_assert_eq!(outcome.read.is_ok(), order == ORDER, "{:?} {:?}", order, outcome);
    }

    /// A certificate, a proof or an end changed anywhere is refused, though the server signs
    /// and encrypts what it changed.
    #[test]
    fn content_of_the_messages(
        which in 1..4_usize,
        at in any::<proptest::sample::Index>(),
        change in prop_oneof![
            any::<u8>().prop_map(|byte| vec![byte]),
            proptest::collection::vec(any::<u8>(), 0..40),
        ],
        removed in 0..40_usize,
    ) {
        let setup = Setup::good();
        let mut changed = false;
        let outcome = setup.run(|s| {
            s.server_hello();
            let mut flight = Vec::new();
            for i in 0..4 {
                let mut s2 = s.fork();
                let good = match i {
                    0 => s2.encrypted_extensions(),
                    1 => s2.certificate(&setup.chain),
                    2 => s2.certificate_verify(&setup.key),
                    _ => s2.finished(),
                };
                let mut said = good.clone();
                if i == which {
                    let at = at.index(said.len());
                    let end = said.len().min(at + removed);
                    said.splice(at..end, change.iter().copied());
                    changed = said != good;
                }
                if i == 3 {
                    s.finished();
                    flight.extend(said);
                } else {
                    flight.extend(s.say(said));
                }
            }
            s.seal(HANDSHAKE, &flight);
            s.open();
            s.seal(DATA, b"hello");
        });
        prop_assert_eq!(outcome.read.is_ok(), !changed, "{:?}", outcome);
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
    assert_eq!(error, TlsError::Alert(80));
}

#[test]
fn chain_too_long() {
    let run = |intermediates: usize| {
        let setup = Setup::chain(intermediates);
        setup.run(|s| {
            setup.answer(s);
            s.seal(DATA, b"hello");
        })
    };
    let longest = run(4);
    assert_eq!((longest.opened, longest.signatures), (Ok(()), 5));
    let error = TlsError::Certificate(CertificateError::ChainTooLong);
    assert_eq!(run(5).opened, Err(error));
}
