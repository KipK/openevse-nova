//! The vehicle's current around a grid reading (change `m2-load-shedding`, task 3.4, INV14).

use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::ev_current::{EvCurrent, EvRange};
use evse_core::shedding::inputs::GridInputs;
use proptest::prelude::*;
use rapi::link::Observed;

const POWER_ONLY: u16 = 1;
const DELAY_S: u16 = 600;

/// Core 1's turns: the window, the power input and the last `$GG`.
#[derive(Default)]
struct Unit {
    ev: EvCurrent,
    inputs: GridInputs,
    meter: Option<Observed<i32>>,
    power: Option<RawReading>,
    commanded_ma: u32,
}

impl Unit {
    fn turn(&mut self, now: u64) -> EvRange {
        let mut readings = [None; Quantity::COUNT];
        readings[Quantity::GridPower.index()] = self.power;
        self.inputs
            .observe(0, POWER_ONLY, &readings, DELAY_S, &self.ev);
        let range = self.ev.record(now, self.meter, self.commanded_ma);
        self.inputs.evaluate(now, DELAY_S, range);
        range
    }

    fn meter(&mut self, ma: i32, at: u64) {
        self.meter = Some(Observed {
            value: ma,
            observed_at_ms: at,
        });
    }

    /// Turns every 500 ms from `from` to `to`, a `$GG` of `ma` at each second.
    fn steady(&mut self, ma: i32, from: u64, to: u64) {
        for now in (from..=to).step_by(500) {
            if now % 1_000 == 0 {
                self.meter(ma, now);
            }
            self.turn(now);
        }
    }

    /// Turns every 500 ms without any `$GG`.
    fn silent(&mut self, from: u64, to: u64) {
        for now in (from..=to).step_by(500) {
            self.turn(now);
        }
    }

    /// A live grid power reading, read by the next turn.
    fn reading(&mut self, at: u64) {
        self.power = Some(RawReading::live(Ok(9_000_000), at));
    }

    fn range(&self) -> EvRange {
        self.inputs.power().newest().unwrap().ev
    }
}

fn range(low_ma: u32, high_ma: u32) -> EvRange {
    EvRange { low_ma, high_ma }
}

#[test]
fn a_steady_vehicle_gives_one_value() {
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(15_600, 0, 20_000);
    u.reading(20_100);
    u.steady(15_600, 20_500, 30_000);
    assert_eq!(u.range(), range(15_600, 15_600));
}

#[test]
fn scenario_controller_current_reads_too_high() {
    // The first half of the scenario, the range; the cap is task 3.6.
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(17_600, 0, 20_000);
    u.reading(20_100);
    u.turn(20_500);
    assert_eq!(u.range(), range(16_000, 16_000));
}

#[test]
fn a_reading_keeps_the_two_windows_until_the_next_one() {
    let mut u = Unit {
        commanded_ma: 32_000,
        ..Unit::default()
    };
    u.steady(6_000, 0, 20_000);
    u.steady(16_000, 20_500, 25_000);
    // 6 A is 5.5 s old: in both windows. The first 16 A is of 21 s.
    u.reading(25_100);
    u.turn(25_500);
    assert_eq!(u.range(), range(6_000, 16_000));
    // What comes after the receipt counts too.
    u.steady(20_000, 26_000, 27_000);
    assert_eq!(u.range(), range(6_000, 20_000));
    u.steady(20_000, 27_500, 45_000);
    assert_eq!(u.range(), range(6_000, 20_000));
    // The next reading has its own windows.
    u.reading(45_100);
    u.turn(45_500);
    assert_eq!(u.range(), range(20_000, 20_000));
}

#[test]
fn the_highest_current_goes_back_7_s_and_the_lowest_10_s() {
    // 30 A until 20 s, then 10 A; a reading at 28.5 s is past the 7 s, not the 10 s.
    let mut u = Unit {
        commanded_ma: 32_000,
        ..Unit::default()
    };
    u.steady(30_000, 0, 20_000);
    u.steady(10_000, 20_500, 28_500);
    // The 30 A was last recorded in the turn of 20.5 s.
    u.reading(28_500);
    u.turn(28_600);
    assert_eq!(u.range(), range(10_000, 10_000));
    // And from low to high.
    let mut u = Unit {
        commanded_ma: 32_000,
        ..Unit::default()
    };
    u.steady(10_000, 0, 20_000);
    u.steady(30_000, 20_500, 28_500);
    u.reading(28_500);
    u.turn(28_600);
    assert_eq!(u.range(), range(10_000, 30_000));
}

#[test]
fn a_pause_records_zero() {
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(16_000, 0, 20_000);
    // Paused: `$GG` still tells the last amps.
    u.commanded_ma = 0;
    assert_eq!(u.turn(20_500), range(0, 0));
}

#[test]
fn before_the_boot_the_lowest_current_is_0() {
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(16_000, 3_000, 12_000);
    u.reading(12_100);
    u.turn(12_500);
    assert_eq!(u.range(), range(0, 16_000));
    u.steady(16_000, 13_000, 14_000);
    u.reading(14_100);
    u.turn(14_500);
    assert_eq!(u.range(), range(16_000, 16_000));
}

#[test]
fn scenario_controller_current_lost_for_a_few_seconds() {
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(16_000, 0, 20_000);
    // Lost from 20 s to 26 s, a grid power reading in the gap.
    u.silent(20_500, 24_000);
    u.reading(24_100);
    u.silent(24_500, 25_500);
    // The highest is the steady current, so the cap does not fall; the lowest is 0, so it does
    // not rise.
    assert_eq!(u.range(), range(0, 16_000));
    u.steady(16_000, 26_000, 40_000);
    u.reading(40_100);
    u.turn(40_500);
    assert_eq!(u.range(), range(16_000, 16_000));
}

#[test]
fn scenario_vehicle_stops_while_the_controller_current_is_lost() {
    let mut u = Unit {
        commanded_ma: 26_000,
        ..Unit::default()
    };
    u.steady(26_000, 0, 20_000);
    // The controller reboots; readings without the vehicle's current come every 2 s.
    for at in (22_600..=32_000).step_by(2_000) {
        u.reading(at);
        u.silent(at + 100, at + 1_900);
        assert_eq!(u.range().low_ma, 0, "reading at {at}");
    }
    // `$GG` is back at 0: the silence still counts for the readings of the next 10 s.
    u.steady(0, 33_000, 34_000);
    u.reading(34_100);
    u.turn(34_500);
    assert_eq!(u.range().low_ma, 0);
}

#[test]
fn scenario_vehicle_under_its_pilot_while_the_controller_current_is_lost() {
    let mut u = Unit {
        commanded_ma: 32_000,
        ..Unit::default()
    };
    u.steady(10_000, 0, 20_000);
    u.silent(20_500, 60_000);
    u.reading(60_100);
    u.turn(60_500);
    // 10 A, not the 32 A commanded: 900 W over at 230 V then gives 6086 mA (task 3.6).
    assert_eq!(u.range(), range(0, 10_000));
}

#[test]
fn a_negative_controller_current_is_no_value() {
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(12_000, 0, 20_000);
    u.steady(-1, 20_500, 22_500);
    assert_eq!(u.turn(22_500), range(12_000, 12_000));
    assert!(!u.ev.is_silent(22_500));
    assert_eq!(u.turn(22_501), range(0, 12_000));
    assert!(u.ev.is_silent(22_501));
    // Never a valid one: 0.
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(-1, 0, 20_000);
    assert_eq!(u.turn(20_500), range(0, 0));
}

#[test]
fn a_silence_that_ends_between_two_turns_counts() {
    let mut u = Unit {
        commanded_ma: 16_000,
        ..Unit::default()
    };
    u.steady(16_000, 0, 20_000);
    u.turn(22_400);
    u.meter(16_000, 22_501);
    assert_eq!(u.turn(22_600), range(0, 16_000));
    assert_eq!(u.turn(22_700), range(16_000, 16_000));
}

#[test]
fn a_retained_reading_has_the_highest_current_before_its_receipt() {
    let mut u = Unit {
        commanded_ma: 32_000,
        ..Unit::default()
    };
    u.steady(32_000, 0, 20_000);
    u.power = Some(RawReading::retained(Ok(9_000_000), 20_100));
    u.turn(20_500);
    u.steady(5_000, 21_000, 40_000);
    let kept = u.inputs.power().retained().unwrap();
    assert_eq!((kept.ev_high_ma, kept.received_at_ms), (32_000, 20_100));
    // The same value replayed later has its own.
    u.power = Some(RawReading::retained(Ok(9_000_000), 40_100));
    u.turn(40_500);
    assert_eq!(u.inputs.power().retained().unwrap().ev_high_ma, 5_000);
}

#[test]
fn seconds_without_a_turn_allow_no_rise() {
    let mut u = Unit {
        commanded_ma: 32_000,
        ..Unit::default()
    };
    u.steady(20_000, 0, 30_000);
    // Core 1 stalls for 3 s, `$GG` comes back at once.
    u.steady(8_000, 33_000, 38_000);
    u.reading(38_100);
    u.turn(38_500);
    assert_eq!(u.range(), range(0, 8_000));
    // A stall longer than the memory leaves nothing of before.
    u.steady(8_000, 90_000, 90_500);
    u.reading(90_600);
    u.turn(90_700);
    assert_eq!(u.range(), range(0, 8_000));
}

#[test]
fn a_reading_read_right_after_a_stall_has_a_lowest_current_of_0() {
    // The last turn at 30.5 s, then none until the one that reads the reading.
    for (received_at, read_at) in [(32_500, 32_600), (31_900, 33_200), (31_900, 32_000)] {
        let mut u = Unit {
            commanded_ma: 32_000,
            ..Unit::default()
        };
        u.steady(20_000, 0, 30_500);
        u.meter(20_000, read_at);
        u.reading(received_at);
        u.turn(read_at);
        assert_eq!(u.range(), range(0, 20_000), "read at {read_at}");
    }
}

/// One record per second at `amps(second)`, up to `last_ms`, without the range of a reading.
fn recorded(last_ms: u64, offset_ms: u64, ma: impl Fn(u64) -> i32) -> EvCurrent {
    let mut ev = EvCurrent::default();
    for now in (offset_ms..=last_ms).step_by(1_000) {
        let meter = Observed {
            value: ma(now),
            observed_at_ms: now,
        };
        ev.record(now, Some(meter), 32_000);
    }
    ev
}

#[test]
fn the_bounds_of_the_windows_and_of_the_memory() {
    // Read one second after its receipt, the reading still has its whole 10 s.
    let ev = recorded(21_000, 0, |_| 20_000);
    assert_eq!(ev.since(20_999), range(20_000, 20_000));
    // Received before what is kept: not known.
    let ev = recorded(40_000, 0, |_| 20_000);
    assert_eq!(ev.since(15_000), range(0, 20_000));
    // 10,000 ms before 20,999 is 10,999.
    let ev = recorded(
        20_999,
        999,
        |now| if now == 10_999 { 1_000 } else { 20_000 },
    );
    assert_eq!(ev.since(20_999), range(1_000, 20_000));
    assert_eq!(ev.since(21_000).low_ma, 20_000);
    // 7,000 ms before 20,999 is 13,999.
    let ev = recorded(
        20_999,
        999,
        |now| if now == 13_999 { 20_000 } else { 1_000 },
    );
    assert_eq!(ev.since(20_999), range(1_000, 20_000));
    assert_eq!(ev.since(21_000).high_ma, 1_000);
}

/// One control turn of the property.
#[derive(Clone, Debug)]
struct Turn {
    after_ms: u64,
    /// A new `$GG`, received `.1` thousandths of the way to this turn.
    meter: Option<(i32, u64)>,
    commanded_ma: Option<u32>,
    /// A new grid reading, received that way too.
    reading: Option<u64>,
}

fn turn() -> impl Strategy<Value = Turn> {
    let ma = prop_oneof![1 => Just(-1i32), 8 => 0i32..40_000];
    // Turns run at least every 500 ms.
    (
        prop_oneof![4 => 300u64..=500, 1 => 0u64..300],
        // Runs of turns without a value come from the segments below.
        proptest::option::weighted(0.5, (ma, 0u64..=1_000)),
        proptest::option::weighted(
            0.1,
            prop_oneof![Just(0u32), (6u32..=32).prop_map(|a| a * 1000)],
        ),
        proptest::option::weighted(0.1, 0u64..=1_000),
    )
        .prop_map(|(after_ms, meter, commanded_ma, reading)| Turn {
            after_ms,
            meter,
            commanded_ma,
            reading,
        })
}

/// Stretches of turns, some of them without any `$GG`.
fn history() -> impl Strategy<Value = Vec<Turn>> {
    let stretch = (any::<bool>(), proptest::collection::vec(turn(), 1..30)).prop_map(
        |(silent, mut turns)| {
            if silent {
                for t in &mut turns {
                    t.meter = None;
                }
            }
            turns
        },
    );
    proptest::collection::vec(stretch, 1..6).prop_map(|s| s.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// INV14 on the range of each reading, against the whole history.
    ///
    /// Upper bound of the highest current: the memory has one range per second (D4.1), so it
    /// covers the 7 s and up to 1 s before them. INV14 names 7 s only; see `WINDOW_SLACK_MS`.
    #[test]
    fn property_ev_range_covers_the_seconds_before_the_reading(
        turns in history(),
        start in 0u64..15_000,
    ) {
        /// What one range per second adds before a window.
        const WINDOW_SLACK_MS: u64 = 1_000;

        let mut u = Unit { commanded_ma: 16_000, ..Unit::default() };
        // The history: turns (time, last valid `$GG`, commanded) and receipts of valid `$GG`.
        let mut log: Vec<(u64, u32, u32)> = Vec::new();
        let mut received: Vec<u64> = Vec::new();
        let mut last_valid = 0;
        let mut read_at = None;
        let mut now = start;
        for t in turns {
            let within = |thousandth: u64| now + t.after_ms * thousandth / 1_000;
            if let Some((ma, thousandth)) = t.meter {
                let at = within(thousandth);
                u.meter(ma, at);
                if let Ok(ma) = u32::try_from(ma) {
                    last_valid = ma;
                    received.push(at);
                }
            }
            if let Some(ma) = t.commanded_ma {
                u.commanded_ma = ma;
            }
            if let Some(thousandth) = t.reading {
                let at = within(thousandth);
                u.reading(at);
                read_at = Some(at);
            }
            now += t.after_ms;
            u.turn(now);
            log.push((now, last_valid, u.commanded_ma));

            let Some(at) = read_at else { continue };
            let EvRange { low_ma, high_ma } = u.range();
            let since = |ms: u64| {
                let from = at.saturating_sub(ms);
                log.iter().filter(move |&&(t, _, _)| t >= from)
            };
            let drawn = |&(_, meter, commanded): &(u64, u32, u32)| meter.min(commanded);

            // Rises: no higher than any `$GG` or commanded current of the 10 s.
            for &(t, meter, commanded) in since(10_000) {
                prop_assert!(low_ma <= meter && low_ma <= commanded, "{low_ma} at {t}");
            }
            // And 0 when 2500 ms passed there without a `$GG`.
            let silent = received
                .iter()
                .enumerate()
                .any(|(i, &from)| {
                    let until = received.get(i + 1).copied().unwrap_or(now);
                    until - from > 2_500 && until >= at.saturating_sub(10_000)
                });
            if silent {
                prop_assert_eq!(low_ma, 0);
            } else if received
                .first()
                .is_some_and(|&first| at >= first + 10_000 + WINDOW_SLACK_MS + 500)
                && !received.windows(2).any(|w| w[1] - w[0] > 2_500)
            {
                // Not lower than needed either.
                let least = since(10_000 + WINDOW_SLACK_MS).map(drawn).min().unwrap();
                prop_assert!(low_ma >= least, "{low_ma} under {least}");
            }

            // Falls: no lower than any drawn current of the 7 s, no higher than commanded.
            let most = since(7_000).map(drawn).max().unwrap();
            prop_assert!(high_ma >= most, "{high_ma} under {most}");
            let drawn_most = since(7_000 + WINDOW_SLACK_MS).map(drawn).max().unwrap();
            let commanded_most = since(7_000 + WINDOW_SLACK_MS).map(|&(_, _, c)| c).max().unwrap();
            prop_assert!(high_ma <= drawn_most && high_ma <= commanded_most);
        }
    }
}
