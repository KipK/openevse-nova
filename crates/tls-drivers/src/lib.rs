//! The cryptography of Nova's TLS client (change `m6-tls-client`, design D1).
//!
//! `embedded-tls` names the functions it needs, and the linker finds them here:
//! - SHA-256, HMAC, AES-128-GCM and the key exchange on P-256 are those of
//!   `embassy-crypto-rustcrypto`;
//! - the random numbers are the bytes of [`give_random`];
//! - signing is not supported. `embedded-tls` links the signature of a client certificate as soon as it
//!   offers the signatures that a server may use. Nova has no client certificate, and checks the
//!   signatures of servers itself (`tls-verify`).

// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(deny(unsafe_code))))]
#![no_std]

#[cfg(feature = "std")]
extern crate std;

use core::cell::RefCell;

use embassy_crypto::driver::{
    P256Ecdsa, P256Point, P256Scalar, P256Signature, P384Ecdsa, P384Point, P384Scalar,
    P384Signature, Rng, Sha384,
};
use embassy_crypto::Error::{self, Unsupported};
// Nothing calls it by name: without this line its drivers would not be linked.
use embassy_crypto_rustcrypto as _;

/// The random bytes of one connection. They are drawn before it starts because the function that the
/// library calls cannot fail, and the generator can.
struct Drawn {
    bytes: [u8; 64],
    used: usize,
    /// More was asked for than drawn.
    overdrawn: bool,
}

const NOTHING: Drawn = Drawn {
    bytes: [0; 64],
    used: 64,
    overdrawn: false,
};

#[cfg(not(feature = "std"))]
fn with<T>(f: impl FnOnce(&mut Drawn) -> T) -> T {
    use critical_section::Mutex;
    static DRAWN: Mutex<RefCell<Drawn>> = Mutex::new(RefCell::new(NOTHING));
    critical_section::with(|cs| f(&mut DRAWN.borrow_ref_mut(cs)))
}

#[cfg(feature = "std")]
use critical_section as _;

#[cfg(feature = "std")]
fn with<T>(f: impl FnOnce(&mut Drawn) -> T) -> T {
    std::thread_local!(static DRAWN: RefCell<Drawn> = const { RefCell::new(NOTHING) });
    DRAWN.with(|drawn| f(&mut drawn.borrow_mut()))
}

/// The random bytes of the next connection: 32 for the secret key of the exchange, then 32 that are sent.
///
/// The library takes them all before its first wait, so to open the connection in the same poll is
/// enough to keep them from any other one.
pub fn give_random(bytes: [u8; 64]) {
    with(|drawn| {
        *drawn = Drawn {
            bytes,
            used: 0,
            overdrawn: false,
        }
    });
}

/// Whether more was asked for than given: what was sent can then be guessed. Forgets what is left.
pub fn take_overdrawn() -> bool {
    with(|drawn| core::mem::replace(drawn, NOTHING).overdrawn)
}

struct Random;

impl Rng for Random {
    fn fill_bytes(buf: &mut [u8]) {
        with(|drawn| {
            for to in buf {
                if let Some(byte) = drawn.bytes.get_mut(drawn.used) {
                    // Taken out: the secret key does not stay here.
                    *to = core::mem::take(byte);
                    drawn.used += 1;
                } else {
                    // Not zero, which a search for a secret key would refuse for ever.
                    *to = 1;
                    drawn.overdrawn = true;
                }
            }
        });
    }
}

struct NoSignature;

impl P256Ecdsa for NoSignature {
    fn public_key(_: &P256Scalar) -> Result<P256Point, Error> {
        Err(Unsupported)
    }
    fn sign(_: &P256Scalar, _: &[u8; 32]) -> Result<P256Signature, Error> {
        Err(Unsupported)
    }
    fn verify(_: &P256Point, _: &[u8; 32], _: &P256Signature) -> Result<(), Error> {
        Err(Unsupported)
    }
}

impl P384Ecdsa for NoSignature {
    fn public_key(_: &P384Scalar) -> Result<P384Point, Error> {
        Err(Unsupported)
    }
    fn sign(_: &P384Scalar, _: &[u8; 48]) -> Result<P384Signature, Error> {
        Err(Unsupported)
    }
    fn verify(_: &P384Point, _: &[u8; 48], _: &P384Signature) -> Result<(), Error> {
        Err(Unsupported)
    }
}

/// The library computes it in one place only, to sign with a P-384 key of the client: Nova gives it no
/// key. It cannot answer with an error, and a wrong digest must not pass for one. The real driver would
/// add about 900 B to the image.
impl Sha384 for NoSignature {
    type Context = ();
    fn init() {
        unreachable!("no client key")
    }
    fn update(_: &mut (), _: &[u8]) {}
    fn finalize(_: (), _: &mut [u8; 48]) {}
}

/// Each macro exports its functions under the names that `embassy-crypto` calls.
#[allow(unsafe_code)]
mod exported {
    use super::{NoSignature, Random};

    embassy_crypto::rng_impl!(Random);
    embassy_crypto::p256_ecdsa_impl!(NoSignature);
    embassy_crypto::p384_ecdsa_impl!(NoSignature);
    embassy_crypto::sha384_impl!(NoSignature);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_bytes_are_given_once_and_no_more_than_drawn() {
        give_random(core::array::from_fn(|i| i as u8));
        let mut drawn = [0xff; 64];
        Random::fill_bytes(&mut drawn[..32]);
        Random::fill_bytes(&mut drawn[32..]);
        assert!(drawn.iter().copied().eq(0..64));
        assert!(!take_overdrawn());

        give_random([7; 64]);
        Random::fill_bytes(&mut [0; 64]);
        Random::fill_bytes(&mut [0; 1]);
        assert!(take_overdrawn());
        // Said once.
        assert!(!take_overdrawn());
    }
}
