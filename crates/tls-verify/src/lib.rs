//! Signature verification for Nova's TLS client (change `m6-tls-client`, design D2): RSA with
//! SHA-256 and ECDSA P-384 with SHA-384, sharing one multiplication to save flash.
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
mod mont;
mod p384;
mod rsa;

pub use p384::verify_sha384 as ecdsa_p384_sha384;
pub use rsa::{verify_pkcs1_sha256 as rsa_pkcs1_sha256, verify_pss_sha256 as rsa_pss_sha256};
