//! How often the relay may cycle in mode Solar, on the whole charger for 4 virtual hours (change
//! `m2-solar-divert`, task 3.6).
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::cell::Cell;

use charger_support::house::{option_on, House, Sun};
use evse_core::charger::Mode;
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings;
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};

const HOUR_MS: u64 = 3_600_000;
const RUN_MS: u64 = 4 * HOUR_MS;
const NIGHT: Sun = Sun::Spare(-300);

fn hold(hold_s: u16) -> Settings {
    Settings {
        hold_s,
        ..option_on()
    }
}

fn house(hold_s: u16, period_ms: u64) -> House {
    let mut house = House::new(hold(hold_s), Mode::Solar, NIGHT);
    house.period_ms = period_ms;
    house.start();
    house.run(120_000);
    assert_eq!(house.h.ctl.state, 0xFE);
    house
}

fn starts(house: &House, from: usize) -> Vec<u64> {
    let sent = house.h.sent[from..].iter();
    sent.filter(|f| f.body == "FE").map(|f| f.at_ms).collect()
}

/// The most starts in any hour.
fn most_in_an_hour(starts: &[u64]) -> usize {
    let within = |from: u64| move |at: &&u64| **at >= from && **at < from + HOUR_MS;
    let counts = starts
        .iter()
        .map(|&at| starts.iter().filter(within(at)).count());
    counts.max().unwrap_or(0)
}

fn check_bounds(hold_s: u16, starts: &[u64]) -> Result<(), TestCaseError> {
    let hour = most_in_an_hour(starts);
    let bound = if hold_s == 0 { 40 } else { 10 };
    prop_assert!(hour <= bound, "{hour} starts in an hour, hold {hold_s} s");
    prop_assert!(hold_s == 0 || starts.len() <= 40, "{} starts", starts.len());
    Ok(())
}

fn sun() -> impl Strategy<Value = Sun> {
    prop_oneof![
        4 => (1_400i32..6_000).prop_map(Sun::Spare),
        3 => (-3_000i32..1_379).prop_map(Sun::Spare),
        1 => Just(Sun::Bad),
        1 => Just(Sun::Silent),
    ]
}

/// Longer by hand: `PROPTEST_CASES=1000`.
#[test]
fn scenario_worst_case() {
    let asked = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|n| n.parse().ok());
    let cases: u32 = asked.unwrap_or(48);
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    let sum = Cell::new(0);
    let strategy = (
        prop_oneof![Just(0u16), Just(300u16)],
        prop_oneof![Just(1_000u64), Just(10_000), 1_000u64..80_000],
        // The car: any current, full, or slow at its end.
        prop_oneof![3 => Just(32_000u32), 1 => Just(0), 1 => Just(3_000)],
        // Two states of the sun that take turns, and how long each lasts.
        prop::collection::vec(
            (sun(), 1_000u64..200_000, sun(), 1_000u64..400_000, 1u8..12),
            40,
        ),
        // `$GG` is lost at the start of this wave, if there are so many.
        0usize..80,
    );
    let result = runner.run(&strategy, |(hold_s, period_ms, car_max_ma, waves, lost)| {
        let mut house = house(hold_s, period_ms);
        house.car_max_ma = car_max_ma;
        let (from, end) = (house.h.sent.len(), house.h.now + RUN_MS);
        'run: for (n, &(a, a_ms, b, b_ms, times)) in waves.iter().cycle().enumerate() {
            house.gg_lost |= n == lost;
            for _ in 0..times {
                for (sun, ms) in [(a, a_ms), (b, b_ms)] {
                    house.sun = sun;
                    house.run(ms);
                    if house.h.now >= end {
                        break 'run;
                    }
                }
            }
        }
        let starts = starts(&house, from);
        sum.set(sum.get() + starts.len());
        check_bounds(hold_s, &starts)
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    eprintln!("{cases} cases, {} starts", sum.get());
    assert!(sum.get() > 5 * cases as usize, "{}", sum.get());
}

/// The sun goes as soon as the charge starts, and is back as soon as it pauses: no pattern of the
/// readings cycles the relay more often.
#[test]
fn the_worst_sun_stays_under_the_bound_too() {
    for (hold_s, lost, least) in [
        (0, NIGHT, 120),
        (0, Sun::Bad, 100),
        (300, NIGHT, 30),
        (300, Sun::Bad, 30),
    ] {
        let mut house = house(hold_s, 1_000);
        let (from, end) = (house.h.sent.len(), house.h.now + RUN_MS);
        while house.h.now < end {
            let charging = house.h.ctl.state == 0x03;
            house.sun = if charging { lost } else { Sun::Spare(3_000) };
            house.run(500);
        }
        let starts = starts(&house, from);
        eprintln!(
            "hold {hold_s} s, {lost:?}: {} starts, {} in the worst hour",
            starts.len(),
            most_in_an_hour(&starts)
        );
        check_bounds(hold_s, &starts).unwrap();
        assert!(starts.len() >= least, "{}", starts.len());
    }
}

/// Without `$GG`, a car that takes most of a steady sun looks like a full one: it pauses after each
/// hold and starts again. That stays under the bound, and a sun of 12 A or more never pauses.
#[test]
fn a_lost_vehicle_current_stays_under_the_bound() {
    for (hold_s, spare_w, starts_at_least) in [(0, 2_000, 100), (300, 2_000, 30), (300, 2_800, 0)] {
        let mut house = house(hold_s, 10_000);
        house.sun = Sun::Spare(spare_w);
        house.until_charging();
        house.run(60_000);
        house.gg_lost = true;
        let from = house.h.sent.len();
        house.run(RUN_MS);
        let starts = starts(&house, from);
        eprintln!(
            "hold {hold_s} s, {spare_w} W, no `$GG`: {} starts, {} in the worst hour",
            starts.len(),
            most_in_an_hour(&starts)
        );
        check_bounds(hold_s, &starts).unwrap();
        assert!(starts.len() >= starts_at_least, "{}", starts.len());
        assert!(starts_at_least > 0 || starts.is_empty());
    }
}

#[test]
fn scenario_relay_bound_is_not_met_by_doing_nothing() {
    let mut house = house(300, 1_000);
    let (from, end) = (house.h.sent.len(), house.h.now + RUN_MS);
    while house.h.now < end {
        house.sun(Sun::Spare(3_000));
        house.run(140_000);
        house.sun(NIGHT);
        house.run(320_000);
    }
    let starts = starts(&house, from);
    assert!((25..=40).contains(&starts.len()), "{}", starts.len());
    check_bounds(300, &starts).unwrap();
}

#[test]
fn scenario_bad_value_every_two_minutes() {
    for hold_s in [0, 300] {
        let mut house = house(hold_s, 10_000);
        house.sun = Sun::Spare(3_500);
        house.until_charging();
        house.run(60_000);
        let from = house.h.sent.len();
        for _ in 0..120 {
            house.sun(Sun::Bad);
            house.sun = Sun::Spare(3_500);
            let mut highest_a = 0;
            house.run_with(119_999, |house| {
                if house.h.ctl.state == 0x03 {
                    highest_a = highest_a.max(house.h.ctl.capacity_a);
                }
            });
            assert!(hold_s == 0 || highest_a > 6, "{highest_a} A");
        }
        // Without a hold, two readings, 60 s and the dwell do not fit between two bad values.
        let pauses = usize::from(hold_s == 0);
        assert_eq!(house.h.count(from, "FS"), pauses);
        assert_eq!(house.wakes(from), 0);
        assert_eq!(house.h.ctl.state == 0x03, hold_s > 0);
    }
}

#[test]
fn scenario_bad_and_good_values_take_turns() {
    for hold_s in [0, 300] {
        let mut house = house(hold_s, 10_000);
        house.sun = Sun::Spare(3_500);
        house.until_charging();
        house.run(60_000);
        let from = house.h.sent.len();
        let first = house.h.now;
        for _ in 0..288 {
            house.sun(Sun::Bad);
            house.sun = Sun::Spare(3_500);
            house.run(49_999);
        }
        assert_eq!((house.h.count(from, "FS"), house.wakes(from)), (1, 0));
        let fs = house.h.index_of(from, "FS").unwrap();
        let paused = house.h.sent[fs].at_ms - first;
        let hold_ms = u64::from(hold_s) * 1_000;
        assert!((hold_ms..=hold_ms + 1_500).contains(&paused), "{paused}");
    }
}

#[test]
fn scenario_one_good_reading_of_a_slow_meter() {
    for hold_s in [0, 300] {
        let mut house = house(hold_s, 75_000);
        *house.shedding() = Shedding {
            refresh_delay_s: 180,
            ..Shedding::DISABLED
        };
        house.sun = Sun::Spare(4_000);
        house.run(300_000);
        assert_eq!(house.h.ctl.state, 0x03);
        let from = house.h.sent.len();
        let first = house.h.now;
        for i in 0..RUN_MS / 75_000 {
            house.sun(if i % 2 == 0 { NIGHT } else { Sun::Spare(4_000) });
            house.run(74_999);
        }
        assert_eq!((house.h.count(from, "FS"), house.wakes(from)), (1, 0));
        let fs = house.h.index_of(from, "FS").unwrap();
        let paused = house.h.sent[fs].at_ms - first;
        let hold_ms = u64::from(hold_s) * 1_000;
        assert!((hold_ms..=hold_ms + 1_500).contains(&paused), "{paused}");
    }
}
