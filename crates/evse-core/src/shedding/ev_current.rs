//! The vehicle's current around a grid reading (design D4.1).
//!
//! A grid reading includes the vehicle's current of when the meter measured it, and `$GG` may
//! lead or lag that. So each control turn records a range, and a reading takes the lowest and
//! the highest recorded value of the seconds before its receipt.

use super::window::{skipped, slot};
use rapi::link::Observed;

/// How far before a receipt the lowest current goes back (rises).
pub const LOW_WINDOW_MS: u64 = 10_000;
/// How far before a receipt the highest current goes back (falls).
pub const HIGH_WINDOW_MS: u64 = 7_000;
/// `$GG` is silent when its last valid value is older than this.
pub const METER_SILENT_MS: u64 = 2_500;

const BUCKET_MS: u64 = 1_000;
/// The seconds that `LOW_WINDOW_MS` touches, plus one: a reading is read up to a turn after
/// its receipt.
const BUCKETS: usize = 12;

/// The lowest and the highest current the vehicle may have drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvRange {
    pub low_ma: u32,
    pub high_ma: u32,
}

impl EvRange {
    /// The range that covers both.
    #[must_use]
    pub fn cover(self, other: EvRange) -> EvRange {
        EvRange {
            low_ma: self.low_ma.min(other.low_ma),
            high_ma: self.high_ma.max(other.high_ma),
        }
    }
}

/// The recorded range of each of the last seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EvCurrent {
    /// Second `n` is at `n % BUCKETS`. A second without a record, before the boot included,
    /// is 0 to 0: it allows no rise and hides no load.
    seconds: [EvRange; BUCKETS],
    /// The newest second recorded.
    newest: u64,
    /// Last valid `$GG`, 0 before the first.
    meter_ma: u32,
    meter_at_ms: Option<u64>,
}

impl EvCurrent {
    /// Records the present turn and returns its range.
    ///
    /// `meter` is the latest `$GG` current of the link snapshot, however old; a negative one is
    /// no value. `commanded_ma` is the target in force, 0 during a pause. The vehicle draws at
    /// most what it is told, so a `$GG` that reads higher is cut there (safety review H2).
    pub fn record(
        &mut self,
        now_ms: u64,
        meter: Option<Observed<i32>>,
        commanded_ma: u32,
    ) -> EvRange {
        let second = now_ms / BUCKET_MS;
        // Seconds without a turn, or a silence that ended between two turns: a reading already
        // taken for this turn must know it too.
        let mut was_silent = second > self.newest + 1;
        if let Some(meter) = meter {
            if let Ok(ma) = u32::try_from(meter.value) {
                was_silent |= self.is_silent(meter.observed_at_ms);
                self.meter_ma = ma;
                self.meter_at_ms = Some(meter.observed_at_ms);
            }
        }
        let high_ma = self.meter_ma.min(commanded_ma);
        let low_ma = if was_silent || self.is_silent(now_ms) {
            0
        } else {
            high_ma
        };
        let range = EvRange { low_ma, high_ma };

        if second > self.newest {
            for empty in skipped(self.newest, second, BUCKETS) {
                self.seconds[slot(empty, BUCKETS)] = EvRange::default();
            }
            self.seconds[slot(second, BUCKETS)] = range;
            self.newest = second;
        } else {
            let last = &mut self.seconds[slot(self.newest, BUCKETS)];
            *last = last.cover(range);
        }
        range
    }

    /// No valid `$GG` in the last [`METER_SILENT_MS`] before `now_ms`.
    pub fn is_silent(&self, now_ms: u64) -> bool {
        self.is_older(now_ms, METER_SILENT_MS)
    }

    /// No valid `$GG` in the last `ms` before `now_ms`.
    pub(crate) fn is_older(&self, now_ms: u64, ms: u64) -> bool {
        self.meter_at_ms
            .is_none_or(|at| now_ms.saturating_sub(at) > ms)
    }

    /// The latest `$GG` current as it was read, above what the vehicle is told too; `None` while
    /// silent.
    pub(crate) fn latest_ma(&self, now_ms: u64) -> Option<u32> {
        (!self.is_silent(now_ms)).then_some(self.meter_ma)
    }

    /// The range recorded from the two windows before `received_at_ms` until now. Each window
    /// starts with the whole second it falls in, so it covers up to 1 s more, never less.
    pub fn since(&self, received_at_ms: u64) -> EvRange {
        let oldest = self.newest.saturating_sub(BUCKETS as u64 - 1);
        let low_from = received_at_ms.saturating_sub(LOW_WINDOW_MS) / BUCKET_MS;
        let high_from = received_at_ms.saturating_sub(HIGH_WINDOW_MS) / BUCKET_MS;
        let low_ma = self.recorded(low_from.max(oldest)).map(|r| r.low_ma).min();
        let high_ma = self
            .recorded(high_from.max(oldest))
            .map(|r| r.high_ma)
            .max();
        EvRange {
            // Older than what is kept: the lowest current is not known.
            low_ma: low_ma.filter(|_| low_from >= oldest).unwrap_or(0),
            high_ma: high_ma.unwrap_or(0),
        }
    }

    fn recorded(&self, from: u64) -> impl Iterator<Item = &EvRange> {
        (from..=self.newest).map(|second| &self.seconds[slot(second, BUCKETS)])
    }
}
