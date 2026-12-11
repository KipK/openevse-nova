//! The hardware watchdog's feed rule (change `m1-firmware-integration`, design D9, task 6.1): the
//! firmware's supervisor feeds the watchdog about once a second, and only while the control turn
//! made progress within the last [`CONTROL_STALL_LIMIT_MS`]. Pure, so it is tested on the host; the
//! firmware (`watchdog.rs`) owns the clock and the counter.
//!
//! The counter is sampled once per tick, so an advance is only known to have happened after the
//! tick before the one that saw it. The rule dates the advance at that earlier tick, never later
//! than the real one: the stall it measures is never shorter than the real stall, so a control turn
//! stopped for [`CONTROL_STALL_LIMIT_MS`] is never fed past that, and the reset comes at most one
//! watchdog timeout later. It is longer than the real stall by at most one tick period, which is
//! why a test stall of 8 s with 1 s ticks is fed throughout.

/// A control turn that made no progress for this long is no longer fed (spec `firmware-runtime`
/// "Control core hangs": a restart within 15 s, with the 5 s watchdog timeout).
pub const CONTROL_STALL_LIMIT_MS: u64 = 10_000;

/// The last progress of the control turn as the supervisor saw it.
#[derive(Clone, Copy, Debug)]
pub struct ControlProgress {
    count: u32,
    last_tick_ms: u64,
    since_ms: u64,
}

impl ControlProgress {
    /// Starts counting from `now_ms`, as if the control turn had just made progress.
    pub const fn new(now_ms: u64, count: u32) -> Self {
        ControlProgress {
            count,
            last_tick_ms: now_ms,
            since_ms: now_ms,
        }
    }

    /// One supervisor tick with the counter's value now (it wraps): whether to feed.
    pub fn tick(&mut self, now_ms: u64, count: u32) -> bool {
        if count != self.count {
            self.count = count;
            self.since_ms = self.last_tick_ms;
        }
        self.last_tick_ms = now_ms;
        self.stalled_ms(now_ms) < CONTROL_STALL_LIMIT_MS
    }

    /// How long the control turn has made no progress, as measured (never shorter than the real
    /// stall).
    pub fn stalled_ms(&self, now_ms: u64) -> u64 {
        now_ms.saturating_sub(self.since_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_running_control_turn_is_fed_on_every_tick() {
        let mut p = ControlProgress::new(0, 0);
        for i in 1..100u32 {
            assert!(p.tick(u64::from(i) * 1000, i));
        }
    }

    #[test]
    fn scenario_control_core_hangs_feeding_stops_within_10_s() {
        // Progress every tick until 5000 ms, then none: the advance seen at 5000 ms is dated 4000 ms.
        let mut p = ControlProgress::new(0, 0);
        for i in 1..=5u32 {
            assert!(p.tick(u64::from(i) * 1000, i));
        }
        for t in (6000..=30_000).step_by(1000) {
            assert_eq!(p.tick(t, 5), t <= 13_000, "at {t} ms");
        }
        assert_eq!(p.stalled_ms(14_000), 10_000);
    }

    #[test]
    fn an_8_s_stall_is_fed_throughout() {
        let mut p = ControlProgress::new(0, 0);
        let mut count = 0;
        for t in (1000..=5000).step_by(1000) {
            count += 1;
            assert!(p.tick(t, count));
        }
        // The last turn before the stall at 5001 ms, the next at 13_002 ms.
        count += 1;
        for t in (6000..=13_000).step_by(1000) {
            assert!(p.tick(t, count), "unfed at {t} ms");
        }
        count += 1;
        assert!(p.tick(14_000, count));
    }

    #[test]
    fn a_wrapping_counter_is_progress() {
        let mut p = ControlProgress::new(0, u32::MAX);
        assert!(p.tick(9000, u32::MAX));
        assert!(p.tick(9500, 0));
        assert!(p.tick(18_999, 0)); // dated at the tick before, 9000 ms
        assert!(!p.tick(19_000, 0));
    }

    #[test]
    fn a_clock_that_goes_back_never_starves_the_feed() {
        let mut p = ControlProgress::new(5000, 0);
        assert!(p.tick(4000, 0));
    }

    proptest! {
        /// Spec "Control core hangs" and "test stalls of at most 8 s SHALL NOT trigger it": with ticks
        /// 900 to 1100 ms apart and the control turn advancing at arbitrary times, a tick never feeds
        /// once the real stall reached the limit, and always feeds while the real stall plus one
        /// tick period stays under it.
        #[test]
        fn feeds_only_while_the_real_stall_is_under_the_limit(
            periods in proptest::collection::vec(900u64..=1100, 1..80),
            advances in proptest::collection::vec(0u64..80_000, 0..40),
        ) {
            let mut advances = advances;
            advances.sort_unstable();
            let mut p = ControlProgress::new(0, 0);
            let (mut now, mut seen) = (0u64, 0usize);
            let mut last_advance = 0u64;
            for period in periods {
                now += period;
                while seen < advances.len() && advances[seen] <= now {
                    last_advance = advances[seen];
                    seen += 1;
                }
                let fed = p.tick(now, seen as u32);
                let real = now - last_advance;
                if real >= CONTROL_STALL_LIMIT_MS {
                    prop_assert!(!fed, "fed at {} ms after a real stall of {} ms", now, real);
                }
                if real + 1100 < CONTROL_STALL_LIMIT_MS {
                    prop_assert!(fed, "unfed at {} ms after a real stall of {} ms", now, real);
                }
            }
        }
    }
}
