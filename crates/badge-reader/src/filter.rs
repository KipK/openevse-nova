//! From polls to presentations (spec `rfid-access`, "A held badge counts once").

use crate::BadgeNumber;

/// Empty polls in a row that make the field clear, at least.
pub const CLEAR_EMPTY_POLLS: u32 = 4;
/// Time those polls span, at least: a little less than three times the 500 ms between two polls. A
/// badge taken away is seen removed after about 2 s; the guides say 3 s.
pub const CLEAR_SPAN_MS: u64 = 1400;
/// Without a completed poll for longer than this, the reader has failed (design D7).
pub const FAILED_AFTER_MS: u64 = 10_000;

/// Says when a poll is a new presentation.
///
/// A badge counts when the field has been seen clear since the last one. It is never clear at
/// boot, nor after a failure of the reader: the first poll completed more than
/// [`FAILED_AFTER_MS`] after the previous one needs a clear field again. A shorter run of failed
/// polls keeps what was seen, so that one failed exchange asks nobody to present twice; it only
/// restarts a count of empty polls under way.
#[derive(Debug, Default)]
pub struct PresentationFilter {
    clear: bool,
    empty_polls: u32,
    empty_since_ms: u64,
    completed_ms: Option<u64>,
}

impl PresentationFilter {
    pub const fn new() -> Self {
        Self {
            clear: false,
            empty_polls: 0,
            empty_since_ms: 0,
            completed_ms: None,
        }
    }

    /// Takes the result of one poll that ended at `now_ms`, and returns the badge newly
    /// presented, if any.
    pub fn observe<E>(
        &mut self,
        poll: &Result<Option<BadgeNumber>, E>,
        now_ms: u64,
    ) -> Option<BadgeNumber> {
        let Ok(badge) = *poll else {
            self.empty_polls = 0;
            return None;
        };
        if self
            .completed_ms
            .replace(now_ms)
            .is_some_and(|last| now_ms.saturating_sub(last) > FAILED_AFTER_MS)
        {
            self.clear = false;
            self.empty_polls = 0;
        }
        match badge {
            None => {
                if self.empty_polls == 0 {
                    self.empty_since_ms = now_ms;
                }
                self.empty_polls = self.empty_polls.saturating_add(1);
                if self.empty_polls >= CLEAR_EMPTY_POLLS
                    && now_ms.saturating_sub(self.empty_since_ms) >= CLEAR_SPAN_MS
                {
                    self.clear = true;
                }
                None
            }
            Some(number) => {
                self.empty_polls = 0;
                core::mem::take(&mut self.clear).then_some(number)
            }
        }
    }
}
