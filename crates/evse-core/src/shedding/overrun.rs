//! The overrun signal (change `m5-overrun-signal`, design D2 to D4): when it is on, its two steps,
//! and the wait after a pause by it.
//!
//! It can only lower. [`Overrun`] says what the signal asks for; the [`super::shedder::Shedder`],
//! its owner, applies that to the cap in force. All in RAM: a restart ends it.

use crate::measurement::{on_off_milli, RawReading, Received};

/// An "on" counts for this long after its receipt.
const REPEAT_MS: u64 = 900_000;

/// The signal, while it is on.
#[derive(Clone, Copy, Debug)]
struct Signal {
    /// Receipt of the message that came on.
    on_ms: u64,
    /// The delay before step 1 counts from here.
    start_ms: u64,
    /// The one reading that may start the delay again came.
    restarted: bool,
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
    /// That wait ended then: for one more rise filter time no restart goes above step 1 (S9).
    Eased {
        since_ms: u64,
    },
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
    /// `None`: off, as of the last evaluation.
    signal: Option<Signal>,
    pause: Pause,
}

impl Overrun {
    pub(crate) const fn new() -> Overrun {
        Overrun {
            rev: 0,
            delay_s: 0,
            heard_ms: None,
            signal: None,
            pause: Pause::None,
        }
    }

    /// Takes the latest message of the signal under the settings `rev`, and the overrun delay of
    /// these settings. Followed while load shedding is disabled too.
    pub(crate) fn observe(&mut self, rev: u32, delay_s: u8, latest: Option<RawReading>) {
        if rev != self.rev {
            self.rev = rev;
            self.heard_ms = None;
            self.signal = None;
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
    }

    /// Moves to `f.now_ms`. `first_over`: the receipt of the first live reading over a set limit
    /// received at the given time or later, among those the shedder holds.
    pub(crate) fn evaluate(&mut self, f: Facts, first_over: impl FnOnce(u64) -> Option<u64>) {
        let passed = |since_ms: u64, ms: u64| f.now_ms.saturating_sub(since_ms) >= ms;
        let delay_ms = u64::from(self.delay_s) * 1000;
        let heard_ms = self
            .heard_ms
            .filter(|at_ms| f.now_ms.saturating_sub(*at_ms) <= REPEAT_MS);
        if heard_ms.is_none() {
            self.signal = None;
        }
        // Before a new signal: a store of the settings ends the old one even if both come at once.
        if self.signal.is_none() && self.pause == Pause::Held {
            self.pause = Pause::Waiting { since_ms: f.now_ms };
        }

        if let Some(at_ms) = heard_ms {
            let enabled_ms = if f.enabled_now { f.now_ms } else { 0 };
            let signal = self.signal.get_or_insert(Signal {
                on_ms: at_ms,
                start_ms: at_ms.max(enabled_ms),
                restarted: false,
                lowered: false,
            });
            if !signal.restarted && !signal.lowered {
                let end_ms = signal.start_ms.saturating_add(delay_ms);
                if let Some(over_ms) = first_over(signal.on_ms).filter(|at| *at < end_ms) {
                    signal.restarted = true;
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
            Pause::Waiting { since_ms }
                if self.signal.is_none() && passed(since_ms, f.filter_ms) =>
            {
                self.pause = Pause::Eased { since_ms: f.now_ms };
            }
            Pause::Eased { since_ms } if passed(since_ms, f.filter_ms) => {
                self.pause = Pause::None;
            }
            _ => {}
        }
    }

    /// Nothing may rise: the signal is on, or its pause lasts.
    pub(crate) fn holds(&self) -> bool {
        self.signal.is_some() || self.pauses()
    }

    /// Step 1 passed, and the signal is still on.
    pub(crate) fn lowers(&self) -> bool {
        self.signal.is_some_and(|signal| signal.lowered)
    }

    /// Step 2, or the wait after it.
    pub(crate) fn pauses(&self) -> bool {
        matches!(self.pause, Pause::Held | Pause::Waiting { .. })
    }

    /// A stop now in progress restarts at step 1 at most.
    pub(crate) fn eases_restart(&self) -> bool {
        self.holds() || matches!(self.pause, Pause::Eased { .. })
    }
}
