use core::fmt;

/// A secret of at most `N` bytes. `Debug` prints `<redacted>`, there is no `Display` and
/// no serde impl: only [`Secret::expose`] yields the bytes, for the Wi-Fi/MQTT client and
/// the persisted DTOs (design D7).
#[derive(Clone, PartialEq, Eq)]
pub struct Secret<const N: usize>(heapless::Vec<u8, N>);

impl<const N: usize> Secret<N> {
    pub const fn empty() -> Self {
        Secret(heapless::Vec::new())
    }

    /// `None` when `bytes` does not fit.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        heapless::Vec::from_slice(bytes).ok().map(Secret)
    }

    pub fn is_set(&self) -> bool {
        !self.0.is_empty()
    }

    /// Copy `bytes` in place, wiping what was there. `false` (and the secret left empty) when
    /// it does not fit.
    pub fn set(&mut self, bytes: &[u8]) -> bool {
        self.wipe();
        self.0.extend_from_slice(bytes).is_ok()
    }

    /// Overwrite every byte of the buffer with zeros, then empty it (design I13: the candidate
    /// password does not outlive its join in the heap slot). The crate forbids `unsafe`, so no
    /// volatile write: the fence and `black_box` keep the compiler from dropping the stores.
    pub fn wipe(&mut self) {
        let _ = self.0.resize(N, 0);
        self.0.fill(0);
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        core::hint::black_box(self.0.as_slice());
        self.0.clear();
    }

    pub fn expose(&self) -> &[u8] {
        &self.0
    }
}

impl<const N: usize> Default for Secret<N> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<const N: usize> fmt::Debug for Secret<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// A dropped secret is wiped (design I13): a copy that goes out of scope leaves no password.
impl<const N: usize> Drop for Secret<N> {
    fn drop(&mut self) {
        self.wipe();
    }
}
