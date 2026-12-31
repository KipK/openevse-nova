//! The hashes that the signatures of certificates use.

use sha2::{Digest as _, Sha256, Sha384, Sha512};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

/// 32, 48 or 64 bytes.
pub struct Digest {
    bytes: [u8; 64],
    len: usize,
}

impl Digest {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Hash {
    #[inline(never)]
    pub fn digest(self, message: &[u8]) -> Digest {
        let mut bytes = [0; 64];
        let mut keep = |digest: &[u8]| {
            bytes[..digest.len()].copy_from_slice(digest);
            digest.len()
        };
        let len = match self {
            Self::Sha256 => keep(&Sha256::digest(message)),
            Self::Sha384 => keep(&Sha384::digest(message)),
            Self::Sha512 => keep(&Sha512::digest(message)),
        };
        Digest { bytes, len }
    }
}
