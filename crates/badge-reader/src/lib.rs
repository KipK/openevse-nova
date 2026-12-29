//! Badge reader (change `m4-rfid`, design D7): the interface that the firmware task polls, the
//! PN532 driver, and the filter that turns polls into presentations.
//!
//! A badge number is private (spec `rfid-access`, "Badge numbers stay on the charger"): the type
//! that carries it prints no digit, and no error carries a byte received from the reader.

// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

mod bus;
mod filter;
mod frame;
mod pn532;

pub use bus::{end_transfer, BusLines, ClockHeld};
pub use filter::{PresentationFilter, CLEAR_EMPTY_POLLS, CLEAR_SPAN_MS, FAILED_AFTER_MS};
pub use frame::FrameError;
pub use pn532::{
    Pn532, Pn532Error, ADDRESS, READY_CHECKS, READY_INTERVAL_MS, WRITE_RETRY_MS, WRITE_TRIES,
};

/// Longest ISO 14443-A number.
pub const MAX_NUMBER_BYTES: usize = 10;

/// The number of an ISO 14443-A badge: 4, 7 or 10 bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct BadgeNumber {
    len: u8,
    // Zero after `len`, so the derived equality compares numbers.
    bytes: [u8; MAX_NUMBER_BYTES],
}

impl BadgeNumber {
    /// `None` unless `number` has 4, 7 or 10 bytes.
    pub fn new(number: &[u8]) -> Option<Self> {
        if !matches!(number.len(), 4 | 7 | 10) {
            return None;
        }
        let mut bytes = [0; MAX_NUMBER_BYTES];
        bytes[..number.len()].copy_from_slice(number);
        Some(Self {
            len: number.len() as u8,
            bytes,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }
}

impl core::fmt::Debug for BadgeNumber {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("BadgeNumber(..)")
    }
}

/// A source of badges: the PN532, or the simulated reader of the emulator images.
// The one caller is a task of a single-threaded executor, so the future needs no `Send` bound.
#[allow(async_fn_in_trait)]
pub trait BadgeReader {
    type Error: core::fmt::Debug;

    /// Whether the bus itself failed, rather than what the reader answered: the recovery of a
    /// failed transfer may block its caller, so the next try waits longer.
    fn is_bus_error(error: &Self::Error) -> bool;

    /// One completed look at the field: the badge in it, or `None` when it is empty.
    async fn poll(&mut self) -> Result<Option<BadgeNumber>, Self::Error>;
}
