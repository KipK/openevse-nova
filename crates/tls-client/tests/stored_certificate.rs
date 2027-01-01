//! The certificate that the user stores (change `m6-mqtt-tls`, design D1; requirement "Trust comes
//! from the stored certificate or the known authorities"): which one is taken, and what it makes
//! trusted.

mod common;

use common::certificates::{Certificate, Key, NOW};
use common::{same_random, Outcome, Setup};
use tls_client::{
    authority, usable_certificate, CertificateError, TlsError, Trust, Verifier, LETS_ENCRYPT,
};

/// The handshake of `setup`'s server against a stored certificate, as Nova trusts it.
fn with_stored(mut setup: Setup, stored: &[u8]) -> Outcome {
    let anchor_der = stored.into();
    let anchor = authority(&anchor_der);
    let trust = Trust::stored(stored, &anchor);
    assert_eq!(trust.certificate, Some(stored));
    assert_eq!(trust.authorities.len(), usize::from(anchor.is_some()));
    // The harness builds its trust from these two.
    setup.authorities = anchor.iter().map(|_| stored.to_vec()).collect();
    setup.certificate = Some(stored.to_vec());
    setup.run(|s| {
        setup.answer(s);
        s.seal(common::server::DATA, b"hello");
    })
}

fn refused(outcome: Outcome) -> CertificateError {
    match outcome.opened {
        Err(TlsError::Certificate(error)) => error,
        other => panic!("{other:?}"),
    }
}

fn self_signed(version_1: bool) -> (Setup, Vec<u8>) {
    let mut setup = Setup::good();
    let mut certificate = Certificate::server("broker.test", "broker.test");
    certificate.version_1 = version_1;
    let der = certificate.sign(&setup.key, &setup.key);
    setup.chain = vec![der.clone()];
    (setup, der)
}

#[test]
fn scenario_private_authority() {
    let setup = Setup::good();
    let stored = setup.authorities[0].clone();
    assert!(usable_certificate(&stored));
    assert_eq!(with_stored(setup, &stored).read, Ok(b"hello".to_vec()));
}

#[test]
fn scenario_self_signed_broker() {
    for version_1 in [false, true] {
        let (mut setup, stored) = self_signed(version_1);
        assert!(usable_certificate(&stored), "version 1: {version_1}");
        // The clock is unset, and neither its name nor its dates count.
        setup.now_s = None;
        setup.host = "10.0.0.7".into();
        assert_eq!(with_stored(setup, &stored).read, Ok(b"hello".to_vec()));
    }
}

/// An exact match is no proof: the server has to hold the key of the certificate it presents.
#[test]
fn scenario_exact_match_without_the_key() {
    for version_1 in [false, true] {
        let (mut setup, stored) = self_signed(version_1);
        setup.key = Key::p256(77);
        assert_eq!(
            with_stored(setup, &stored).opened,
            Err(TlsError::InvalidSignature)
        );
    }
}

/// A home authority is stored: a certificate that a known authority signed is refused.
#[test]
fn scenario_public_certificate_while_another_one_is_stored() {
    let stored = {
        let key = Key::p256(9);
        Certificate::authority("Home", "Home").sign(&key, &key)
    };
    let error = refused(with_stored(Setup::good(), &stored));
    assert_eq!(error, CertificateError::UnknownAuthority);
}

#[test]
fn scenario_self_signed_broker_nothing_stored() {
    let (setup, _) = self_signed(false);
    let trust = Trust {
        authorities: &LETS_ENCRYPT,
        certificate: None,
    };
    let mut verifier = Verifier::new("broker.test", trust).unwrap();
    let mut wire = common::server::Wire::new(|s| setup.answer(s));
    let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
    let mut connection = tls_client::TlsConnection::new(&mut wire, &mut reception, &mut emission);
    let opened = common::block_on(connection.open(&mut verifier, Some(NOW), same_random));
    assert_eq!(
        opened,
        Err(TlsError::Certificate(CertificateError::UnknownAuthority))
    );
}

#[test]
fn scenario_stored_authority_wrong_name() {
    let mut setup = Setup::good();
    let stored = setup.authorities[0].clone();
    setup.host = "other.test".into();
    assert_eq!(
        refused(with_stored(setup, &stored)),
        CertificateError::WrongName
    );
}

#[test]
fn the_keys_that_are_used() {
    for key in [&Key::p256(1), &Key::p384(2), Key::rsa()] {
        let der = Certificate::authority("A", "A").sign(key, key);
        assert!(usable_certificate(&der));
        // One certificate and nothing more, whole.
        assert!(!usable_certificate(&[&der[..], &[0]].concat()));
        assert!(!usable_certificate(&[&der[..], &der].concat()));
        assert!(!usable_certificate(&der[..der.len() - 1]));
    }
}

#[test]
fn scenario_text_instead_of_der() {
    let pem = b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";
    for bytes in [&pem[..], b"", &[0x30, 0], &[0xFF; 2048]] {
        assert!(!usable_certificate(bytes));
    }
}

proptest::proptest! {
    /// Any change of a certificate gives a verdict, never a panic.
    #[test]
    fn any_bytes_give_a_verdict(at in 0usize..600, value: u8, cut in 0usize..600) {
        let key = Key::p256(1);
        let mut der = Certificate::authority("A", "A").sign(&key, &key);
        if let Some(byte) = der.get_mut(at) {
            *byte = value;
        }
        der.truncate(cut.max(1));
        usable_certificate(&der);
    }
}
