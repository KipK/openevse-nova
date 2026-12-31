//! The overrun signal (change `m5-overrun-signal`, design D2 to D4): when it is on, its two steps,
//! and the wait after a pause by it.
//!
//! It can only lower. [`Overrun`] says what the signal asks for; the [`super::shedder::Shedder`],
//! its owner, applies that to the cap in force. All in RAM: a restart ends it.

use core::mem;

use crate::charger::{DEFAULT_RESUME_DWELL_MS, MIN_OFF_MS};
use crate::measurement::{on_off_milli, RawReading, Received};

/// An "on" counts for this long after its receipt.
const REPEAT_MS: u64 = 900_000;

/// No rise for this long at least after a restart, whatever the rise filter: `$FE` comes after the
/// resume dwell and the minimum off time, and must leave at 6 A. The rest is for the line: frames
/// that wait for an answer, or are sent again.
const RESTART_MS: u64 = 40_000;
const _: () = assert!(RESTART_MS >= DEFAULT_RESUME_DWELL_MS as u64 + 10_000);
const _: () = assert!(RESTART_MS >= MIN_OFF_MS + 10_000);

/// The signal, while it is on.
#[derive(Clone, Copy, Debug)]
struct Signal {
    /// Receipt of the message that came on.
    on_ms: u64,
    /// The delay before step 1 counts from here.
    start_ms: u64,
    /// The one reading that may start the delay again came.
    delay_restarted: bool,
    /// Step 1 passed.
    lowered: bool,
}

/// What step 2 does, and what it leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pause {
    None,
    /// The signal pauses the charge until it goes off.
    Held,
    /// It went off then: the pause lasts for the rise filter time, and while a new signal is on.
    Waiting {
        since_ms: u64,
    },
    /// It went off then after step 1, without a pause: for the rise filter time a reading may
    /// still show the current from before, so no restart goes above step 1.
    Eased {
        since_ms: u64,
    },
}

/// What the signal has to do with a stop: the higher one of all its turns counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum StopPart {
    None,
    /// It began while an earlier restart was held at step 1: it restarts there too, but the hold
    /// ends when it would have. Else stops that follow each other would hold it for ever.
    Hold,
    /// The signal, its wait or [`Pause::Eased`]: its restart is held at step 1.
    Signal,
}

/// What one evaluation needs from the shedder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Facts {
    pub now_ms: u64,
    /// Load shedding is enabled since this turn: the delay counts from it at the earliest.
    pub enabled_now: bool,
    /// Every needed input is live.
    pub live: bool,
    /// The rise filter time in force.
    pub filter_ms: u64,
}

/// See the module documentation. Owner: the shedder.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Overrun {
    /// The meter settings revision of `heard_ms`.
    rev: u32,
    delay_s: u8,
    /// Receipt of the latest live message, if it says on.
    heard_ms: Option<u64>,
    /// The settings changed since the last evaluation: the signal has ended, even if a new one came.
    stored: bool,
    /// `None`: off, as of the last evaluation.
    signal: Option<Signal>,
    pause: Pause,
    /// When a pause that the signal had a part in ended, while nothing may rise after it.
    restarted_ms: Option<u64>,
}

impl Overrun {
    pub(crate) const fn new() -> Overrun {
        Overrun {
            rev: 0,
            delay_s: 0,
            heard_ms: None,
            stored: false,
            signal: None,
            pause: Pause::None,
            restarted_ms: None,
        }
    }

    /// Takes the latest message of the signal under the settings `rev`, and the overrun delay of
    /// these settings. Followed while load shedding is disabled too.
    pub(crate) fn observe(&mut self, rev: u32, delay_s: u8, latest: Option<RawReading>) {
        if rev != self.rev {
            self.rev = rev;
            self.heard_ms = None;
            self.stored = true;
        }
        self.delay_s = delay_s;
        let Some(reading) = latest else { return };
        // A replay has no age: it says neither on nor off.
        if let Received::Live { at_ms } = reading.received() {
            let on = reading.value_milli() == Ok(on_off_milli(true));
            self.heard_ms = on.then_some(at_ms);
        }
    }

    /// Load shedding is disabled: the signal is ignored.
    pub(crate) fn reset(&mut self) {
        self.signal = None;
        self.pause = Pause::None;
        self.restarted_ms = None;
    }

    /// Moves to `f.now_ms`. `first_over`: the receipt of the first live reading over a set limit
    /// received at the given time or later, among those the shedder holds.
    pub(crate) fn evaluate(&mut self, f: Facts, first_over: impl FnOnce(u64) -> Option<u64>) {
        let passed = |since_ms: u64, ms: u64| f.now_ms.saturating_sub(since_ms) >= ms;
        let delay_ms = u64::from(self.delay_s) * 1000;
        let heard_ms = self
            .heard_ms
            .filter(|at_ms| f.now_ms.saturating_sub(*at_ms) <= REPEAT_MS);
        // Before a new signal: a store of the settings ends the old one even if both come at once.
        if mem::take(&mut self.stored) || heard_ms.is_none() {
            self.end_signal(f.now_ms);
        }

        if let Some(at_ms) = heard_ms {
            let enabled_ms = if f.enabled_now { f.now_ms } else { 0 };
            let signal = self.signal.get_or_insert(Signal {
                on_ms: at_ms,
                start_ms: at_ms.max(enabled_ms),
                delay_restarted: false,
                lowered: false,
            });
            if !signal.delay_restarted && !signal.lowered {
                let end_ms = signal.start_ms.saturating_add(delay_ms);
                if let Some(over_ms) = first_over(signal.on_ms).filter(|at| *at < end_ms) {
                    signal.delay_restarted = true;
                    signal.start_ms = signal.start_ms.max(over_ms);
                }
            }
            signal.lowered |= passed(signal.start_ms, delay_ms);
            // During the wait, a signal that comes back starts it again after one delay only.
            let pauses = match self.pause {
                Pause::Waiting { .. } => passed(signal.on_ms, delay_ms),
                _ => signal.lowered && passed(signal.start_ms, delay_ms.saturating_mul(2)),
            };
            if pauses && !f.live {
                self.pause = Pause::Held;
            }
        }

        match self.pause {
            Pause::Waiting { .. } if self.signal.is_some() => {}
            Pause::Waiting { since_ms } | Pause::Eased { since_ms }
                if passed(since_ms, f.filter_ms) =>
            {
                self.pause = Pause::None;
            }
            _ => {}
        }
        let restart_ms = f.filter_ms.max(RESTART_MS);
        self.restarted_ms = self
            .restarted_ms
            .filter(|at_ms| !passed(*at_ms, restart_ms));
    }

    fn end_signal(&mut self, now_ms: u64) {
        let Some(signal) = self.signal.take() else {
            return;
        };
        match self.pause {
            Pause::Held => self.pause = Pause::Waiting { since_ms: now_ms },
            Pause::None | Pause::Eased { .. } if signal.lowered => {
                self.pause = Pause::Eased { since_ms: now_ms };
            }
            _ => {}
        }
    }

    /// The charge may run again after a stop with [`StopPart::Signal`].
    pub(crate) fn restarts(&mut self, now_ms: u64) {
        self.restarted_ms = Some(now_ms);
    }

    /// The signal is on, or its pause lasts: nothing rises, not even a restart.
    pub(crate) fn holds(&self) -> bool {
        self.signal.is_some() || self.pauses()
    }

    /// A cap that lets the charge run may rise.
    pub(crate) fn may_rise(&self) -> bool {
        !self.holds() && self.restarted_ms.is_none()
    }

    /// Step 1 passed, and the signal is still on.
    pub(crate) fn lowers(&self) -> bool {
        self.signal.is_some_and(|signal| signal.lowered)
    }

    /// Step 2, or the wait after it.
    pub(crate) fn pauses(&self) -> bool {
        matches!(self.pause, Pause::Held | Pause::Waiting { .. })
    }

    /// Its part, now, in a stop in progress.
    pub(crate) fn stop_part(&self) -> StopPart {
        if self.holds() || matches!(self.pause, Pause::Eased { .. }) {
            StopPart::Signal
        } else if self.restarted_ms.is_some() {
            StopPart::Hold
        } else {
            StopPart::None
        }
    }
}
