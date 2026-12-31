//! The chains that `kipk.github.io` and `github.com` sent on 2026-12-31 (`openssl s_client
//! -showcerts`), replayed at that date by a server that does not hold their keys: an accepted
//! chain ends in [`TlsError::InvalidSignature`], a refused one before.

mod common;

use common::certificates::Key;
use common::server::Wire;
use common::{block_on, same_random, Setup};
use sha2::{Digest, Sha256};
use tls_client::{
    authority, CertificateError, TlsConnection, TlsError, Trust, Verifier, LETS_ENCRYPT,
};
use tls_verify::der;

/// 2026-12-31 14:09 UTC.
const FETCHED_S: u64 = 1_798_726_157;
const ROOT_X1: &[u8] = include_bytes!("data/isrg-root-x1.der");
const ROOT_X2: &[u8] = include_bytes!("data/isrg-root-x2.der");
const PAGES: &[u8] = include_bytes!("data/kipk.github.io.der");
const GITHUB: &[u8] = include_bytes!("data/github.com.der");

/// The certificates that follow each other in a file.
fn split(mut file: &[u8]) -> Vec<Vec<u8>> {
    let mut certificates = Vec::new();
    while !file.is_empty() {
        let before = file;
        der::read(&mut file, der::SEQUENCE).unwrap();
        certificates.push(before[..before.len() - file.len()].to_vec());
    }
    certificates
}

/// Of the four authorities, in the order of [`LETS_ENCRYPT`]: the SHA-256 of the public key, taken
/// from certificates that do not come from letsencrypt.org.
const KEYS: [&str; 4] = [
    // The root in the `ca-certificates` package of Debian, that is Mozilla's store.
    "0b9fa5a59eed715c26c1020c711b4f6ec42d58b0015e14337a39dad301c5afc3",
    // Signed by X1, sent by github.com; and Mozilla's store.
    "762195c225586ee6c0237456e2107dc54f1efc21f61a792ebd515913cce68332",
    // Signed by X1, sent by kipk.github.io.
    "7e4e8838a8add6295de7ae3b047d3aba3488ab95db0a0aa56d897a00d8618bcf",
    // Signed by X2, sent by github.com.
    "b0292ae545978e0fbb98abbd94c861605e5b18bb32ed523f50d5b7b5c71d47bc",
];

fn replay(host: &str, chain: &[Vec<u8>], authorities: &[&[u8]], now_s: u64) -> (TlsError, u8) {
    let setup = Setup {
        host: host.into(),
        authorities: authorities.iter().map(|der| der.to_vec()).collect(),
        certificate: None,
        now_s: Some(now_s),
        fill_random: same_random,
        chain: chain.to_vec(),
        key: Key::p256(666),
    };
    let outcome = setup.run(|s| setup.answer(s));
    (outcome.opened.unwrap_err(), outcome.signatures)
}

fn refused(error: CertificateError) -> TlsError {
    TlsError::Certificate(error)
}

#[test]
fn github_pages() {
    let chain = split(PAGES);
    assert_eq!(chain.len(), 3);
    let yr = &chain[2][..];
    let host = "kipk.github.io";
    let run = |chain: &[Vec<u8>], roots: &[&[u8]]| replay(host, chain, roots, FETCHED_S);
    let accepted = TlsError::InvalidSignature;
    // Through the copy of Root YR signed by X1, then without needing it.
    assert_eq!(run(&chain, &[ROOT_X1]), (accepted, 3));
    assert_eq!(run(&chain, &[yr]), (accepted, 2));
    assert_eq!(run(&chain[..2], &[ROOT_X1, yr]), (accepted, 2));
    // Neither without the intermediate, nor from another authority.
    let unknown = refused(CertificateError::UnknownAuthority);
    assert_eq!(run(&chain[..2], &[ROOT_X1]).0, unknown);
    assert_eq!(run(&chain, &[ROOT_X2]).0, unknown);

    let run = |host, now_s| replay(host, &chain, &[ROOT_X1], now_s).0;
    let wrong_name = refused(CertificateError::WrongName);
    assert_eq!(run("kipk.github.io.evil.test", FETCHED_S), wrong_name);
    assert_eq!(run("a.b.github.io", FETCHED_S), wrong_name);
    // Valid from 2026-11-28 23:45:45 to 2027-02-26 23:45:44.
    let (from, to) = (1_795_909_545, 1_803_685_544);
    let (early, late) = (CertificateError::NotYetValid, CertificateError::Expired);
    assert_eq!(run(host, from - 1), refused(early));
    assert_eq!(run(host, from), accepted);
    assert_eq!(run(host, to), accepted);
    assert_eq!(run(host, to + 1), refused(late));
}

#[test]
fn github() {
    let chain = split(GITHUB);
    assert_eq!(chain.len(), 4);
    let ye = &chain[2][..];
    let run = |chain: &[Vec<u8>], roots: &[&[u8]]| replay("github.com", chain, roots, FETCHED_S);
    let accepted = TlsError::InvalidSignature;
    // P-384 all along, and RSA for the last one if X1 alone is known.
    assert_eq!(run(&chain, &[ye]), (accepted, 2));
    assert_eq!(run(&chain, &[ROOT_X2]), (accepted, 3));
    // With X1 alone, one signature too many: the image holds the other roots (design D1b).
    let too_many = refused(CertificateError::TooManySignatures);
    assert_eq!(run(&chain, &[ROOT_X1]), (too_many, 3));
    // One bit of the last signature.
    let mut changed = chain.clone();
    *changed[2].last_mut().unwrap() ^= 1;
    let wrong = refused(CertificateError::WrongSignature);
    assert_eq!(run(&changed, &[ROOT_X2]).0, wrong);
    let wrong_name = refused(CertificateError::WrongName);
    let gist = replay("gist.github.com", &chain, &[ROOT_X2], FETCHED_S);
    assert_eq!(gist, (wrong_name, 0));
}

/// The constants against certificates from other sources, name and key.
#[test]
fn the_four_authorities() {
    let (pages, github) = (split(PAGES), split(GITHUB));
    let others = [ROOT_X1, ROOT_X2, &pages[2], &github[2]];
    for ((known, other), key) in LETS_ENCRYPT.iter().zip(others).zip(KEYS) {
        let other = other.into();
        assert_eq!(*known, authority(&other).unwrap());
        let info = known.subject_public_key_info.as_ref();
        // The digest is made over the whole element, as everyone publishes it.
        let len = (info.len() as u16).to_be_bytes();
        let header: &[u8] = match len {
            [0, len] => &[0x30, len],
            [high, low] => &[0x30, 0x82, high, low],
        };
        let digest = Sha256::digest([header, info].concat());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, key);
    }
    let x2 = github[3][..].into();
    assert_eq!(LETS_ENCRYPT[1], authority(&x2).unwrap());
}

/// Both sites with the constants alone.
#[test]
fn scenario_github_with_the_four_authorities() {
    let run = |host, chain: &[Vec<u8>]| {
        let trust = Trust {
            authorities: &LETS_ENCRYPT,
            certificate: None,
        };
        let mut verifier = Verifier::new(host, trust).unwrap();
        let (mut reception, mut emission) = ([0; 6144], [0; 1024]);
        let wire = Wire::new(|s| {
            s.server_hello();
            s.flight(chain, &Key::p256(666));
        });
        let mut connection = TlsConnection::new(wire, &mut reception, &mut emission);
        let opened = block_on(connection.open(&mut verifier, Some(FETCHED_S), same_random));
        (opened.unwrap_err(), verifier.signatures())
    };
    // Accepted: refused for the proof of the key only, see above.
    let (pages, github) = (split(PAGES), split(GITHUB));
    let accepted = TlsError::InvalidSignature;
    assert_eq!(run("kipk.github.io", &pages), (accepted, 2));
    assert_eq!(run("github.com", &github), (accepted, 2));
    // Without the copies signed by the older roots.
    assert_eq!(run("kipk.github.io", &pages[..2]), (accepted, 2));
    assert_eq!(run("github.com", &github[..2]), (accepted, 2));
    let wrong_name = refused(CertificateError::WrongName);
    assert_eq!(run("example.com", &pages).0, wrong_name);
}
