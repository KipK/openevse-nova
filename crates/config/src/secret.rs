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
