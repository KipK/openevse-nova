//! Any bytes give an answer: arbitrary ones, and ones shaped to get past the parsers and into
//! the arithmetic.

use proptest::collection::vec;
use proptest::prelude::*;
use tls_verify::{ecdsa_p384, rsa_pkcs1, rsa_pss_sha256, Hash};

fn hash() -> impl Strategy<Value = Hash> {
    prop_oneof![Just(Hash::Sha256), Just(Hash::Sha384), Just(Hash::Sha512)]
}

fn element(tag: u8, content: &[u8]) -> Vec<u8> {
    let len = content.len();
    let header = match len {
        0..0x80 => vec![tag, len as u8],
        0x80..0x100 => vec![tag, 0x81, len as u8],
        _ => vec![tag, 0x82, (len >> 8) as u8, len as u8],
    };
    [&header, content].concat()
}

fn integer(value: &[u8]) -> Vec<u8> {
    let pad: &[u8] = if value.first().is_some_and(|&b| b < 0x80) {
        &[]
    } else {
        &[0]
    };
    element(2, &[pad, value].concat())
}

/// The base point of P-384, so that the signature bytes are reached.
const G: [&str; 2] = [
    "aa87ca22be8b05378eb1c71ef320ad746e1d3b628ba79b9859f741e082542a385502f25dbf55296c3a545e3872760ab7",
    "3617de4a96262c6f5d9e98bf9292dc29f8f41dbd289a147ce9da3113b5f0b8c00a60b1ce1d7e819d7a431d7c90ea0e5f",
];

proptest! {
    #[test]
    fn arbitrary_bytes(
        hash in hash(),
        key in vec(any::<u8>(), 0..700),
        message in vec(any::<u8>(), 0..200),
        signature in vec(any::<u8>(), 0..600),
    ) {
        prop_assert!(!rsa_pkcs1(hash, &key, &message, &signature));
        prop_assert!(!rsa_pss_sha256(&key, &message, &signature));
        prop_assert!(!ecdsa_p384(hash, &key, &message, &signature));
    }

    /// Moduli of every length around the limits, odd or even, and signatures of that length.
    #[test]
    fn rsa_shapes(
        hash in hash(),
        modulus in vec(any::<u8>(), 250..520),
        signature in vec(any::<u8>(), 520),
        top in 0_u8..8,
        exponent in prop_oneof![Just(vec![1, 0, 1]), vec(any::<u8>(), 0..5)],
    ) {
        let mut modulus = modulus;
        modulus[0] >>= top;
        let key = element(0x30, &[integer(&modulus), integer(&exponent)].concat());
        let signature = &signature[..modulus.len()];
        prop_assert!(!rsa_pkcs1(hash, &key, b"m", signature));
        prop_assert!(!rsa_pss_sha256(&key, b"m", signature));
    }

    #[test]
    fn p384_shapes(hash in hash(), r in vec(any::<u8>(), 0..51), s in vec(any::<u8>(), 0..51)) {
        let hex = G.concat();
        let key: Vec<u8> = std::iter::once(4)
            .chain((0..192).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()))
            .collect();
        let signature = element(0x30, &[integer(&r), integer(&s)].concat());
        prop_assert!(!ecdsa_p384(hash, &key, b"m", &signature));
    }
}
