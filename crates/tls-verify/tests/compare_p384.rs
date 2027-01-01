//! Against the `p384` crate, and the cases that have to be built.

use p384::ecdsa::signature::{hazmat::PrehashSigner, Signer, Verifier};
use p384::ecdsa::{Signature, SigningKey, VerifyingKey};
use p384::elliptic_curve::{
    bigint::U384, ops::Reduce, sec1::FromEncodedPoint, sec1::ToEncodedPoint, PrimeField,
};
use p384::{AffinePoint, EncodedPoint, FieldBytes, ProjectivePoint, Scalar};
use rand_chacha::rand_core::{RngCore, SeedableRng};
use sha2_10::{Digest, Sha256, Sha384, Sha512};
use tls_verify::{ecdsa_p384, Hash};

const N: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffc7634d81f4372ddf581a0db248b0a77aecec196accc52973";
const P: &str = "fffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffeffffffff0000000000000000ffffffff";

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn ours(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    ecdsa_p384(Hash::Sha384, key, message, signature)
}

fn theirs(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = VerifyingKey::from_sec1_bytes(key) else {
        return false;
    };
    let Ok(signature) = Signature::from_der(signature) else {
        return false;
    };
    key.verify(message, &signature).is_ok()
}

fn point(key: &SigningKey) -> Vec<u8> {
    key.verifying_key()
        .to_encoded_point(false)
        .as_bytes()
        .to_vec()
}

fn flip(bytes: &[u8], rng: &mut impl RngCore) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let bit = rng.next_u32() as usize % (out.len() * 8);
    out[bit / 8] ^= 1 << (bit % 8);
    out
}

/// `Ecdsa-Sig-Value` of two big-endian numbers, out of range ones included.
fn der(r: &[u8], s: &[u8]) -> Vec<u8> {
    let integer = |value: &[u8]| {
        let value = &value[value.iter().take_while(|&&b| b == 0).count()..];
        let value = if value.first().is_none_or(|&b| b >= 0x80) {
            [&[0], value].concat()
        } else {
            value.to_vec()
        };
        [vec![2, value.len() as u8], value].concat()
    };
    let fields = [integer(r), integer(s)].concat();
    [vec![0x30, fields.len() as u8], fields].concat()
}

fn random_message(rng: &mut impl RngCore) -> Vec<u8> {
    let mut message = vec![0; 1 + rng.next_u32() as usize % 200];
    rng.fill_bytes(&mut message);
    message
}

#[test]
fn random() {
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(384);
    for _ in 0..100 {
        let key = SigningKey::random(&mut rng);
        let public = point(&key);
        for _ in 0..3 {
            let message = random_message(&mut rng);
            let signature: Signature = key.sign(&message);
            let signature = signature.to_der().as_bytes().to_vec();
            assert!(ours(&public, &message, &signature));
            assert!(theirs(&public, &message, &signature));
            for (public, message, signature) in [
                (public.clone(), message.clone(), flip(&signature, &mut rng)),
                (public.clone(), flip(&message, &mut rng), signature.clone()),
                (flip(&public, &mut rng), message.clone(), signature.clone()),
            ] {
                assert!(!ours(&public, &message, &signature));
                assert!(!theirs(&public, &message, &signature));
            }
        }
    }
}

/// Digests shorter and longer than the order of the group.
#[test]
fn other_hashes() {
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(256);
    let hashes = [Hash::Sha256, Hash::Sha384, Hash::Sha512];
    for _ in 0..30 {
        let key = SigningKey::random(&mut rng);
        let public = point(&key);
        let message = random_message(&mut rng);
        let digests = [
            Sha256::digest(&message).to_vec(),
            Sha384::digest(&message).to_vec(),
            Sha512::digest(&message).to_vec(),
        ];
        for (signed, digest) in hashes.into_iter().zip(digests) {
            let signature: Signature = key.sign_prehash(&digest).unwrap();
            let signature = signature.to_der();
            for hash in hashes {
                let valid = ecdsa_p384(hash, &public, &message, signature.as_bytes());
                assert_eq!(valid, hash == signed);
            }
        }
    }
}

/// Keys G and -G: the two terms of the sum share their table.
#[test]
fn key_is_the_generator_or_its_opposite() {
    let mut rng = rand_chacha::ChaCha8Rng::seed_from_u64(1);
    for d in [Scalar::ONE, -Scalar::ONE] {
        let key = SigningKey::from_bytes(&d.to_repr()).unwrap();
        let public = point(&key);
        for _ in 0..20 {
            let message = random_message(&mut rng);
            let signature: Signature = key.sign(&message);
            let signature = signature.to_der();
            assert!(ours(&public, &message, signature.as_bytes()));
            assert!(!ours(&public, b"another", signature.as_bytes()));
        }
        // h + r d = 0: u1 G + u2 Q is the point at infinity, which has no x.
        let h = <Scalar as Reduce<U384>>::reduce_bytes(&Sha384::digest(b"m"));
        let r = -h * d;
        for s in [Scalar::ONE, Scalar::from(12345_u64), -Scalar::ONE] {
            assert!(!ours(&public, b"m", &der(&r.to_repr(), &s.to_repr())));
        }
    }
}

#[test]
fn r_and_s_out_of_range() {
    let key = SigningKey::from_bytes(&Scalar::from(5_u64).to_repr()).unwrap();
    let public = point(&key);
    let signature: Signature = key.sign(b"m");
    let (r, s) = signature.split_bytes();
    assert!(ours(&public, b"m", &der(&r, &s)));
    let n = hex(N);
    let mut above = n.clone();
    above[47] += 1;
    // s + n is the same number modulo n, and must be refused all the same.
    let mut s_plus_n = vec![0; 49];
    let mut carry = 0;
    for i in (0..48).rev() {
        let sum = u16::from(s[i]) + u16::from(n[i]) + carry;
        s_plus_n[i + 1] = sum as u8;
        carry = sum >> 8;
    }
    s_plus_n[0] = carry as u8;
    for bad in [
        &[0; 48][..],
        &n,
        &above,
        &[0xff; 48],
        &[0xff; 49],
        &s_plus_n,
    ] {
        assert!(!ours(&public, b"m", &der(bad, &s)));
        assert!(!ours(&public, b"m", &der(&r, bad)));
    }
}

#[test]
fn not_a_point() {
    let key = SigningKey::from_bytes(&Scalar::from(5_u64).to_repr()).unwrap();
    let public = point(&key);
    let signature: Signature = key.sign(b"m");
    let signature = signature.to_der();
    let signature = signature.as_bytes();
    assert!(ours(&public, b"m", signature));

    let p = hex(P);
    let off_curve = {
        let mut point = public.clone();
        point[96] ^= 1;
        point
    };
    let mut x_too_large = public.clone();
    x_too_large[1..49].copy_from_slice(&p);
    let mut y_too_large = public.clone();
    y_too_large[49..].copy_from_slice(&[0xff; 48]);
    let compressed = key.verifying_key().to_encoded_point(true);
    let mut hybrid = public.clone();
    hybrid[0] = 6;
    for bad in [
        &off_curve[..],
        &x_too_large,
        &y_too_large,
        compressed.as_bytes(),
        &hybrid,
        &public[..96],
        &[&public[..], &[0]].concat(),
        &[&[4], &[0; 96][..]].concat(),
        &[0],
        &[],
    ] {
        assert!(!ours(bad, b"m", signature), "{bad:?}");
    }
}

/// A point R whose x is in [n, p): r is then x - n, and x is only found as r + n. It happens
/// once in 2^190 signatures, so R is chosen and the key recovered: Q = (s R - h G) / r.
#[test]
fn x_of_the_sum_above_the_order() {
    let n = hex(N);
    let (x, r_point, small) = (1..=255_u8)
        .find_map(|k| {
            // n + k; the last byte of n is 0x73.
            let mut x = FieldBytes::default();
            x.copy_from_slice(&n);
            x[47] = x[47].checked_add(k)?;
            let compressed = EncodedPoint::from_affine_coordinates(&x, &x, true);
            let mut bytes = compressed.as_bytes()[..49].to_vec();
            bytes[0] = 2;
            let encoded = EncodedPoint::from_bytes(&bytes).unwrap();
            Option::from(AffinePoint::from_encoded_point(&encoded)).map(|p: AffinePoint| (x, p, k))
        })
        .unwrap();
    assert!(x[..] < hex(P)[..]);
    let r = Scalar::from(u64::from(small));
    let s = Scalar::from(7_u64);
    let h = <Scalar as Reduce<U384>>::reduce_bytes(&Sha384::digest(b"m"));
    let q =
        (ProjectivePoint::from(r_point) * s - ProjectivePoint::GENERATOR * h) * r.invert().unwrap();
    let public = q.to_affine().to_encoded_point(false);
    let signature = der(&r.to_repr(), &s.to_repr());
    assert!(theirs(public.as_bytes(), b"m", &signature));
    assert!(ours(public.as_bytes(), b"m", &signature));
    let next = der(&(r + Scalar::ONE).to_repr(), &s.to_repr());
    assert!(!ours(public.as_bytes(), b"m", &next));
}
