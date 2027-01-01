//! Against the `rsa` crate: random keys and messages, and damaged signatures, messages and
//! keys. Also the key shapes that the vectors do not have.

use rsa::pkcs1::{DecodeRsaPublicKey, EncodeRsaPublicKey};
use rsa::rand_core::{CryptoRng, RngCore, SeedableRng};
use rsa::signature::{RandomizedSigner, SignatureEncoding, Signer, Verifier};
use rsa::traits::{PrivateKeyParts, PublicKeyParts};
use rsa::{pkcs1v15, pss, BigUint, RsaPrivateKey, RsaPublicKey};
use sha2_10::{Sha256, Sha384, Sha512};
use tls_verify::{rsa_pkcs1, rsa_pss_sha256, Hash};

/// The generator `p384` also uses, seeded: a failure can be replayed.
fn rng(seed: u64) -> impl CryptoRng + RngCore {
    rand_chacha::ChaCha8Rng::seed_from_u64(seed)
}

fn public_der(key: &RsaPrivateKey) -> Vec<u8> {
    key.to_public_key().to_pkcs1_der().unwrap().into_vec()
}

fn rsa_pkcs1_sha256(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    rsa_pkcs1(Hash::Sha256, key, message, signature)
}

fn theirs_pkcs1(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = RsaPublicKey::from_pkcs1_der(key) else {
        return false;
    };
    let Ok(signature) = pkcs1v15::Signature::try_from(signature) else {
        return false;
    };
    pkcs1v15::VerifyingKey::<Sha256>::new(key)
        .verify(message, &signature)
        .is_ok()
}

fn theirs_pss(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(key) = RsaPublicKey::from_pkcs1_der(key) else {
        return false;
    };
    let Ok(signature) = pss::Signature::try_from(signature) else {
        return false;
    };
    pss::VerifyingKey::<Sha256>::new(key)
        .verify(message, &signature)
        .is_ok()
}

type Verify = fn(&[u8], &[u8], &[u8]) -> bool;

fn flip(bytes: &[u8], rng: &mut impl RngCore) -> Vec<u8> {
    let mut out = bytes.to_vec();
    let bit = rng.next_u32() as usize % (out.len() * 8);
    out[bit / 8] ^= 1 << (bit % 8);
    out
}

fn compare(bits: usize, keys: u64, messages: usize) {
    let mut rng = rng(bits as u64);
    for _ in 0..keys {
        let key = RsaPrivateKey::new(&mut rng, bits).unwrap();
        let der = public_der(&key);
        let pkcs1 = pkcs1v15::SigningKey::<Sha256>::new(key.clone());
        let pss = pss::SigningKey::<Sha256>::new(key);
        for _ in 0..messages {
            let mut message = vec![0; 1 + rng.next_u32() as usize % 200];
            rng.fill_bytes(&mut message);
            let signatures: [(Vec<u8>, Verify, Verify); 2] = [
                (
                    pkcs1.sign(&message).to_vec(),
                    rsa_pkcs1_sha256,
                    theirs_pkcs1,
                ),
                (
                    pss.sign_with_rng(&mut rng, &message).to_vec(),
                    rsa_pss_sha256,
                    theirs_pss,
                ),
            ];
            for (signature, ours, theirs) in signatures {
                assert!(ours(&der, &message, &signature), "{bits}");
                assert!(theirs(&der, &message, &signature), "{bits}");
                for (key, message, signature) in [
                    (der.clone(), message.clone(), flip(&signature, &mut rng)),
                    (der.clone(), flip(&message, &mut rng), signature.clone()),
                    (flip(&der, &mut rng), message.clone(), signature.clone()),
                ] {
                    assert!(!ours(&key, &message, &signature), "{bits}");
                    assert!(!theirs(&key, &message, &signature), "{bits}");
                }
                assert!(!ours(&der, &message, &signature[1..]));
                assert!(!ours(&der, &message, &[&[0], &signature[..]].concat()));
            }
        }
    }
}

#[test]
fn random_2048() {
    compare(2048, 3, 20);
}

#[test]
fn random_3072() {
    compare(3072, 1, 10);
}

#[test]
fn random_4096() {
    compare(4096, 1, 10);
}

/// Sizes that are no multiple of 8 or 32 bits.
#[test]
fn odd_sizes() {
    compare(2049, 1, 10);
    compare(2301, 1, 5);
}

/// A signature is valid with the hash it was made with, and no other.
#[test]
fn other_hashes() {
    let mut rng = rng(3);
    for bits in [2048, 2301] {
        let key = RsaPrivateKey::new(&mut rng, bits).unwrap();
        let der = public_der(&key);
        for i in 0..5_u8 {
            let message = [i; 100];
            let signatures = [
                pkcs1v15::SigningKey::<Sha256>::new(key.clone())
                    .sign(&message)
                    .to_vec(),
                pkcs1v15::SigningKey::<Sha384>::new(key.clone())
                    .sign(&message)
                    .to_vec(),
                pkcs1v15::SigningKey::<Sha512>::new(key.clone())
                    .sign(&message)
                    .to_vec(),
            ];
            let hashes = [Hash::Sha256, Hash::Sha384, Hash::Sha512];
            for (signed, signature) in hashes.into_iter().zip(&signatures) {
                for hash in hashes {
                    let valid = rsa_pkcs1(hash, &der, &message, signature);
                    assert_eq!(valid, hash == signed);
                }
                let damaged = flip(signature, &mut rng);
                assert!(!rsa_pkcs1(signed, &der, &message, &damaged));
            }
        }
    }
}

/// A modulus of 8k + 1 bits: the PSS encoded message is one byte shorter than the modulus, and
/// that byte must be zero. A signer can build a signature where it is one.
#[test]
fn pss_byte_above_the_encoded_message() {
    let mut rng = rng(1);
    let key = RsaPrivateKey::new(&mut rng, 2049).unwrap();
    let der = public_der(&key);
    let signer = pss::SigningKey::<Sha256>::new(key.clone());
    let top = BigUint::from(1_u8) << 2048_usize;
    let mut built = 0;
    for i in 0..40_u32 {
        let message = i.to_be_bytes();
        let signature = signer.sign_with_rng(&mut rng, &message).to_vec();
        let encoded = BigUint::from_bytes_be(&signature).modpow(key.e(), key.n()) + &top;
        if &encoded >= key.n() {
            continue;
        }
        let forged = encoded.modpow(key.d(), key.n()).to_bytes_be();
        let forged = [vec![0; signature.len() - forged.len()], forged].concat();
        assert!(!rsa_pss_sha256(&der, &message, &forged));
        built += 1;
    }
    assert!(built > 0);
}

/// Valid signatures of keys that are out of the profile.
#[test]
fn refused_keys() {
    let mut rng = rng(2);
    let short = RsaPrivateKey::new(&mut rng, 2047).unwrap();
    let small_exponent = RsaPrivateKey::new_with_exp(&mut rng, 2048, &BigUint::from(3_u8)).unwrap();
    for key in [short, small_exponent] {
        let der = public_der(&key);
        let signature = pkcs1v15::SigningKey::<Sha256>::new(key.clone())
            .sign(b"m")
            .to_vec();
        assert!(theirs_pkcs1(&der, b"m", &signature));
        assert!(!rsa_pkcs1_sha256(&der, b"m", &signature));
        let signature = pss::SigningKey::<Sha256>::new(key)
            .sign_with_rng(&mut rng, b"m")
            .to_vec();
        assert!(!rsa_pss_sha256(&der, b"m", &signature));
    }
}
