//! What core 0 keeps of the session and of its limit across a restart (change
//! `m2-session-limits`, design D5): its real meter, and every copy of both that it could have
//! written within the delays of the design.
use evse_core::charger::{Charger, SessionLimit};
use evse_core::energy::{Meter, Saved};
use std::collections::VecDeque;

/// The meter is saved once per this time while it changes (`config`, `ENERGY_SAVE_PERIOD_MS`).
pub const METER_AGE_MS: u64 = 300_000;
/// A change of the limit is stored within this time (`config`, `LIMIT_WRITE_DELAY_MS`).
pub const LIMIT_AGE_MS: u64 = 30_000;

/// What a run of Nova starts from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    pub meter: Saved,
    pub limit: Option<SessionLimit>,
}

/// The values of the last `max_age_ms`, with the time each came.
struct Copies<T> {
    max_age_ms: u64,
    values: VecDeque<(u64, T)>,
}

impl<T: Copy + PartialEq> Copies<T> {
    fn new(max_age_ms: u64, first: T) -> Copies<T> {
        Copies {
            max_age_ms,
            values: VecDeque::from([(0, first)]),
        }
    }

    fn note(&mut self, now: u64, value: T) {
        if self.values.back().is_some_and(|(_, last)| *last == value) {
            return;
        }
        self.values.push_back((now, value));
        while self.values[1].0 < now.saturating_sub(self.max_age_ms) {
            self.values.pop_front();
        }
    }

    /// The value `age_ms` ago.
    fn at(&self, now: u64, age_ms: u64) -> T {
        assert!(age_ms <= self.max_age_ms);
        let mut old = self.values.iter().rev();
        let copy = old.find(|(at, _)| *at <= now.saturating_sub(age_ms));
        copy.unwrap_or(&self.values[0]).1
    }
}

pub struct Flash {
    meter: Meter,
    meters: Copies<Saved>,
    limits: Copies<Option<SessionLimit>>,
}

impl Flash {
    /// Nova starts from `stored`, which stays the oldest copy.
    pub fn new(stored: Stored) -> Flash {
        Flash {
            meter: Meter::restore(stored.meter),
            meters: Copies::new(METER_AGE_MS, stored.meter),
            limits: Copies::new(LIMIT_AGE_MS, stored.limit),
        }
    }

    /// After every call into the charger.
    pub fn follow(&mut self, ch: &Charger, now: u64) {
        let _ = self.meter.observe(now, &ch.state(now).energy, None);
        let saved = self.meter.save_record().expect("nothing staged");
        self.meters.note(now, saved);
        self.limits.note(now, ch.session_limit().map(|v| v.limit));
    }

    /// The copies as they were so long ago, each within its delay.
    pub fn stored(&self, now: u64, meter_age_ms: u64, limit_age_ms: u64) -> Stored {
        Stored {
            meter: self.meters.at(now, meter_age_ms),
            limit: self.limits.at(now, limit_age_ms),
        }
    }
}
