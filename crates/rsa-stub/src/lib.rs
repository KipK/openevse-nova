//! Stands in for the `rsa` crate (change `m6-tls-client`, design D1).
//!
//! `embedded-tls` offers RSA signatures, which the servers of GitHub need, only together with the code
//! that signs with an RSA client certificate. Nova has no client certificate, and checks the signatures
//! of servers itself (`tls-verify`): the real crate would add 57,776 bytes to the image for nothing.
//!
//! Here a key cannot exist, so nothing can sign. Only what `embedded-tls` names is present.
//!
//! To be removed, with its `[patch.crates-io]` lines in both workspaces, once `embedded-tls` can offer
//! signatures without the code that makes them.

// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

pub use {rand_core, sha2, signature};

/// Has no value.
#[derive(Clone)]
pub enum PrivateKey {}

pub mod pss {
    use core::marker::PhantomData;

    use rand_core::TryCryptoRng;
    use signature::{Error, RandomizedSigner, SignatureEncoding};

    pub struct SigningKey<D>(super::PrivateKey, PhantomData<D>);

    impl<D> SigningKey<D> {
        pub fn new(key: super::PrivateKey) -> Self {
            Self(key, PhantomData)
        }
    }

    impl<D> RandomizedSigner<Signature> for SigningKey<D> {
        fn try_sign_with_rng<R: TryCryptoRng + ?Sized>(
            &self,
            _: &mut R,
            _: &[u8],
        ) -> Result<Signature, Error> {
            match self.0 {}
        }
    }

    /// Never made. What follows is what the trait [`SignatureEncoding`] asks for.
    #[derive(Clone)]
    pub struct Signature;

    impl SignatureEncoding for Signature {
        type Repr = [u8; 0];
    }

    impl TryFrom<&[u8]> for Signature {
        type Error = Error;
        fn try_from(_: &[u8]) -> Result<Self, Error> {
            Err(Error::new())
        }
    }

    impl TryFrom<Signature> for [u8; 0] {
        type Error = Error;
        fn try_from(_: Signature) -> Result<Self, Error> {
            Err(Error::new())
        }
    }
}
