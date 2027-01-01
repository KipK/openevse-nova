//! Signature verification for Nova's TLS client (change `m6-tls-client`, design D2): RSA and
//! ECDSA P-384, sharing one multiplication to save flash.
//!
//! Everything handled here is public (keys, messages, signatures), so **nothing is constant
//! time**. Do not reuse any of it with a secret.
//!
//! Every function is total: whatever the bytes, the answer is `true` for a valid signature and
//! `false` otherwise.

// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

#[cfg(test)]
extern crate std;

pub mod der;
mod hash;
mod mont;
mod p384;
mod rsa;

pub use hash::{Digest, Hash};
pub use p384::verify as ecdsa_p384;
pub use rsa::{
    key_usable as rsa_key_usable, verify_pkcs1 as rsa_pkcs1, verify_pss_sha256 as rsa_pss_sha256,
};
