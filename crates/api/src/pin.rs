//! Installer PIN: validation, hash creation and verification (design D11, task 4.1).
//!
//! PBKDF2-HMAC-SHA256 is resumable: [`Pbkdf2::step`] runs at most `max_iterations` iterations
//! and returns, so the caller (core 0 only) can yield between steps. Each iteration clones a
//! pre-keyed HMAC state, so it costs two SHA-256 blocks, not four. Salt and iteration count come
//! from the caller; nothing here reads a RNG or a clock.

use config::PinRecord;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

#[cfg(test)]
std::thread_local! {
    /// Iterations run by this test thread, to prove that a refused step hashes nothing.
    pub(crate) static ITERATIONS_RUN: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// `PinRecord::alg` value for PBKDF2-HMAC-SHA256.
pub const PIN_ALG_PBKDF2_SHA256: u8 = 1;
pub const PIN_MIN_LEN: usize = 6;
pub const PIN_MAX_LEN: usize = 32;
/// Iterations per step the firmware runs between two yields (design D11).
pub const STEP_ITERATIONS: u32 = 1000;
/// Iteration count of a new PIN record (design D11, proposed default: about 0.25 s at the L2
/// measured cost; task 8.1 confirms it on hardware). Stored per record, so it can change later.
pub const NEW_PIN_ITERATIONS: u32 = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinError {
    /// Shorter than 6 or longer than 32 bytes.
    Length,
    /// A byte outside printable ASCII (0x20..=0x7E).
    Character,
}

/// A PIN is 6 to 32 printable ASCII characters. The input never appears in the error.
pub fn validate_pin(pin: &[u8]) -> Result<(), PinError> {
    if !(PIN_MIN_LEN..=PIN_MAX_LEN).contains(&pin.len()) {
        return Err(PinError::Length);
    }
    if pin.iter().all(|b| (0x20..=0x7e).contains(b)) {
        Ok(())
    } else {
        Err(PinError::Character)
    }
}

/// Constant-time equality (`subtle`); the length is not secret in any caller.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    bool::from(a.ct_eq(b))
}

/// One 32-byte PBKDF2 output block, computed in resumable steps.
pub struct Pbkdf2 {
    mac: HmacSha256,
    u: [u8; 32],
    t: [u8; 32],
    remaining: u32,
}

impl Pbkdf2 {
    /// Block `block_index` (1-based) of PBKDF2-HMAC-SHA256. The PIN record uses block 1; other
    /// blocks exist so the RFC 7914 section 11 vectors (64-byte outputs) can be checked.
    /// `iterations` of 0 is treated as 1.
    pub fn new(password: &[u8], salt: &[u8], block_index: u32, iterations: u32) -> Self {
        // HMAC accepts any key length, so `new_from_slice` cannot fail.
        let mac = HmacSha256::new_from_slice(password).expect("HMAC takes any key length");
        let mut first = mac.clone();
        first.update(salt);
        first.update(&block_index.to_be_bytes());
        let u: [u8; 32] = first.finalize().into_bytes().into();
        Self {
            mac,
            u,
            t: u,
            remaining: iterations.saturating_sub(1),
        }
    }

    /// Runs up to `max_iterations` more iterations (`0` counts as `1`, so a caller cannot
    /// stall). `Some(block)` once all are done.
    pub fn step(&mut self, max_iterations: u32) -> Option<[u8; 32]> {
        let n = self.remaining.min(max_iterations.max(1));
        #[cfg(test)]
        ITERATIONS_RUN.with(|c| c.set(c.get() + n));
        for _ in 0..n {
            let mut m = self.mac.clone();
            m.update(&self.u);
            self.u = m.finalize().into_bytes().into();
            for (t, u) in self.t.iter_mut().zip(&self.u) {
                *t ^= u;
            }
        }
        self.remaining -= n;
        (self.remaining == 0).then_some(self.t)
    }

    /// Every iteration ran: a further `step` runs none and returns the block.
    pub fn is_done(&self) -> bool {
        self.remaining == 0
    }
}

/// Derives a new [`PinRecord`] in steps. The PIN must already have passed [`validate_pin`].
pub struct PinHasher {
    kdf: Pbkdf2,
    iterations: u32,
    salt: [u8; 16],
}

#[derive(Debug)]
pub enum HashError {
    /// The PIN is not 6 to 32 printable ASCII characters.
    Pin(PinError),
    /// The iteration count is outside what the record validator accepts.
    Iterations(config::FieldError),
}

impl PinHasher {
    /// `salt` is 16 bytes from the hardware RNG. A PIN that fails [`validate_pin`] or an
    /// iteration count the record validator refuses gives no record.
    pub fn new(pin: &[u8], salt: [u8; 16], iterations: u32) -> Result<Self, HashError> {
        validate_pin(pin).map_err(HashError::Pin)?;
        let probe = PinRecord {
            alg: PIN_ALG_PBKDF2_SHA256,
            iterations,
            salt,
            hash: [0; 32],
        };
        config::validate_pin_record(&probe).map_err(HashError::Iterations)?;
        Ok(Self {
            kdf: Pbkdf2::new(pin, &salt, 1, iterations),
            iterations,
            salt,
        })
    }

    /// Every iteration ran: a further `step` runs none and returns the record.
    pub fn is_done(&self) -> bool {
        self.kdf.is_done()
    }

    pub fn step(&mut self, max_iterations: u32) -> Option<PinRecord> {
        self.kdf.step(max_iterations).map(|hash| PinRecord {
            alg: PIN_ALG_PBKDF2_SHA256,
            iterations: self.iterations,
            salt: self.salt,
            hash,
        })
    }
}

/// Checks a candidate PIN against a stored record in steps. A PIN that cannot be valid, or a
/// record with an unknown algorithm, never matches and answers at the first step without
/// hashing: it is a wrong PIN and counts (design D11).
pub struct PinVerifier {
    kdf: Pbkdf2,
    expected: [u8; 32],
    never_matches: bool,
}

impl PinVerifier {
    pub fn new(record: &PinRecord, pin: &[u8]) -> Self {
        Self {
            kdf: Pbkdf2::new(pin, &record.salt, 1, record.iterations),
            expected: record.hash,
            never_matches: record.alg != PIN_ALG_PBKDF2_SHA256 || validate_pin(pin).is_err(),
        }
    }

    /// The answer is known: a further `step` runs no iteration.
    pub fn is_done(&self) -> bool {
        self.never_matches || self.kdf.is_done()
    }

    /// `None` while iterations remain, then `Some(matches)` (again on every later call).
    pub fn step(&mut self, max_iterations: u32) -> Option<bool> {
        if self.never_matches {
            return Some(false);
        }
        self.kdf
            .step(max_iterations)
            .map(|h| ct_eq(&h, &self.expected))
    }
}

#[cfg(test)]
mod tests {
    extern crate alloc;
    use super::*;
    use alloc::vec::Vec;

    fn derive(pw: &[u8], salt: &[u8], iters: u32, dk_len: usize, chunk: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut i = 1;
        while out.len() < dk_len {
            let mut k = Pbkdf2::new(pw, salt, i, iters);
            let block = loop {
                if let Some(b) = k.step(chunk) {
                    break b;
                }
            };
            out.extend_from_slice(&block);
            i += 1;
        }
        out.truncate(dk_len);
        out
    }

    fn hex(s: &str) -> Vec<u8> {
        let s: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
        s.chunks(2)
            .map(|c| u8::from_str_radix(core::str::from_utf8(c).unwrap(), 16).unwrap())
            .collect()
    }

    #[test]
    fn rfc7914_vector_1_passwd_salt_c1() {
        let want = hex("55 ac 04 6e 56 e3 08 9f ec 16 91 c2 25 44 b6 05
                        f9 41 85 21 6d de 04 65 e6 8b 9d 57 c2 0d ac bc
                        49 ca 9c cc f1 79 b6 45 99 16 64 b3 9d 77 ef 31
                        7c 71 b8 45 b1 e3 0b d5 09 11 20 41 d3 a1 97 83");
        assert_eq!(derive(b"passwd", b"salt", 1, 64, 1), want);
    }

    #[test]
    fn rfc7914_vector_2_password_nacl_c80000() {
        let want = hex("4d dc d8 f6 0b 98 be 21 83 0c ee 5e f2 27 01 f9
                        64 1a 44 18 d0 4c 04 14 ae ff 08 87 6b 34 ab 56
                        a1 d4 25 a1 22 58 33 54 9a db 84 1b 51 c9 b3 17
                        6a 27 2b de bb a1 d0 78 47 8f 62 b3 97 f3 3c 8d");
        assert_eq!(derive(b"Password", b"NaCl", 80000, 64, 1000), want);
    }

    #[test]
    fn chunks_of_1_1000_and_all_give_the_same_hash() {
        let a = derive(b"482916", b"0123456789abcdef", 2500, 32, 1);
        let b = derive(b"482916", b"0123456789abcdef", 2500, 32, 1000);
        let c = derive(b"482916", b"0123456789abcdef", 2500, 32, u32::MAX);
        assert_eq!(a, b);
        assert_eq!(b, c);
    }

    fn record(pin: &[u8], salt: [u8; 16], iterations: u32) -> PinRecord {
        let mut h = PinHasher::new(pin, salt, iterations).unwrap();
        h.step(u32::MAX).unwrap()
    }

    /// Records as `sha2` 0.10 and `hmac` 0.12 wrote them, which units in the field hold; the hashes are
    /// those of Python's `hashlib.pbkdf2_hmac`. A change of hash library must not lock an installer out
    /// (change `update-dependencies` 1.4).
    #[test]
    fn a_stored_record_is_still_accepted_and_hashed_the_same() {
        let cases: [(&[u8], u8, u32, &str); 2] = [
            (
                b"482916",
                0x10,
                NEW_PIN_ITERATIONS,
                "0a35874bbf72cd5bff7d86cdad8883a9472050c8a717b182b9c07a395657e543",
            ),
            (
                b"correct horse battery staple 32b",
                0xe0,
                1000,
                "9c204627e3af1688ebe45ff1c88731d6fa26297f017363146cc0532adac9a953",
            ),
        ];
        for (pin, first_salt_byte, iterations, want) in cases {
            let salt = core::array::from_fn(|i| first_salt_byte + i as u8);
            let stored = PinRecord {
                alg: PIN_ALG_PBKDF2_SHA256,
                iterations,
                salt,
                hash: hex(want).try_into().unwrap(),
            };
            assert_eq!(PinVerifier::new(&stored, pin).step(u32::MAX), Some(true));
            assert_eq!(record(pin, salt, iterations).hash, stored.hash);
        }
    }

    #[test]
    fn scenario_pin_too_short() {
        assert_eq!(validate_pin(b"4829"), Err(PinError::Length));
        assert_eq!(validate_pin(b"12345"), Err(PinError::Length));
        assert_eq!(validate_pin(b"123456"), Ok(()));
        assert_eq!(validate_pin(&[b'a'; 32]), Ok(()));
        assert_eq!(validate_pin(&[b'a'; 33]), Err(PinError::Length));
        assert_eq!(validate_pin(b"12345\x7f"), Err(PinError::Character));
        assert_eq!(validate_pin("12345é".as_bytes()), Err(PinError::Character));
    }

    #[test]
    fn scenario_same_pin_different_salt() {
        let a = record(b"482916", [1; 16], 1000);
        let b = record(b"482916", [2; 16], 1000);
        assert_ne!(a.hash, b.hash);
    }

    #[test]
    fn verifier_accepts_right_pin_and_rejects_wrong_pin() {
        let r = record(b"482916", [7; 16], 1000);
        let mut ok = PinVerifier::new(&r, b"482916");
        assert_eq!(ok.step(10), None);
        assert_eq!(ok.step(u32::MAX), Some(true));
        let mut bad = PinVerifier::new(&r, b"482917");
        assert_eq!(bad.step(u32::MAX), Some(false));
    }

    #[test]
    fn verifier_refuses_unknown_algorithm_and_hasher_refuses_bad_iterations() {
        let mut r = record(b"482916", [7; 16], 1000);
        r.alg = 2;
        assert_eq!(PinVerifier::new(&r, b"482916").step(1), Some(false));
        assert!(PinHasher::new(b"482916", [0; 16], 999).is_err());
        assert!(PinHasher::new(b"482916", [0; 16], 100_001).is_err());
    }

    #[test]
    fn hasher_gives_no_record_for_an_invalid_pin() {
        assert!(matches!(
            PinHasher::new(b"4829", [0; 16], 1000),
            Err(HashError::Pin(PinError::Length))
        ));
    }

    #[test]
    fn invalid_pin_never_matches_even_if_its_hash_was_stored() {
        // A record made from a 4-character PIN by other means must not verify it.
        let mut r = record(b"482916", [7; 16], 1000);
        r.hash = Pbkdf2::new(b"4829", &r.salt, 1, 1000)
            .step(u32::MAX)
            .unwrap();
        assert_eq!(PinVerifier::new(&r, b"4829").step(1), Some(false));
    }

    #[test]
    fn a_finished_step_runs_no_more_iterations() {
        let r = record(b"482916", [7; 16], 1000);
        let mut v = PinVerifier::new(&r, b"482916");
        assert!(!v.is_done());
        assert_eq!(v.step(u32::MAX), Some(true));
        assert!(v.is_done());
        let before = ITERATIONS_RUN.with(|c| c.get());
        assert_eq!(v.step(1000), Some(true));
        assert_eq!(ITERATIONS_RUN.with(|c| c.get()), before);
        let mut h = PinHasher::new(b"482916", [7; 16], 1000).unwrap();
        assert!(h.step(u32::MAX).is_some() && h.is_done());
        // A PIN that can never match is known at once, with no iteration.
        assert!(PinVerifier::new(&r, b"4829").is_done());
    }

    #[test]
    fn step_zero_makes_progress() {
        let mut k = Pbkdf2::new(b"482916", b"salt", 1, 3);
        assert_eq!(k.step(0), None);
        assert!(k.step(0).is_some());
    }

    #[test]
    fn ct_eq_compares_content_and_length() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }

    #[test]
    fn debug_of_record_hides_salt_and_hash() {
        let r = record(b"482916", [0xAB; 16], 1000);
        let s = alloc::format!("{r:?}");
        assert!(s.contains("<redacted>") && !s.contains("171"));
    }
}
