//! Which servers are accepted (design D1, D1b; requirement "The server is always verified").

mod common;

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

use common::certificates::{Certificate, Key, Signing, NOW, OID_CLIENT_AUTH};
use common::server::{Session, Wire, DATA, HANDSHAKE};
use common::{block_on, same_random, Outcome, Setup, HOST};
use tls_client::{authority, CertificateError, TlsConnection, TlsError, Trust, Verifier};

/// Opens if the server is accepted: it holds its key and says all it has to.
fn run(setup: &Setup) -> Outcome {
    setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"hello");
    })
}

fn accepted(setup: &Setup) -> Outcome {
    let outcome = run(setup);
    assert_eq!(outcome.read, Ok(b"hello".to_vec()), "{outcome:?}");
    outcome
}

fn refused(setup: &Setup) -> CertificateError {
    match run(setup).opened {
        Err(TlsError::Certificate(error)) => error,
        other => panic!("{other:?}"),
    }
}

/// The server's certificate, right except for this.
fn refused_with(change: impl FnOnce(&mut Certificate)) -> CertificateError {
    accepted(&Setup::good());
    refused(&Setup::with(change))
}

#[test]
fn scenario_valid_server() {
    let outcome = accepted(&Setup::good());
    assert_eq!(outcome.signatures, 1);
}

#[test]
fn scenario_another_host_name() {
    let error = refused_with(|server| server.names = vec!["other.test".into()]);
    assert_eq!(error, CertificateError::WrongName);
    // Nor a name that contains it, or a name next to it.
    for name in [
        "test",
        "broker.test.evil",
        "xbroker.test",
        "*.broker.test",
        "*.test",
        "*",
    ] {
        let error = refused_with(|server| server.names = vec![name.into()]);
        assert_eq!(error, CertificateError::WrongName, "{name}");
    }
    let mut wildcard = Setup::with(|server| server.names = vec!["*.broker.test".into()]);
    wildcard.host = "one.broker.test".into();
    accepted(&wildcard);
    wildcard.host = "one.more.broker.test".into();
    assert_eq!(refused(&wildcard), CertificateError::WrongName);
    accepted(&Setup::with(|server| {
        server.names.insert(0, "other.test".into())
    }));
}

#[test]
fn scenario_name_in_the_common_name_only() {
    let error = refused_with(|server| {
        assert_eq!(server.subject, HOST);
        server.names.clear();
    });
    assert_eq!(error, CertificateError::WrongName);
}

#[test]
fn scenario_expired_certificate() {
    let mut setup = Setup::good();
    // 2028-01-01, the last second included.
    setup.now_s = Some(1_830_297_600);
    accepted(&setup);
    setup.now_s = Some(1_830_297_601);
    assert_eq!(refused(&setup), CertificateError::Expired);
}

#[test]
fn certificate_not_valid_yet() {
    let mut setup = Setup::good();
    // 2026-01-01.
    setup.now_s = Some(1_767_225_600);
    accepted(&setup);
    setup.now_s = Some(1_767_225_599);
    assert_eq!(refused(&setup), CertificateError::NotYetValid);
}

#[test]
fn scenario_unknown_authority() {
    let mut setup = Setup::good();
    accepted(&setup);
    let other = Key::p256(9);
    setup.authorities = vec![Certificate::authority("Other", "Other").sign(&other, &other)];
    assert_eq!(refused(&setup), CertificateError::UnknownAuthority);
    // The right name with another key.
    setup.authorities = vec![Certificate::authority("Root", "Root").sign(&other, &other)];
    let outcome = run(&setup);
    let error = TlsError::Certificate(CertificateError::WrongSignature);
    assert_eq!((outcome.opened, outcome.signatures), (Err(error), 1));
    // No authority at all.
    setup.authorities.clear();
    assert_eq!(refused(&setup), CertificateError::UnknownAuthority);
}

/// Two authorities of the same name: the renewal of a private one.
#[test]
fn authority_with_the_name_of_another() {
    let mut setup = Setup::good();
    let other = Key::p256(9);
    let namesake = Certificate::authority("Root", "Root").sign(&other, &other);
    setup.authorities.insert(0, namesake);
    assert_eq!(accepted(&setup).signatures, 2);
}

#[test]
fn scenario_broker_reached_by_address() {
    let mut setup = Setup::with(|server| {
        server.names.clear();
        server.addresses = vec![[10, 0, 0, 7]];
    });
    setup.host = "10.0.0.7".into();
    accepted(&setup);
    setup.host = "10.0.0.8".into();
    assert_eq!(refused(&setup), CertificateError::WrongName);
    // An address written as a name does not count.
    let mut setup = Setup::with(|server| server.names = vec!["10.0.0.7".into()]);
    setup.host = "10.0.0.7".into();
    assert_eq!(refused(&setup), CertificateError::WrongName);
}

#[test]
fn announced_name() {
    let hello = |host: &str| {
        let mut setup = Setup::good();
        setup.host = host.into();
        let mut hello = Vec::new();
        setup.run(|s| hello = s.client_hello.clone());
        hello
    };
    let holds = |hello: &[u8], text: &[u8]| hello.windows(text.len()).any(|part| part == text);
    // The type of the extension, three lengths, the name and nothing after it.
    let name = b"\x00\x00\x00\x10\x00\x0e\x00\x00\x0bbroker.test";
    assert!(hello(HOST).ends_with(name));
    assert!(hello("broker.test.").ends_with(name));
    let by_address = hello("10.0.0.7");
    assert!(!holds(&by_address, b"10.0.0.7"));
    assert_eq!(by_address.len() + name.len(), hello(HOST).len());
}

/// Exactly what is accepted (see `signatures_of_certificates`), the proof of the key apart.
#[test]
fn announced_signatures() {
    let hello = |setup: &Setup| {
        let mut hello = Vec::new();
        setup.run(|s| hello = s.client_hello.clone());
        hello
    };
    let holds = |hello: &[u8], text: &[u8]| hello.windows(text.len()).any(|part| part == text);
    let proofs = b"\x00\x0d\x00\x08\x00\x06\x04\x03\x08\x04\x05\x03";
    let certificates = b"\x00\x32\x00\x0e\x00\x0c\x04\x03\x05\x03\x08\x04\x04\x01\x05\x01\x06\x01";
    let by_authority = hello(&Setup::good());
    assert!(holds(&by_authority, proofs) && holds(&by_authority, certificates));
    // The signature of an exact certificate is not looked at, and may be any.
    let exact = hello(&exact(Certificate::server(HOST, HOST)));
    assert!(holds(&exact, proofs) && !holds(&exact, b"\x00\x32\x00\x0e"));
}

#[test]
fn hosts_that_are_neither_a_name_nor_an_address() {
    let trust = Trust {
        authorities: &[],
        certificate: None,
    };
    let setup = Setup::good();
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    for host in [
        "",
        "a b",
        "caf\u{e9}.test",
        "1.2.3",
        "http://broker.test",
        "a..b",
    ] {
        let known = Trust {
            authorities: &authorities,
            ..trust
        };
        let error = Verifier::new(host, known).err();
        assert_eq!(error, Some(TlsError::InvalidHost), "{host:?}");
        assert!(Verifier::new(host, trust).is_ok());
    }
}

#[test]
fn scenario_unsupported_signature() {
    for algorithm in [Certificate::sha1(), Certificate::ed25519()] {
        let error = refused_with(|server| server.algorithm = Some(algorithm));
        assert_eq!(error, CertificateError::Unsupported);
    }
}

#[test]
fn signatures_of_certificates() {
    let rsa = Key::rsa;
    let (p256, p384) = (Key::p256(1), Key::p384(1));
    let server = Key::p256(2);
    for (signer, signing, accepted) in [
        (&p256, Signing::Sha256, true),
        (&p256, Signing::Sha384, true),
        (&p256, Signing::Sha512, false),
        (&p384, Signing::Sha256, true),
        (&p384, Signing::Sha384, true),
        (&p384, Signing::Sha512, false),
        (rsa(), Signing::Sha256, true),
        (rsa(), Signing::Sha384, true),
        (rsa(), Signing::Sha512, true),
        (rsa(), Signing::Pss, true),
    ] {
        let certificate = Certificate {
            signing,
            ..Certificate::server(HOST, "Root")
        };
        let mut setup = Setup {
            authorities: vec![Certificate::authority("Root", "Root").sign(signer, signer)],
            chain: vec![certificate.sign(&server, signer)],
            ..Setup::good()
        };
        if !accepted {
            assert_eq!(refused(&setup), CertificateError::Unsupported);
            continue;
        }
        assert_eq!(run(&setup).read, Ok(b"hello".to_vec()), "{signing:?}");
        // One bit changed.
        *setup.chain[0].last_mut().unwrap() ^= 1;
        assert_eq!(refused(&setup), CertificateError::WrongSignature);
    }
    // The hash named is the one that counts.
    let other = Certificate {
        algorithm: Some(Certificate::ecdsa_sha384()),
        ..Certificate::server(HOST, "Root")
    };
    let mut setup = Setup::good();
    accepted(&setup);
    setup.chain = vec![other.sign(&server, &p256)];
    assert_eq!(refused(&setup), CertificateError::WrongSignature);
}

#[test]
fn certificate_for_another_use() {
    let error = refused_with(|server| server.usage = Some(OID_CLIENT_AUTH));
    assert_eq!(error, CertificateError::WrongUsage);
    accepted(&Setup::with(|server| server.usage = None));
}

#[test]
fn authority_used_as_a_server() {
    let error = refused_with(|server| server.authority = Some(true));
    assert_eq!(error, CertificateError::Invalid);
}

/// The kinds of keys, for the authority and for the server.
#[test]
fn scenario_p384_chain_and_the_other_kinds_of_keys() {
    let keys = |seed| [Key::p256(seed), Key::p384(seed)];
    let rsa = std::iter::once(Key::rsa());
    let (roots, servers) = (keys(1), keys(2));
    for root in roots.iter().chain(rsa.clone()) {
        for server in servers.iter().chain(rsa.clone()) {
            let certificate = Certificate::server(HOST, "Root").sign(server, root);
            let setup = Setup {
                authorities: vec![Certificate::authority("Root", "Root").sign(root, root)],
                chain: vec![certificate],
                ..Setup::good()
            };
            let outcome = setup.run(|s| {
                s.server_hello();
                s.flight(&setup.chain, server);
                s.seal(DATA, b"hello");
            });
            assert_eq!(outcome.read, Ok(b"hello".to_vec()));
        }
    }
}

#[test]
fn intermediate_authorities() {
    for count in 0..=4 {
        let mut setup = Setup::chain(count);
        assert_eq!(usize::from(accepted(&setup).signatures), count + 1);
        // In any order after the server's own.
        setup.chain[1..].reverse();
        assert_eq!(usize::from(accepted(&setup).signatures), count + 1);
        if count > 0 {
            setup.chain.pop();
            assert_eq!(refused(&setup), CertificateError::UnknownAuthority);
        }
    }
}

/// A server that signs another one as if it were an authority.
#[test]
fn intermediate_that_is_not_an_authority() {
    let (root, middle) = (Key::p256(1), Key::p256(3));
    let chain = |authority: Option<bool>, from, to| {
        let mut setup = Setup::good();
        let intermediate = Certificate {
            authority,
            from,
            to,
            ..Certificate::authority("Middle", "Root")
        };
        setup.chain = vec![
            Certificate::server(HOST, "Middle").sign(&setup.key, &middle),
            intermediate.sign(&middle, &root),
        ];
        setup
    };
    let (from, to) = ("260101000000Z", "280101000000Z");
    accepted(&chain(Some(true), from, to));
    for authority in [Some(false), None] {
        let error = refused(&chain(authority, from, to));
        assert_eq!(error, CertificateError::Invalid);
    }
    let error = refused(&chain(Some(true), from, "270101000000Z"));
    assert_eq!(error, CertificateError::Expired);
}

/// Fact A22: 65 signatures in one call of webpki, with the original.
#[test]
fn scenario_forged_chain() {
    let forged = |count: usize, namesake: bool| {
        let mut setup = Setup::good();
        let liar = Key::p256(66);
        if namesake {
            let other = Certificate::authority("Root", "Root").sign(&liar, &Key::p256(9));
            setup.authorities.insert(0, other);
        }
        accepted(&setup);
        setup.chain = vec![Certificate::server(HOST, "Root").sign(&setup.key, &Key::p256(67))];
        for i in 0..count {
            let key = Key::p256(70 + i as u64);
            let certificate = Certificate::authority("Root", "Root");
            setup.chain.push(certificate.sign(&key, &Key::p256(67)));
        }
        let outcome = run(&setup);
        // The other tasks had a turn after the key exchange and after each signature.
        assert_eq!(outcome.turns, 1 + u32::from(outcome.signatures));
        (outcome.opened, outcome.signatures)
    };
    let wrong = Err(TlsError::Certificate(CertificateError::WrongSignature));
    let too_many = Err(TlsError::Certificate(CertificateError::TooManySignatures));
    assert_eq!(forged(1, false), (wrong, 2));
    // Each certificate against the authority, once, however many paths go through it.
    assert_eq!(forged(4, false), (wrong, 5));
    assert_eq!(forged(4, true), (too_many, 5));
}

/// None of the long computations follows another without a turn in between.
#[test]
fn a_turn_for_the_other_tasks_after_each_signature() {
    for count in 0..=4 {
        let outcome = accepted(&Setup::chain(count));
        // The key exchange, the signatures of the certificates, the proof of the key.
        assert_eq!(outcome.turns, 1 + u32::from(outcome.signatures) + 1);
    }
}

#[test]
fn scenario_start_without_a_time_server() {
    let mut setup = Setup::good();
    setup.now_s = None;
    assert_eq!(run_nothing(&setup), TlsError::ClockNotSet);
    // Scenario "Time received".
    setup.now_s = Some(NOW);
    accepted(&setup);
}

/// Trusts one certificate, and no authority.
fn exact(certificate: Certificate) -> Setup {
    let mut setup = Setup::good();
    let own = certificate.sign(&setup.key, &setup.key);
    setup.authorities.clear();
    setup.now_s = None;
    setup.certificate = Some(own.clone());
    setup.chain = vec![own];
    setup
}

/// Not its name, its dates, its usage, its version, nor who signed it, nor the clock.
#[test]
fn the_exact_certificate() {
    let good = Certificate::server("other.test", "other.test");
    let expired = Certificate {
        to: "260201000000Z",
        ..good.clone()
    };
    let own_authority = Certificate {
        authority: Some(true),
        usage: Some(OID_CLIENT_AUTH),
        ..good.clone()
    };
    let version_1 = Certificate {
        version_1: true,
        ..good.clone()
    };
    for certificate in [good, expired, own_authority, version_1] {
        let mut setup = exact(certificate);
        assert_eq!(accepted(&setup).signatures, 0);
        setup.host = "anything goes".into();
        accepted(&setup);
        setup.now_s = Some(NOW);
        accepted(&setup);
    }
}

#[test]
fn the_exact_certificate_without_its_key() {
    let mut setup = exact(Certificate::server(HOST, HOST));
    accepted(&setup);
    setup.key = Key::p256(666);
    assert_eq!(run(&setup).opened, Err(TlsError::InvalidSignature));
}

#[test]
fn almost_the_exact_certificate() {
    let mut setup = exact(Certificate::server(HOST, HOST));
    setup.now_s = Some(NOW);
    accepted(&setup);
    let good = setup.chain[0].clone();
    // The same holder with a new certificate, one byte changed, and one byte more or less.
    let renewed = Certificate {
        from: "260601000000Z",
        ..Certificate::server(HOST, HOST)
    };
    let mut changed = good.clone();
    *changed.last_mut().unwrap() ^= 1;
    let longer = [&good[..], &[0]].concat();
    let good_second = vec![changed.clone(), good.clone()];
    let error = CertificateError::NotTheStoredCertificate;
    for chain in [
        vec![renewed.sign(&setup.key, &setup.key)],
        vec![changed],
        vec![longer],
        good_second,
    ] {
        setup.chain = chain;
        for now_s in [None, Some(NOW)] {
            setup.now_s = now_s;
            assert_eq!(refused(&setup), error);
        }
    }
    // With an authority as well, the full check applies.
    let other = Key::p256(9);
    setup.authorities = vec![Certificate::authority("Other", "Other").sign(&other, &other)];
    assert_eq!(refused(&setup), CertificateError::UnknownAuthority);
    setup.chain = vec![good];
    accepted(&setup);
}

/// The stored certificate may be an authority: then the full check applies, with its clock.
#[test]
fn a_stored_certificate_that_is_an_authority() {
    let mut setup = Setup::good();
    setup.certificate = Some(setup.authorities[0].clone());
    accepted(&setup);
    setup.host = "other.test".into();
    assert_eq!(refused(&setup), CertificateError::WrongName);
    setup.host = HOST.into();
    setup.now_s = None;
    assert_eq!(run(&setup).opened, Err(TlsError::ClockNotSet));
}

#[test]
fn a_verifier_forgets_the_previous_server() {
    let setup = Setup::good();
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    let trust = Trust {
        authorities: &authorities,
        certificate: None,
    };
    let mut verifier = Verifier::new(HOST, trust).unwrap();
    let mut open = |behaviour: &dyn Fn(&mut Session)| {
        let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
        let wire = Wire::new(behaviour);
        let mut connection = TlsConnection::new(wire, &mut reception, &mut emission);
        let opened = block_on(connection.open(&mut verifier, Some(NOW), same_random)).0;
        // Only once.
        let again = block_on(connection.open(&mut verifier, Some(NOW), same_random)).0;
        assert_eq!(again, Err(TlsError::NotOpen));
        opened.is_ok()
    };
    assert!(open(&|s| setup.answer(s)));
    let no_proof = |s: &mut Session| {
        s.server_hello();
        let flight = [s.encrypted_extensions(), s.certificate(&setup.chain)].concat();
        s.seal(HANDSHAKE, &flight);
    };
    assert!(!open(&no_proof));
    assert!(open(&|s| setup.answer(s)));
}

#[test]
fn scenario_generator_not_ready() {
    let mut setup = Setup::good();
    accepted(&setup);
    let fills: [fn(&mut [u8; 64]) -> bool; 4] = [
        |random| !same_random(random),
        |_| false,
        // Says yes and gives nothing, or nothing usable.
        |_| true,
        |random| {
            random.fill(0xff);
            true
        },
    ];
    for fill in fills {
        setup.fill_random = fill;
        let wire = Wire::new(|_| panic!("a ClientHello was sent"));
        assert_eq!(setup.run_on(wire).opened, Err(TlsError::Random));
    }
}

/// Drawn once for each connection that starts, and not at all by one that cannot.
#[test]
fn random_numbers_are_drawn_once() {
    static DRAWN: AtomicU8 = AtomicU8::new(0);
    let mut setup = Setup::good();
    setup.fill_random = |random| {
        random.fill(1 + DRAWN.fetch_add(1, Relaxed));
        true
    };
    let hello = |setup: &Setup| {
        let mut hello = Vec::new();
        setup.run(|s| hello = s.client_hello.clone());
        hello
    };
    let (first, second) = (hello(&setup), hello(&setup));
    assert_eq!(
        (&first[6..38], &second[6..38]),
        (&[1; 32][..], &[2; 32][..])
    );
    assert_eq!(DRAWN.load(Relaxed), 2);
    setup.now_s = None;
    assert_eq!(run_nothing(&setup), TlsError::ClockNotSet);
    assert_eq!(DRAWN.load(Relaxed), 2);
}

fn run_nothing(setup: &Setup) -> TlsError {
    let wire = Wire::new(|_| panic!("a ClientHello was sent"));
    setup.run_on(wire).opened.unwrap_err()
}

/// Without any key, the answers of a good server played back.
#[test]
fn scenario_server_recorded_earlier() {
    static DRAWN: AtomicU8 = AtomicU8::new(0);
    let mut setup = Setup::good();
    let mut recorded = Vec::new();
    setup.run(|s| {
        setup.answer(s);
        s.seal(DATA, b"hello");
        recorded = s.out.clone();
    });
    let replay = |setup: &Setup| {
        setup.run(|s| {
            // For the keys of the test only.
            setup.answer(s);
            s.out = recorded.clone();
        })
    };
    // With the same random numbers it works: they are all that prevents it.
    assert_eq!(replay(&setup).read, Ok(b"hello".to_vec()));
    setup.fill_random = |random| {
        random.fill(1 + DRAWN.fetch_add(1, Relaxed));
        true
    };
    accepted(&setup);
    for _ in 0..3 {
        assert_eq!(replay(&setup).opened, Err(TlsError::BadRecordMac));
    }
}

/// Buffers that cannot hold a message give an error.
#[test]
fn buffers_of_any_size() {
    let setup = Setup::good();
    let der = setup.authorities[0][..].into();
    let authorities = [authority(&der).unwrap()];
    let trust = Trust {
        authorities: &authorities,
        certificate: None,
    };
    let open = |reception: usize, emission: usize| {
        let mut verifier = Verifier::new(HOST, trust).unwrap();
        let (mut reception, mut emission) = (vec![0; reception], vec![0; emission]);
        let wire = Wire::new(|s| setup.answer(s));
        let mut connection = TlsConnection::new(wire, &mut reception, &mut emission);
        block_on(connection.open(&mut verifier, Some(NOW), same_random)).0
    };
    let mut opened = 0;
    for size in 0..400 {
        match open(6144, size) {
            Ok(()) => opened += 1,
            error => assert_eq!(error, Err(TlsError::InsufficientSpace), "{size}"),
        }
    }
    assert!((200..300).contains(&opened), "{opened}");
    for size in (0..1500).step_by(7) {
        let result = open(size, 1024);
        assert!(matches!(result, Ok(()) | Err(TlsError::InsufficientSpace)));
    }
}
