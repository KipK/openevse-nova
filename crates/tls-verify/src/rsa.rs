//! RSA signature verification (RFC 8017): keys of 2048 to 4096 bits, public
//! exponent 65537 only.

use sha2::{Digest, Sha256};

use crate::{der, mont, Hash};

const MIN_BITS: usize = 2048;
const MAX_WORDS: usize = 4096 / 32;
const MAX_BYTES: usize = 4096 / 8;
const HASH_LEN: usize = 32;
const SALT_LEN: usize = 32;

/// The DER that precedes the digest in a PKCS#1 v1.5 signature (RFC 8017, section 9.2, note 1).
/// Three bytes depend on the hash: two lengths and the end of its identifier.
const fn digest_info(hash: Hash) -> [u8; 19] {
    let (id, len) = match hash {
        Hash::Sha256 => (1, 32),
        Hash::Sha384 => (2, 48),
        Hash::Sha512 => (3, 64),
    };
    let all = 17 + len;
    [
        0x30, all, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, id,
        0x05, 0x00, 0x04, len,
    ]
}

/// What a signature gives once raised to the public exponent: as long as the modulus.
struct Opened {
    bytes: [u8; MAX_BYTES],
    len: usize,
    modulus_bits: usize,
}

/// Whether signatures of this DER `RSAPublicKey` can be checked.
pub fn key_usable(key: &[u8]) -> bool {
    modulus(key).is_some()
}

/// The modulus of a key that is taken, and its length in bits.
fn modulus(key: &[u8]) -> Option<(&[u8], usize)> {
    let mut input = key;
    let mut fields = der::read(&mut input, der::SEQUENCE)?;
    let modulus = der::unsigned(&mut fields)?;
    let exponent = der::unsigned(&mut fields)?;
    if !input.is_empty() || !fields.is_empty() || exponent != [1, 0, 1] {
        return None;
    }

    let modulus_bits = modulus.len() * 8 - modulus.first()?.leading_zeros() as usize;
    (MIN_BITS..=MAX_BYTES * 8)
        .contains(&modulus_bits)
        .then_some((modulus, modulus_bits))
}

/// signature^65537 mod n, for a DER `RSAPublicKey`.
fn open(key: &[u8], signature: &[u8]) -> Option<Opened> {
    let (modulus, modulus_bits) = modulus(key)?;
    let len = modulus.len();
    if signature.len() != len {
        return None;
    }
    let words = len.div_ceil(4);
    let mut n = [0; MAX_WORDS];
    let n = &mut n[..words];
    mont::load(n, modulus);
    let mut s = [0; MAX_WORDS];
    let s = &mut s[..words];
    mont::load(s, signature);
    if n[0] & 1 == 0 || !mont::less_than(s, n) {
        return None;
    }

    // Into Montgomery form by doubling: s * 2^(32 * words) mod n.
    let mut a = [0; MAX_WORDS];
    let a = &mut a[..words];
    a.copy_from_slice(s);
    for _ in 0..words * 32 {
        let mut carry = 0;
        for x in a.iter_mut() {
            let next = *x >> 31;
            *x = *x << 1 | carry;
            carry = next;
        }
        mont::reduce_once(a, carry != 0, n);
    }
    let n0 = mont::neg_inverse(n[0]);
    let mut t = [0; MAX_WORDS];
    let t = &mut t[..words];
    // 65537 = 2^16 + 1: sixteen squares, then one product. The product by the plain `s`
    // also leaves the Montgomery form.
    for _ in 0..8 {
        mont::mul(t, a, a, n, n0);
        mont::mul(a, t, t, n, n0);
    }
    mont::mul(t, a, s, n, n0);

    let mut bytes = [0; MAX_BYTES];
    for (i, byte) in bytes[..len].iter_mut().rev().enumerate() {
        *byte = (t[i / 4] >> (8 * (i % 4))) as u8;
    }
    Some(Opened {
        bytes,
        len,
        modulus_bits,
    })
}

/// RSASSA-PKCS1-v1_5. `key` is a DER `RSAPublicKey`.
#[inline(never)]
pub fn verify_pkcs1(hash: Hash, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Some(opened) = open(key, signature) else {
        return false;
    };
    // The whole block is fixed: 00 01 FF..FF 00 DigestInfo digest. Nothing is parsed.
    let expected = hash.digest(message);
    let expected = expected.as_bytes();
    let em = &opened.bytes[..opened.len];
    let (head, digest) = em.split_at(em.len() - expected.len());
    let (head, info) = head.split_at(head.len() - digest_info(hash).len());
    matches!(head, [0, 1, padding @ .., 0] if padding.iter().all(|&b| b == 0xff))
        && info == digest_info(hash)
        && digest == expected
}

/// RSASSA-PSS with SHA-256, MGF1 with SHA-256 and a salt of 32 bytes, as TLS 1.3 and the
/// certificates use it. `key` is a DER `RSAPublicKey`.
#[inline(never)]
pub fn verify_pss_sha256(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Some(mut opened) = open(key, signature) else {
        return false;
    };
    // The encoded message has one bit less than the modulus, so it can be one byte shorter;
    // that byte must then be zero.
    let em_bits = opened.modulus_bits - 1;
    let em_len = em_bits.div_ceil(8);
    let (before, em) = opened.bytes[..opened.len].split_at_mut(opened.len - em_len);
    let Some((&mut 0xbc, em)) = em.split_last_mut() else {
        return false;
    };
    let (db, hash) = em.split_at_mut(em.len() - HASH_LEN);
    let mask = 0xff_u8 >> (8 * em_len - em_bits);
    if before.iter().any(|&b| b != 0) || db[0] & !mask != 0 {
        return false;
    }
    for (counter, chunk) in (0_u32..).zip(db.chunks_mut(HASH_LEN)) {
        let block = Sha256::new()
            .chain_update(&*hash)
            .chain_update(counter.to_be_bytes())
            .finalize();
        chunk.iter_mut().zip(block).for_each(|(x, y)| *x ^= y);
    }
    db[0] &= mask;
    let (zeros, salt) = db.split_at(db.len() - SALT_LEN);
    matches!(zeros, [zeros @ .., 1] if zeros.iter().all(|&b| b == 0))
        && Sha256::new()
            .chain_update([0; 8])
            .chain_update(Sha256::digest(message))
            .chain_update(salt)
            .finalize()[..]
            == *hash
}
