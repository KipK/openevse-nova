//! What a download does next, and what it tries again (change `m6-github-update`, design D4b). Without
//! I/O nor a clock: the glue asks [`Attempts::next`] before each step, does it, and reports what came
//! of it.
//!
//! - Until the first range is there, the first failure ends the update.
//! - After it, a failure of the network leads to another opening, [`REOPEN_WAIT_MS`] later at the
//!   earliest, with an address and without a change of the user to store.
//! - A store that holds the openings back for [`STORE_WAIT_MAX_MS`] ends the update, which would
//!   otherwise keep the charger paused for a store that fails.
//! - A refused certificate, or an answer other than the one expected, ends the update at any time.
//! - [`OPENINGS_WITHOUT_A_RANGE`], [`OPENINGS`] and [`DOWNLOAD_MAX_MS`] bound all of it.
//!
//! The state lives in the request's future: a restart or a dropped request forgets it.

use super::site::DownloadFailure;
use crate::error::ApiError;

/// From the start of the download to its last byte, waits and flash calls included. The update hold
/// must outlast it with what comes before and after (400 s, `evse-core`).
pub const DOWNLOAD_MAX_MS: u64 = 300_000;
/// Between the end of a connection and the opening of the next one.
pub const REOPEN_WAIT_MS: u64 = 2_000;
/// The longest wait without a break for a store, before any opening.
pub const STORE_WAIT_MAX_MS: u64 = 10_000;
/// Openings in a row that gave no range.
pub const OPENINGS_WITHOUT_A_RANGE: u8 = 3;
/// Openings in all: a site that closes after each range would cause hundreds of them.
pub const OPENINGS: u8 = 10;
/// The longest [`Step::Wait`], so that a restart is seen in time.
const LOOK_EVERY_MS: u64 = 250;

/// What the glue reads in the same step as [`Attempts::next`], with no `.await` in between nor before
/// it acts on the answer.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    /// Monotonic.
    pub now_ms: u64,
    /// The station has an address.
    pub has_address: bool,
    /// A change of the user is due or being stored: an opening would delay it. The caller first makes
    /// the configuration observe the latest published state, as `reset::restart_waits_for_user_write`
    /// does, or an Off that was just answered is missed.
    pub user_write_waits: bool,
    /// A restart or a factory reset was asked. Seen during a wait of the network, it ends that wait and
    /// the connection, and [`Attempts::next`] gives the answer.
    pub restart_asked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Wait this long, then ask again.
    Wait { ms: u64 },
    /// Resolve the name, connect, do the handshake.
    Open,
    /// Ask for the next range on the connection.
    Ask,
}

#[derive(Debug)]
pub struct Attempts {
    ends_at_ms: u64,
    /// When the next opening may start; `None` while a connection is open.
    open_at_ms: Option<u64>,
    /// Since when a store holds the next opening back.
    store_since_ms: Option<u64>,
    openings: u8,
    without_a_range: u8,
    has_range: bool,
}

impl Attempts {
    /// To be made right before the first [`Self::next`]: the time of the download starts here.
    pub fn new(now_ms: u64) -> Self {
        Self {
            ends_at_ms: now_ms.saturating_add(DOWNLOAD_MAX_MS),
            open_at_ms: Some(now_ms),
            store_since_ms: None,
            openings: 0,
            without_a_range: 0,
            has_range: false,
        }
    }

    /// The next step, or the error that ends the update. Not to be asked once the last byte is there:
    /// the switch then goes on, whatever the time.
    pub fn next(&mut self, now: &Now) -> Result<Step, ApiError> {
        let left_ms = self.time_left(now)?;
        let Some(open_at_ms) = self.open_at_ms else {
            return Ok(Step::Ask);
        };
        if now.user_write_waits {
            let since_ms = *self.store_since_ms.get_or_insert(now.now_ms);
            if now.now_ms.saturating_sub(since_ms) >= STORE_WAIT_MAX_MS {
                return Err(ApiError::Busy);
            }
        } else {
            self.store_since_ms = None;
        }
        let pause_ms = open_at_ms.saturating_sub(now.now_ms);
        // Without an address the first opening fails at once, and says so to the user.
        let reachable = now.has_address || self.openings == 0;
        if pause_ms == 0 && reachable && !now.user_write_waits {
            self.open_at_ms = None;
            self.openings = self.openings.saturating_add(1);
            self.without_a_range = self.without_a_range.saturating_add(1);
            return Ok(Step::Open);
        }
        let ms = if pause_ms == 0 {
            LOOK_EVERY_MS
        } else {
            pause_ms
        };
        Ok(Step::Wait {
            ms: ms.min(LOOK_EVERY_MS).min(left_ms),
        })
    }

    /// A whole range is there.
    pub fn received(&mut self) {
        self.has_range = true;
        self.without_a_range = 0;
    }

    /// The opening or the range failed, and the connection is gone. `Ok`: the download goes on with
    /// [`Self::next`]. `Err`: what ends the update.
    ///
    /// Not for a refusal of the image or of its sector, which ends the update: its `Busy` would be
    /// taken for that of a handshake.
    pub fn failed(&mut self, now: &Now, error: ApiError) -> Result<(), ApiError> {
        self.time_left(now)?;
        if !is_passing(error)
            || !self.has_range
            || self.without_a_range >= OPENINGS_WITHOUT_A_RANGE
            || self.openings >= OPENINGS
        {
            return Err(error);
        }
        self.open_at_ms = Some(now.now_ms.saturating_add(REOPEN_WAIT_MS));
        Ok(())
    }

    /// `limit_ms`, the longest a wait of the network may last, cut at what is left of the download.
    pub fn at_most(&self, limit_ms: u64, now_ms: u64) -> u64 {
        limit_ms.min(self.left_ms(now_ms))
    }

    /// What is left, or what ends the update whatever else happened: a restart, then the time.
    fn time_left(&self, now: &Now) -> Result<u64, ApiError> {
        if now.restart_asked {
            return Err(ApiError::Busy);
        }
        match self.left_ms(now.now_ms) {
            0 => Err(DownloadFailure::Timeout.into()),
            left_ms => Ok(left_ms),
        }
    }

    fn left_ms(&self, now_ms: u64) -> u64 {
        self.ends_at_ms.saturating_sub(now_ms)
    }
}

/// A failure that another opening may not meet. `Busy`: no memory for the handshake.
fn is_passing(error: ApiError) -> bool {
    use DownloadFailure::{Dns, Tcp, Timeout, TlsHandshake};
    matches!(
        error,
        ApiError::Busy
            | ApiError::DownloadFailed {
                reason: Dns | Tcp | Timeout | TlsHandshake
            }
    )
}

#[cfg(test)]
mod tests;
