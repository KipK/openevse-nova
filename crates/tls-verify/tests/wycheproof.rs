//! Project Wycheproof (github.com/C2SP/wycheproof, `testvectors_v1`, commit
//! cb2308fa39a7451e03405ef4796d62dc9924d82d, Apache-2.0), every case of the files below,
//! reduced to text by `vectors/convert.py`.
//!
//! "acceptable" means refused here. The only such cases are `MissingNull`: a PKCS#1 v1.5
//! DigestInfo without the NULL parameter, which RFC 8017 requires and no certificate
//! authority we trust leaves out. Accepting it would mean a second encoding to parse.
//!
//! Three "valid" PKCS#1 cases of each hash are refused too: their key has the public exponent 3
//! (`SmallPublicKey`), and the profile takes 65537 only (design D2).

use tls_verify::Hash::{Sha256, Sha384, Sha512};
use tls_verify::{ecdsa_p384, rsa_pkcs1, rsa_pss_sha256};

fn hex(text: &str) -> Vec<u8> {
    if text == "-" {
        return Vec::new();
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

/// Runs a file and checks how many cases were accepted and refused.
fn run(vectors: &str, verify: Verify, accepted: usize, refused: usize) {
    let mut key = Vec::new();
    let mut counts = (0, 0);
    let mut wrong = Vec::new();
    for line in vectors.lines() {
        let fields: Vec<&str> = line.split(' ').collect();
        match fields[..] {
            ["K", k] => key = hex(k),
            [id, result, message, signature, flags] => {
                let expected = match result {
                    "valid" => !flags.contains("SmallPublicKey"),
                    "invalid" => false,
                    "acceptable" => {
                        assert_eq!(flags, "MissingNull", "undecided case {id}");
                        false
                    }
                    other => panic!("result {other}"),
                };
                let got = verify(&key, &hex(message), &hex(signature));
                if got != expected {
                    wrong.push((id, result, flags));
                }
                if got {
                    counts.0 += 1;
                } else {
                    counts.1 += 1;
                }
            }
            _ => panic!("line {line}"),
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    assert_eq!(counts, (accepted, refused));
}

macro_rules! vectors {
    ($($name:ident: $file:literal, $verify:expr, $accepted:literal, $refused:literal;)*) => {
        $(#[test]
        fn $name() {
            run(include_str!(concat!("vectors/", $file, ".txt")), $verify, $accepted, $refused);
        })*
    };
}

type Verify = fn(&[u8], &[u8], &[u8]) -> bool;

const PKCS1_SHA256: Verify = |key, message, s| rsa_pkcs1(Sha256, key, message, s);
const PKCS1_SHA384: Verify = |key, message, s| rsa_pkcs1(Sha384, key, message, s);
const PKCS1_SHA512: Verify = |key, message, s| rsa_pkcs1(Sha512, key, message, s);
const P384_SHA256: Verify = |key, message, s| ecdsa_p384(Sha256, key, message, s);
const P384_SHA384: Verify = |key, message, s| ecdsa_p384(Sha384, key, message, s);

vectors! {
    pkcs1_2048_sha256: "rsa_signature_2048_sha256", PKCS1_SHA256, 7, 252;
    pkcs1_2048_sha384: "rsa_signature_2048_sha384", PKCS1_SHA384, 7, 251;
    pkcs1_2048_sha512: "rsa_signature_2048_sha512", PKCS1_SHA512, 7, 252;
    pkcs1_3072_sha256: "rsa_signature_3072_sha256", PKCS1_SHA256, 7, 252;
    pkcs1_3072_sha384: "rsa_signature_3072_sha384", PKCS1_SHA384, 7, 252;
    pkcs1_3072_sha512: "rsa_signature_3072_sha512", PKCS1_SHA512, 7, 253;
    pkcs1_4096_sha256: "rsa_signature_4096_sha256", PKCS1_SHA256, 7, 251;
    pkcs1_4096_sha384: "rsa_signature_4096_sha384", PKCS1_SHA384, 7, 252;
    pkcs1_4096_sha512: "rsa_signature_4096_sha512", PKCS1_SHA512, 7, 252;
    pss_2048: "rsa_pss_2048_sha256_mgf1_32", rsa_pss_sha256, 63, 45;
    pss_3072: "rsa_pss_3072_sha256_mgf1_32", rsa_pss_sha256, 63, 45;
    pss_4096: "rsa_pss_4096_sha256_mgf1_32", rsa_pss_sha256, 63, 45;
    p384_sha256: "ecdsa_secp384r1_sha256", P384_SHA256, 162, 310;
    p384_sha384: "ecdsa_secp384r1_sha384", P384_SHA384, 194, 310;
}
