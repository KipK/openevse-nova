//! Scenarios of `grid-measurement` for power, currents and the dynamic power limit (change
//! `m2-load-shedding`, tasks 3.1 to 3.3), and INV2b, INV3 and INV7 on the statuses.

use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::ev_current::{EvCurrent, EvRange};
use evse_core::shedding::inputs::{GridInput, GridInputs, InputStatus};
use proptest::prelude::*;
use rapi::link::Observed;
use InputStatus::{Error, Live, Missing, Stale, Waiting};
use Quantity::{GridCurrentL1, GridCurrentL2, GridCurrentL3, GridPower, GridPowerLimit};

const ALL_TOPICS: u16 = 0b11_1111;

type Readings = [Option<RawReading>; Quantity::COUNT];

/// The cells, the inputs and the refresh delay of one unit.
struct Unit {
    inputs: GridInputs,
    cells: Readings,
    rev: u32,
    delay_s: u16,
    ev: EvCurrent,
    /// The vehicle's current, under a command of 32 A.
    ev_ma: i32,
}

impl Unit {
    fn new(delay_s: u16) -> Unit {
        Unit {
            inputs: GridInputs::new(),
            cells: [None; Quantity::COUNT],
            rev: 1,
            delay_s,
            ev: EvCurrent::default(),
            ev_ma: 0,
        }
    }

    fn put(&mut self, q: Quantity, reading: RawReading) {
        self.cells[q.index()] = Some(reading);
    }

    /// One control turn at `now`.
    fn turn(&mut self, now: u64) {
        self.inputs
            .observe(self.rev, ALL_TOPICS, &self.cells, self.delay_s, &self.ev);
        let meter = Observed {
            value: self.ev_ma,
            observed_at_ms: now,
        };
        let range = self.ev.record(now, Some(meter), 32_000);
        self.inputs.evaluate(now, self.delay_s, range);
    }

    /// A live value received at `at`, read in a turn 100 ms later.
    fn live(&mut self, q: Quantity, value: i32, at: u64) {
        self.put(q, RawReading::live(Ok(value), at));
        self.turn(at + 100);
    }

    fn input(&self, q: Quantity) -> &GridInput {
        match q {
            GridPower => self.inputs.power(),
            GridCurrentL1 => &self.inputs.currents()[0],
            GridCurrentL2 => &self.inputs.currents()[1],
            GridCurrentL3 => &self.inputs.currents()[2],
            _ => panic!("not followed: {q:?}"),
        }
    }

    fn status(&self, q: Quantity) -> InputStatus {
        self.input(q).status()
    }

    fn newest(&self, q: Quantity) -> Option<(i32, u64)> {
        self.input(q)
            .newest()
            .map(|r| (r.value_milli, r.received_at_ms))
    }

    fn retained(&self, q: Quantity) -> Option<(i32, u64)> {
        self.input(q)
            .retained()
            .map(|r| (r.value_milli, r.received_at_ms))
    }
}

/// Grid power live at 3000 W, last received at `at` (at least 5000).
fn power_live(delay_s: u16, at: u64) -> Unit {
    let mut u = Unit::new(delay_s);
    u.live(GridPower, 3_000_000, at - 5_000);
    u.live(GridPower, 3_000_000, at);
    assert_eq!(u.status(GridPower), Live);
    u
}

// ---- 3.1 -------------------------------------------------------------------------------

#[test]
fn scenario_reading_within_the_refresh_delay() {
    let mut u = Unit::new(60);
    u.live(GridPower, 4_100_000, 4_000);
    u.live(GridPower, 4_200_000, 10_000);
    u.turn(69_000);
    assert_eq!(u.status(GridPower), Live);
    assert_eq!(u.newest(GridPower), Some((4_200_000, 10_000)));
    // The delay itself is still within.
    u.turn(70_000);
    assert_eq!(u.status(GridPower), Live);
}

#[test]
fn scenario_reading_past_the_refresh_delay() {
    let mut u = power_live(60, 10_000);
    u.turn(71_000);
    assert_eq!(u.status(GridPower), Stale);
    // Seen again in its cell, the old reading starts nothing.
    u.turn(71_500);
    assert_eq!(u.status(GridPower), Stale);
}

#[test]
fn scenario_live_current_does_not_refresh_power() {
    let mut u = power_live(60, 10_000);
    for at in (11_000..=71_000).step_by(2_000) {
        u.live(GridCurrentL1, 5_000, at);
    }
    assert_eq!(u.status(GridCurrentL1), Live);
    assert_eq!(u.status(GridPower), Stale);
    assert_eq!(u.status(GridCurrentL2), Waiting);
}

#[test]
fn scenario_implausible_power() {
    let mut u = power_live(60, 10_000);
    u.live(GridPower, 900_000_000, 12_000);
    assert_eq!(u.status(GridPower), Error);
    assert_eq!(u.newest(GridPower), None);
}

#[test]
fn plausible_ranges_of_power_and_currents() {
    for (q, value, plausible) in [
        (GridPower, 500_000_000, true),
        (GridPower, -500_000_000, true),
        (GridPower, 500_000_001, false),
        (GridPower, -500_000_001, false),
        (GridPower, i32::MIN, false),
        (GridCurrentL1, 1_000_000, true),
        (GridCurrentL2, -1_000_000, true),
        (GridCurrentL3, 1_000_001, false),
        (GridCurrentL1, i32::MIN, false),
    ] {
        let mut u = Unit::new(60);
        u.live(q, value, 0);
        let want = if plausible { Waiting } else { Error };
        assert_eq!(u.status(q), want, "{q:?} {value}");
        assert_eq!(u.newest(q), plausible.then_some((value, 0)));
    }
}

#[test]
fn scenario_source_unavailable() {
    let mut u = power_live(60, 10_000);
    u.put(
        GridPower,
        RawReading::live(Err(PayloadError::NotANumber), 12_000),
    );
    u.turn(12_400);
    assert_eq!(u.status(GridPower), Error);
    assert_eq!(u.newest(GridPower), None);
    // It stays the cause, however old it gets.
    u.turn(200_000);
    assert_eq!(u.status(GridPower), Error);
}

#[test]
fn scenario_boot_with_only_retained_readings() {
    let mut u = Unit::new(60);
    let followed = [GridPower, GridCurrentL1, GridCurrentL2, GridCurrentL3];
    for (value, q) in (1_000..).zip(followed) {
        u.put(q, RawReading::retained(Ok(value), 2_000));
    }
    for now in [2_100, 8_000, 90_000] {
        u.turn(now);
        for (value, q) in (1_000..).zip(followed) {
            assert_eq!(u.status(q), Waiting);
            assert_eq!(u.newest(q), None);
            assert_eq!(u.retained(q), Some((value, 2_000)));
        }
    }
}

#[test]
fn scenario_replay_after_a_reconnect() {
    let mut u = power_live(60, 10_000);
    u.put(GridPower, RawReading::retained(Ok(500_000), 20_000));
    u.turn(20_100);
    assert_eq!(u.status(GridPower), Live);
    assert_eq!(u.newest(GridPower), Some((3_000_000, 10_000)));
    assert_eq!(u.retained(GridPower), Some((500_000, 20_000)));
    // The replay did not refresh the live value.
    u.turn(70_001);
    assert_eq!(u.status(GridPower), Stale);
}

#[test]
fn scenario_live_reading_after_a_retained_one() {
    let mut u = Unit::new(60);
    u.put(GridPower, RawReading::retained(Ok(7_000_000), 1_000));
    u.turn(1_100);
    assert_eq!(u.retained(GridPower), Some((7_000_000, 1_000)));
    // Only a valid live reading replaces it.
    u.put(
        GridPower,
        RawReading::live(Err(PayloadError::NotANumber), 2_000),
    );
    u.turn(2_100);
    assert_eq!(u.retained(GridPower), Some((7_000_000, 1_000)));
    u.live(GridPower, 2_000_000, 3_000);
    assert_eq!(u.retained(GridPower), None);
}

#[test]
fn another_retained_value_in_the_same_millisecond_is_another_reading() {
    let mut u = Unit::new(60);
    for value in [7_000_000, 5_000_000] {
        u.put(GridPower, RawReading::retained(Ok(value), 1_000));
        u.turn(1_100);
        assert_eq!(u.retained(GridPower), Some((value, 1_000)));
    }
}

#[test]
fn an_invalid_retained_reading_changes_nothing() {
    let mut u = power_live(60, 10_000);
    u.put(GridPower, RawReading::retained(Ok(500_000), 11_000));
    u.turn(11_100);
    let before = u.inputs;
    for value in [Err(PayloadError::NotANumber), Ok(900_000_000)] {
        u.put(GridPower, RawReading::retained(value, 12_000));
        u.turn(12_100);
        assert_eq!(u.inputs, before);
    }
}

#[test]
fn a_topic_not_configured_is_missing() {
    let mut u = Unit::new(60);
    let only_l3 = 1 << GridCurrentL3.index();
    u.inputs
        .observe(1, only_l3, &u.cells, 60, &EvCurrent::default());
    u.inputs.evaluate(100, 60, EvRange::default());
    assert_eq!(u.status(GridPower), Missing);
    assert_eq!(u.status(GridCurrentL1), Missing);
    assert_eq!(u.status(GridCurrentL2), Missing);
    assert_eq!(u.status(GridCurrentL3), Waiting);
}

#[test]
fn an_evaluation_with_the_previous_turns_time_ends_no_run() {
    // The shortest refresh delay, and a reading received after the clock of the evaluation.
    let mut u = power_live(5, 10_000);
    u.put(GridPower, RawReading::live(Ok(3_100_000), 11_000));
    u.turn(10_000);
    assert_eq!(u.status(GridPower), Live);
    // More than 1000 ms ahead is no such turn.
    u.turn(9_999);
    assert_eq!(u.status(GridPower), Stale);
}

// ---- 3.2 -------------------------------------------------------------------------------

#[test]
fn scenario_boot_with_readings_arriving() {
    let mut u = Unit::new(60);
    u.live(GridPower, 1_000_000, 20_000);
    assert_eq!(u.status(GridPower), Waiting);
    u.live(GridPower, 1_000_000, 22_000);
    assert_eq!(u.status(GridPower), Waiting);
    // Time alone does not count, only receive times do.
    u.turn(40_000);
    assert_eq!(u.status(GridPower), Waiting);
    u.live(GridPower, 1_000_000, 24_999);
    assert_eq!(u.status(GridPower), Waiting);
    u.live(GridPower, 1_000_000, 25_000);
    assert_eq!(u.status(GridPower), Live);
}

#[test]
fn scenario_replay_burst_after_a_source_restart() {
    let mut u = power_live(60, 10_000);
    u.turn(80_000);
    assert_eq!(u.status(GridPower), Stale);
    for (value, at) in [(1_000, 90_000), (2_000, 90_100), (3_000, 90_200)] {
        u.live(GridPower, value, at);
        assert_eq!(u.status(GridPower), Waiting);
    }
}

#[test]
fn scenario_error_then_recovery() {
    let mut u = power_live(60, 10_000);
    u.put(
        GridPower,
        RawReading::live(Err(PayloadError::NotANumber), 11_000),
    );
    u.turn(11_100);
    u.live(GridPower, 2_000_000, 12_000);
    assert_eq!(u.status(GridPower), Waiting);
    u.live(GridPower, 2_100_000, 18_000);
    assert_eq!(u.status(GridPower), Live);
}

#[test]
fn scenario_meter_slower_than_the_refresh_delay() {
    let mut u = Unit::new(60);
    for n in 1..20 {
        let at = n * 90_000;
        u.live(GridPower, 1_000_000, at);
        assert_eq!(u.status(GridPower), Waiting);
        u.turn(at + 60_500);
        assert_eq!(u.status(GridPower), Stale);
    }
    // The same without a turn in between to notice the gap.
    let mut u = Unit::new(60);
    for n in 1..20 {
        u.live(GridPower, 1_000_000, n * 90_000);
        assert_eq!(u.status(GridPower), Waiting);
    }
}

#[test]
fn scenario_refresh_delay_raised_while_stale() {
    let mut u = power_live(60, 10_000);
    u.turn(80_000);
    assert_eq!(u.status(GridPower), Stale);
    u.delay_s = 300;
    u.turn(80_500);
    assert_eq!(u.status(GridPower), Stale);
    u.live(GridPower, 1_000_000, 81_000);
    assert_eq!(u.status(GridPower), Waiting);
    u.live(GridPower, 1_000_000, 85_999);
    assert_eq!(u.status(GridPower), Waiting);
    u.live(GridPower, 1_000_000, 86_000);
    assert_eq!(u.status(GridPower), Live);
}

#[test]
fn scenario_topic_changed_during_a_charge() {
    let mut u = power_live(60, 10_000);
    u.live(GridCurrentL1, 5_000, 4_000);
    u.live(GridCurrentL1, 5_000, 10_000);
    u.put(GridCurrentL2, RawReading::retained(Ok(7_000), 10_000));
    u.put(GridPowerLimit, RawReading::live(Ok(4_000_000), 10_000));
    u.turn(10_200);
    assert_eq!(u.status(GridCurrentL1), Live);
    // The store clears the cells and moves the rev together.
    u.rev += 1;
    u.cells = [None; Quantity::COUNT];
    u.turn(10_500);
    for q in [GridPower, GridCurrentL1, GridCurrentL2] {
        assert_eq!(u.status(q), Waiting);
        assert_eq!(u.newest(q), None);
        assert_eq!(u.retained(q), None);
    }
    assert_eq!(u.inputs.dynamic_limit_w(), None);
    // The reading before the change does not count toward the two.
    u.live(GridPower, 3_000_000, 16_000);
    assert_eq!(u.status(GridPower), Waiting);
}

#[test]
fn the_same_reading_seen_again_after_its_run_ended_starts_no_run() {
    let mut u = power_live(60, 10_000);
    u.turn(71_000);
    u.delay_s = 600;
    for now in (71_500..100_000).step_by(500) {
        u.turn(now);
        assert_eq!(u.status(GridPower), Stale);
    }
    assert_eq!(u.newest(GridPower), Some((3_000_000, 10_000)));
}

#[test]
fn a_reading_received_before_the_newest_changes_nothing() {
    let mut u = power_live(60, 10_000);
    u.live(GridPower, 1_000_000, 9_000);
    assert_eq!(u.newest(GridPower), Some((3_000_000, 10_000)));
    // At the same time, another value is another message.
    u.live(GridPower, 1_000_000, 10_000);
    assert_eq!(u.newest(GridPower), Some((1_000_000, 10_000)));
}

// ---- 3.3 -------------------------------------------------------------------------------

#[test]
fn scenario_retained_limit_at_connection() {
    let mut u = Unit::new(60);
    u.put(GridPowerLimit, RawReading::retained(Ok(4_000_000), 1_000));
    u.turn(1_100);
    assert_eq!(u.inputs.dynamic_limit_w(), Some(4_000));
}

#[test]
fn scenario_old_limit_kept() {
    let mut u = Unit::new(60);
    u.live(GridPowerLimit, 4_000_000, 1_000);
    u.turn(36_001_000);
    assert_eq!(u.inputs.dynamic_limit_w(), Some(4_000));
}

#[test]
fn scenario_unavailable_limit() {
    let mut u = Unit::new(60);
    let unavailable = Err(PayloadError::NotANumber);
    // Before any valid value it is absent.
    u.put(GridPowerLimit, RawReading::live(unavailable, 500));
    u.turn(600);
    assert_eq!(u.inputs.dynamic_limit_w(), None);
    u.live(GridPowerLimit, 4_000_000, 1_000);
    for (value, at) in [(unavailable, 2_000), (Ok(600_000_000), 3_000)] {
        u.put(GridPowerLimit, RawReading::live(value, at));
        u.turn(at + 100);
        assert_eq!(u.inputs.dynamic_limit_w(), Some(4_000));
    }
}

#[test]
fn bounds_of_the_dynamic_limit() {
    for (milli, want) in [
        (0, Some(0)),
        (500_000_000, Some(500_000)),
        // Rounded toward the lower limit.
        (4_000_999, Some(4_000)),
        (500_001_000, None),
        (500_000_001, None),
        (-1, None),
        (i32::MIN, None),
    ] {
        let mut u = Unit::new(60);
        u.live(GridPowerLimit, milli, 1_000);
        assert_eq!(u.inputs.dynamic_limit_w(), want, "{milli}");
    }
}

// ---- properties ------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Message {
    Valid(i32),
    Bad,
    Retained(i32),
    Nothing,
    NewRev,
}

#[derive(Clone, Debug)]
struct Step {
    /// The delay in force from the end of the previous turn.
    delay_s: u16,
    /// Receipt after the previous turn, then the turn that reads it.
    after_ms: u64,
    lag_ms: u64,
    message: Message,
    /// More evaluations between the previous turn and the receipt, in thousandths of it.
    extra: Vec<u64>,
}

fn step() -> impl Strategy<Value = Step> {
    let message = prop_oneof![
        8 => (0i32..3).prop_map(Message::Valid),
        1 => Just(Message::Bad),
        2 => (0i32..3).prop_map(Message::Retained),
        1 => Just(Message::Nothing),
        1 => Just(Message::NewRev),
    ];
    let after = prop_oneof![
        1 => Just(0u64),
        4 => 0u64..3_000,
        4 => 4_000u64..6_500,
        2 => 6_500u64..25_000,
    ];
    let delay = prop_oneof![Just(5u16), Just(6), Just(10), Just(20)];
    (
        delay,
        after,
        0u64..=500,
        message,
        proptest::collection::vec(0u64..=1_000, 0..4),
    )
        .prop_map(|(delay_s, after_ms, lag_ms, message, extra)| Step {
            delay_s,
            after_ms,
            lag_ms,
            message,
            extra,
        })
}

/// What happened, in order, since the last rev change.
#[derive(Clone, Copy, Debug)]
enum Event {
    Valid { value: i32, at: u64, delay_ms: u64 },
    Bad,
    Judged { now: u64, delay_ms: u64 },
}

/// The status by the wording of the spec: scans the whole history backwards, keeps no state.
fn expected(log: &[Event]) -> InputStatus {
    let mut newest: Option<u64> = None;
    // Received this much later, the next reading breaks the run.
    let mut next: Option<(u64, u64)> = None;
    let judged_late = |at: u64, judged: &[(u64, u64)]| judged.iter().any(|&(now, d)| now > at + d);
    let mut judged = Vec::new();
    for event in log.iter().rev() {
        match *event {
            Event::Judged { now, delay_ms } => judged.push((now, delay_ms)),
            Event::Bad => {
                return if newest.is_none() { Error } else { Waiting };
            }
            Event::Valid { at, delay_ms, .. } => {
                let late = judged_late(at, &judged);
                match newest {
                    None if late => return Stale,
                    None => newest = Some(at),
                    Some(newest) => {
                        let broken = next.is_some_and(|(next_at, d)| next_at - at > d);
                        if late || broken {
                            return Waiting;
                        }
                        if newest - at >= 5_000 {
                            return Live;
                        }
                    }
                }
                next = Some((at, delay_ms));
                judged.clear();
            }
        }
    }
    Waiting
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// INV3 and INV7: `live` needs two valid live readings at least 5000 ms apart, with no rev
    /// change, error or stale period between them, whatever the refresh delay does; and
    /// evaluations between two readings change no status.
    #[test]
    fn property_live_needs_two_spaced_readings(
        steps in proptest::collection::vec(step(), 1..25),
    ) {
        let mut sparse = Unit::new(60);
        let mut dense = Unit::new(60);
        let mut log: Vec<Event> = Vec::new();
        let mut now = 1_000;
        for s in steps {
            let delay_ms = u64::from(s.delay_s) * 1_000;
            sparse.delay_s = s.delay_s;
            dense.delay_s = s.delay_s;
            // A new delay is judged in the turn that takes it.
            sparse.turn(now);
            dense.turn(now);
            log.push(Event::Judged { now, delay_ms });
            let mut extra = s.extra;
            extra.sort_unstable();
            for thousandth in extra {
                dense.turn(now + s.after_ms * thousandth / 1_000);
            }
            let at = now + s.after_ms;
            now = at + s.lag_ms;
            match s.message {
                Message::Valid(value) => {
                    // The same value at the same time is the same message.
                    let same = |e: &Event| matches!(
                        *e, Event::Valid { value: v, at: t, .. } if (v, t) == (value, at));
                    if !log.iter().any(same) {
                        log.push(Event::Valid { value, at, delay_ms });
                    }
                    sparse.put(GridPower, RawReading::live(Ok(value), at));
                }
                Message::Bad => {
                    log.push(Event::Bad);
                    sparse.put(GridPower, RawReading::live(Err(PayloadError::OutOfRange), at));
                }
                Message::Retained(value) => {
                    sparse.put(GridPower, RawReading::retained(Ok(value), at));
                }
                Message::Nothing => {}
                Message::NewRev => {
                    log.clear();
                    sparse.rev += 1;
                    sparse.cells = [None; Quantity::COUNT];
                }
            }
            dense.rev = sparse.rev;
            dense.cells = sparse.cells;
            sparse.turn(now);
            dense.turn(now);
            log.push(Event::Judged { now, delay_ms });
            prop_assert_eq!(sparse.status(GridPower), expected(&log), "{:?}", log);
            prop_assert_eq!(dense.status(GridPower), sparse.status(GridPower));
        }
    }

    /// INV2b: with or without the retained readings, every status and every live value is the
    /// same at every turn.
    #[test]
    fn property_a_retained_reading_changes_no_status(
        steps in proptest::collection::vec((step(), 0usize..4), 1..25),
    ) {
        let followed = [GridPower, GridCurrentL1, GridCurrentL2, GridCurrentL3];
        let mut with = Unit::new(60);
        let mut without = Unit::new(60);
        let mut now = 1_000;
        for (s, index) in steps {
            let q = followed[index];
            let at = now + s.after_ms;
            now = at + s.lag_ms;
            let (reading, retained) = match s.message {
                Message::Valid(v) => (Some(RawReading::live(Ok(v), at)), false),
                Message::Bad => (Some(RawReading::live(Err(PayloadError::TooLong), at)), false),
                Message::Retained(v) => (Some(RawReading::retained(Ok(v), at)), true),
                Message::Nothing => (None, false),
                Message::NewRev => {
                    for u in [&mut with, &mut without] {
                        u.rev += 1;
                        u.cells = [None; Quantity::COUNT];
                    }
                    (None, false)
                }
            };
            if reading.is_some() {
                with.cells[q.index()] = reading;
                without.cells[q.index()] = reading.filter(|_| !retained);
            }
            for u in [&mut with, &mut without] {
                u.delay_s = s.delay_s;
                u.ev_ma = (s.after_ms % 32) as i32 * 1_000;
                u.turn(now);
            }
            for q in followed {
                prop_assert_eq!(with.status(q), without.status(q));
                // The vehicle's current around it included.
                prop_assert_eq!(with.input(q).newest(), without.input(q).newest());
                prop_assert_eq!(without.retained(q), None);
            }
            if retained {
                prop_assert_eq!(with.retained(q).map(|(_, t)| t), Some(at));
            }
        }
    }
}
