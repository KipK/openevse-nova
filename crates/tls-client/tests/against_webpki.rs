//! The answers of the verifier, which counts the signatures and uses its own, against the ones
//! of `rustls-webpki` with `p256` and no limit.

mod common;

use std::time::Duration;

use common::certificates::{Certificate, Key, NOW};
use common::{Setup, HOST};
use pki_types::{
    alg_id, AlgorithmIdentifier, CertificateDer, InvalidSignature, SignatureVerificationAlgorithm,
    UnixTime,
};
use proptest::prelude::*;
use tls_client::{authority, CertificateError, TlsError};

#[derive(Debug)]
struct P256;

impl SignatureVerificationAlgorithm for P256 {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        use p256_13::ecdsa::{signature::Verifier, Signature, VerifyingKey};
        let key = VerifyingKey::from_sec1_bytes(public_key).map_err(|_| InvalidSignature)?;
        let signature = Signature::from_der(signature).map_err(|_| InvalidSignature)?;
        key.verify(message, &signature)
            .map_err(|_| InvalidSignature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_P256
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        alg_id::ECDSA_SHA256
    }
}

fn webpki_alone(setup: &Setup) -> Result<(), webpki::Error> {
    let roots: Vec<CertificateDer> = setup.authorities.iter().map(|der| der[..].into()).collect();
    let roots: Vec<_> = roots.iter().map(|der| authority(der).unwrap()).collect();
    let chain: Vec<CertificateDer> = setup.chain.iter().map(|der| der[..].into()).collect();
    let server = webpki::EndEntityCert::try_from(&chain[0])?;
    server.verify_is_valid_for_subject_name(&HOST.try_into().unwrap())?;
    server
        .verify_for_usage(
            &[&P256],
            &roots,
            &chain[1..],
            UnixTime::since_unix_epoch(Duration::from_secs(NOW)),
            webpki::KeyUsage::server_auth(),
            None,
            None,
        )
        .map(|_| ())
}

/// An intermediate authority. Three names and three keys for all: they meet often.
#[derive(Debug, Clone)]
struct Intermediate {
    subject: u8,
    issuer: u8,
    key: u8,
    signer: u8,
    expired: bool,
    authority: bool,
    damaged: bool,
}

fn intermediate() -> impl Strategy<Value = Intermediate> {
    let rarely = prop::bool::weighted(0.1);
    (0..3_u8, 0..3_u8, 0..3_u8, 0..3_u8, rarely, rarely, rarely).prop_map(
        |(subject, issuer, key, signer, expired, server, damaged)| Intermediate {
            subject,
            issuer,
            key,
            signer,
            expired,
            authority: !server,
            damaged,
        },
    )
}

fn key(i: u8) -> Key {
    Key::p256(200 + u64::from(i))
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn same_answer(
        intermediates in prop::collection::vec(intermediate(), 0..=4),
        roots in prop::collection::vec((0..3_u8, 0..3_u8), 1..3),
        (issuer, signer) in (0..3_u8, 0..3_u8),
    ) {
        let name = |i: u8| format!("Name {i}");
        let mut setup = Setup::good();
        setup.authorities = roots
            .iter()
            .map(|(subject, k)| {
                Certificate::authority(&name(*subject), &name(*subject)).sign(&key(*k), &key(*k))
            })
            .collect();
        let server = Certificate::server(HOST, &name(issuer));
        setup.chain = vec![server.sign(&setup.key, &key(signer))];
        for i in &intermediates {
            let mut certificate = Certificate::authority(&name(i.subject), &name(i.issuer));
            if i.expired {
                certificate.to = "260201000000Z";
            }
            if !i.authority {
                certificate.authority = None;
            }
            let mut der = certificate.sign(&key(i.key), &key(i.signer));
            if i.damaged {
                *der.last_mut().unwrap() ^= 1;
            }
            setup.chain.push(der);
        }
        let ours = setup.run(|s| setup.answer(s)).opened;
        // Ours looks at the first two only.
        setup.chain.truncate(3);
        match (webpki_alone(&setup), ours) {
            (Ok(()), Ok(())) | (Err(_), Err(TlsError::Certificate(_))) => {}
            // The only difference allowed: the limit was reached before the good path.
            (Ok(()), Err(TlsError::Certificate(CertificateError::TooManySignatures))) => {}
            other => prop_assert!(false, "{other:?}"),
        }
    }
}
