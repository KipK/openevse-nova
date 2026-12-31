//! INV4, INV5, INV14 and the arithmetic of the cap (change `m2-load-shedding`, tasks 3.6 and
//! 3.8). The oracles keep the whole history and recompute every cap from it, in `i128` and
//! without buckets; they share no code with the shedder.
//!
//! Then S1 to S5, S9 and S10 of the overrun signal (change `m5-overrun-signal`, task 2.4). They judge
//! the caps of a whole run after it, from the messages sent, and against a twin that never gets the
//! signal.

mod shedding_support;

use evse_core::constraints::CapState;
use evse_core::measurement::{PayloadError, RawReading};
use evse_core::shedding::shedder::SheddingState;
use evse_core::shedding::{Fallback, Settings};
use proptest::prelude::*;
use shedding_support::*;

/// What one input allows for a vehicle current, by the wording of D4.2.
#[derive(Clone, Copy, Debug)]
enum Rule {
    /// Limit mW, effective voltage mV, phases.
    Power(i128, i128, i128),
    /// Limit mA.
    Current(i128),
}

impl Rule {
    fn over(self, value: i128) -> bool {
        match self {
            Rule::Power(limit, ..) => value > limit,
            Rule::Current(limit) => value.abs() > limit,
        }
    }

    fn cap(self, value: i128, ev_ma: i128) -> i128 {
        match self {
            // (I × V × n + headroom × 1000) / (V × n), rounded down.
            Rule::Power(limit, mv, n) => {
                (ev_ma * mv * n + (limit - value) * 1000).div_euclid(mv * n)
            }
            Rule::Current(limit) => {
                let house = value.abs() - ev_ma;
                if house > 0 {
                    limit - house
                } else {
                    limit
                }
            }
        }
        .max(0)
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// A steady vehicle and one reading: the cap is the plain formula, for any value the types
    /// can carry; no overflow, no panic, rounded down also for a negative headroom.
    #[test]
    fn property_the_cap_of_a_steady_vehicle_is_the_formula(
        power_limit_w in prop_oneof![1u32..=500_000, Just(1u32), Just(500_000u32), Just(u32::MAX)],
        current_limit_ma in prop_oneof![
            Just(0u32), 1u32..=1_000_000, Just(1_000_000u32), Just(u32::MAX)],
        power_w in prop_oneof![-500_000i32..=500_000, -10_000i32..=10_000, Just(-500_000), Just(500_000)],
        l1_ma in prop_oneof![-1_000_000i32..=1_000_000, Just(-1_000_000), Just(1_000_000)],
        ev_ma in prop_oneof![0u32..=80_000, Just(0u32), Just(i32::MAX as u32)],
        voltage_mv in 80_000u32..=480_000,
        three in any::<bool>(),
    ) {
        let mut u = Unit::charging(limits(power_limit_w, current_limit_ma), ev_ma);
        u.voltage_mv = voltage_mv;
        u.phases = if three { 3 } else { 1 };
        u.settle(&[
            (GridPower, power_w),
            (GridCurrentL1, l1_ma),
            (GridCurrentL2, l1_ma),
            (GridCurrentL3, l1_ma),
        ]);
        let power = Rule::Power(
            i128::from(power_limit_w) * 1000,
            voltage_mv.into(),
            u.phases.into(),
        );
        let mut want = power.cap(i128::from(power_w) * 1000, ev_ma.into());
        if current_limit_ma > 0 {
            want = want.min(Rule::Current(current_limit_ma.into()).cap(l1_ma.into(), ev_ma.into()));
        }
        // A cap no installation reaches saturates.
        prop_assert_eq!(u.cap().map(i128::from), Some(want.min(i128::from(u32::MAX) - 1)));
    }
}

/// One control turn of the history property.
#[derive(Clone, Debug)]
struct Step {
    after_ms: u64,
    meter_ma: Option<i32>,
    commanded_a: Option<u32>,
    /// Headroom left by a new power reading, W.
    headroom_w: Option<i32>,
    l1_ma: Option<i32>,
    voltage_mv: Option<u32>,
}

fn step() -> impl Strategy<Value = Step> {
    use proptest::option::weighted;
    (
        250u64..=500,
        weighted(0.4, prop_oneof![1 => Just(-1i32), 9 => 0i32..36_000]),
        weighted(0.04, prop_oneof![1 => Just(0u32), 5 => 6u32..=32]),
        weighted(0.15, -3_000i32..=6_000),
        weighted(0.15, -45_000i32..=45_000),
        weighted(0.01, 80_000u32..=480_000),
    )
        .prop_map(
            |(after_ms, meter_ma, commanded_a, headroom_w, l1_ma, voltage_mv)| Step {
                after_ms,
                meter_ma,
                commanded_a,
                headroom_w,
                l1_ma,
                voltage_mv,
            },
        )
}

/// Stretches of turns, some without any `$GG`.
fn history() -> impl Strategy<Value = Vec<Step>> {
    let stretch =
        (0u8..4, proptest::collection::vec(step(), 1..60)).prop_map(|(kind, mut steps)| {
            if kind == 0 {
                for s in &mut steps {
                    s.meter_ma = None;
                }
            }
            steps
        });
    proptest::collection::vec(stretch, 1..5).prop_map(|s| s.concat())
}

/// The vehicle current recorded in one turn, by the wording of D4.1.
#[derive(Clone, Copy, Debug)]
struct Recorded {
    at: u64,
    low: i128,
    high: i128,
}

/// The caps one turn allows.
#[derive(Clone, Copy, Debug)]
struct Allowed {
    at: u64,
    /// With the highest current of the last 7 s, and of the last 8 s.
    high_7: i128,
    high_8: i128,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// INV4 and INV14 on the cap in force, at every turn with both inputs live:
    /// - over a limit, the cap is at most the one with the highest current of that reading;
    /// - else at most the highest one allowed in the last 8 s, or now while paused;
    /// - a rise comes in a turn that takes a reading (INV5), and goes at most to the cap with the
    ///   lowest current of the 10 s, for the newest reading of each input and the one before it;
    /// - a fall goes no lower than what the highest current of the 7 s proves.
    #[test]
    fn property_the_cap_moves_only_as_far_as_the_readings_prove(
        steps in history(),
        current_limit in any::<bool>(),
        rise_filter_s in prop_oneof![Just(0u16), Just(7), Just(12), Just(30)],
        three in any::<bool>(),
    ) {
        const LIMIT_W: i32 = 9_000;
        const LIMIT_MA: u32 = 40_000;
        let mut u = Unit::charging(
            Settings {
                rise_filter_s,
                refresh_delay_s: 600,
                ..limits(LIMIT_W as u32, if current_limit { LIMIT_MA } else { 0 })
            },
            10_000,
        );
        u.phases = if three { 3 } else { 1 };
        // Followed for 20 s with this one current.
        let mut recorded = vec![Recorded { at: 0, low: 10_000, high: 10_000 }];
        for at in (0..=20_000).step_by(250) {
            recorded.push(Recorded { at, low: 10_000, high: 10_000 });
        }
        let mut last_meter = (10_000i32, u.now);
        // Receipt and value of the newest reading: power, L1, L2, L3.
        let mut newest = [(u.now, 5_000_000i128), (u.now, 0), (u.now, 0), (u.now, 0)];
        let mut before_newest = newest;
        for q in [GridCurrentL1, GridCurrentL2, GridCurrentL3] {
            u.put(q, 0);
        }
        u.put(GridPower, 5_000);
        let mut allowed: Vec<Allowed> = Vec::new();
        let mut previous: Option<u32> = None;
        // The first turns only make the inputs live.
        let lead = (0..16).map(|i| Step {
            after_ms: 500,
            meter_ma: Some(10_000),
            commanded_a: None,
            headroom_w: (i == 12).then_some(4_000),
            l1_ma: (i == 12).then_some(1),
            voltage_mv: None,
        });
        for s in lead.chain(steps) {
            u.now += s.after_ms;
            if let Some(a) = s.commanded_a {
                u.commanded_ma = a * 1000;
            }
            for (slot, older) in before_newest.iter_mut().enumerate() {
                let new = if slot == 0 { s.headroom_w } else { s.l1_ma };
                if new.is_some() {
                    *older = newest[slot];
                }
            }
            if let Some(mv) = s.voltage_mv {
                u.voltage_mv = mv;
            }
            let mut gap = u.now - last_meter.1 > 2_500;
            if let Some(ma) = s.meter_ma {
                u.meter_ma = Some(ma);
                u.hear();
                if ma >= 0 {
                    last_meter = (ma, u.now);
                }
            }
            if let Some(headroom_w) = s.headroom_w {
                u.put(GridPower, LIMIT_W - headroom_w);
                newest[0] = (u.now, i128::from(LIMIT_W - headroom_w) * 1000);
            }
            if let Some(ma) = s.l1_ma {
                for (q, slot) in [GridCurrentL1, GridCurrentL2, GridCurrentL3].into_iter().zip(1..) {
                    u.put(q, ma);
                    newest[slot] = (u.now, ma.into());
                }
            }
            u.turn();

            let silent = u.now - last_meter.1 > 2_500;
            gap |= silent;
            let commanded = i128::from(u.commanded_ma);
            let high = i128::from(last_meter.0).min(commanded);
            recorded.push(Recorded { at: u.now, low: if gap { 0 } else { high }, high });

            let rules = [
                Some(Rule::Power(
                    i128::from(LIMIT_W) * 1000,
                    u.voltage_mv.into(),
                    u.phases.into(),
                )),
                current_limit.then_some(Rule::Current(LIMIT_MA.into())),
                (current_limit && three).then_some(Rule::Current(LIMIT_MA.into())),
                (current_limit && three).then_some(Rule::Current(LIMIT_MA.into())),
            ];
            let mut turn = Allowed { at: u.now, high_7: i128::MAX, high_8: i128::MAX };
            let (mut over_7, mut over_8, mut low_10) = (i128::MAX, i128::MAX, i128::MAX);
            for ((rule, (received, value)), older) in rules.iter().zip(newest).zip(before_newest) {
                let Some(rule) = rule else { continue };
                let since = |ms: u64| {
                    let from = received.saturating_sub(ms);
                    recorded.iter().rev().take_while(move |r| r.at >= from)
                };
                let low = since(10_000).map(|r| r.low).min().unwrap();
                let high_7 = since(7_000).map(|r| r.high).max().unwrap();
                let high_8 = since(8_000).map(|r| r.high).max().unwrap();
                low_10 = low_10.min(rule.cap(value, low));
                let of_older = |r: &&Recorded| r.at >= older.0.saturating_sub(10_000) && r.at < received;
                let low = recorded.iter().filter(of_older).map(|r| r.low).min().unwrap();
                low_10 = low_10.min(rule.cap(older.1, low));
                if rule.over(value) {
                    over_7 = over_7.min(rule.cap(value, high_7));
                    over_8 = over_8.min(rule.cap(value, high_8));
                    turn.high_7 = turn.high_7.min(rule.cap(value, high_7));
                    turn.high_8 = turn.high_8.min(rule.cap(value, high_8));
                } else {
                    let unseen = if silent { commanded } else { 0 };
                    turn.high_7 = turn.high_7.min(rule.cap(value, high_7.max(unseen)));
                    turn.high_8 = turn.high_8.min(rule.cap(value, high_8.max(unseen)));
                }
            }
            allowed.push(turn);

            if u.status().state != SheddingState::Active {
                previous = u.cap();
                continue;
            }
            let cap = i128::from(u.cap().unwrap());
            prop_assert!(cap <= over_8, "over: {cap} > {over_8}");
            let held = |ms: u64, of: fn(&Allowed) -> i128| {
                allowed.iter().rev().take_while(|a| u.now - a.at <= ms).map(of).max().unwrap()
            };
            let paused = commanded == 0;
            let bound = if paused { turn.high_8 } else { held(8_000, |a| a.high_8) };
            prop_assert!(cap <= bound, "within: {cap} > {bound}");
            let before = i128::from(previous.unwrap_or(u32::MAX));
            // The end of a stop is no rise: the newest readings alone decide it (D6).
            if cap > before && before >= 6_000 {
                prop_assert!(cap <= low_10, "rise: {cap} > {low_10}");
                prop_assert!(s.headroom_w.is_some() || (current_limit && s.l1_ma.is_some()));
            }
            // After a stop the cap follows the lowest current both ways (D6).
            if cap < before && before >= 6_000 {
                let held_7 = if paused { turn.high_7 } else { held(7_000, |a| a.high_7) };
                let least = over_7.min(held_7);
                prop_assert!(cap >= least, "fall: {cap} < {least}");
            }
            previous = u.cap();
        }
    }

    /// INV5 and INV5b: with a steady vehicle the cap rises only in a turn that takes a reading, to
    /// what a sliding minimum of the last W s and the reading before allow, restarted at each stop
    /// end, and with the first reading after 1.125 × W.
    #[test]
    fn property_the_rise_filter_is_a_sliding_minimum(
        steps in proptest::collection::vec(
            (250u64..=500, proptest::option::weighted(0.08, 0u32..30_000)), 1..500),
        rise_filter_s in prop_oneof![Just(0u16), Just(3), Just(7), Just(8), Just(13), Just(30)],
    ) {
        const EV_MA: u32 = 10_000;
        let mut u = Unit::charging(
            Settings { rise_filter_s, refresh_delay_s: 600, ..limits(0, 100_000) },
            EV_MA,
        );
        // The cap of an L1 reading of `house + EV`: 100 A − house.
        let put = |u: &mut Unit, cap: u32| {
            u.put(GridCurrentL1, (100_000 - cap + EV_MA) as i32);
        };
        let hold_ms = u64::from(rise_filter_s.max(7)) * 1_000;
        let (mut low, mut earlier) = (20_000, 20_000);
        put(&mut u, low);
        u.turn();
        let mut before = u.cap().unwrap();
        // (time, cap a rise may use): the cap in force while the fallback holds.
        let mut lows = vec![(u.now, before)];
        let mut live_at = None;
        for (i, (after_ms, new)) in (0..12).map(|i| (500, (i == 11).then_some(20_000))).chain(steps).enumerate() {
            u.now += after_ms;
            if let Some(cap) = new {
                (earlier, low) = (low, cap);
                put(&mut u, low);
            }
            if i % 2 == 0 {
                u.hear();
            }
            u.turn();
            let cap = u.cap().unwrap();
            if !matches!(u.state(), CapState::Fresh { .. }) {
                lows.push((u.now, cap));
                before = cap;
                continue;
            }
            live_at.get_or_insert(u.now);
            if before < 6_000 {
                // A restart never waits (INV5b), whatever W.
                prop_assert_eq!(cap, low);
                lows.clear();
                lows.push((u.now, cap));
            } else {
                lows.push((u.now, low));
                let least = |ms: u64| {
                    lows.iter().rev().take_while(|(at, _)| u.now - at <= ms).map(|l| l.1).min().unwrap()
                };
                if cap > before {
                    prop_assert!(new.is_some(), "{cap} > {before} without a reading");
                    let agreed = least(hold_ms).min(earlier);
                    prop_assert!(cap <= agreed, "{cap} > {agreed}");
                }
                if new.is_some() {
                    let late = least(hold_ms * 9 / 8).min(earlier);
                    prop_assert!(cap >= late, "{cap} < {late}");
                }
            }
            before = cap;
        }
        prop_assert!(live_at.is_some());
    }

    /// INV2 (S3 on the output), with the same vehicle current in both runs: at every turn the cap
    /// is at most the one of the same sequence without the retained readings, for any filter and
    /// fallback; and what the readings and the rise filter give next does not depend on them.
    #[test]
    fn scenario_mixed_live_and_retained_inputs(
        steps in proptest::collection::vec(
            (step(), 0usize..4, 0u8..10, 0i32..=1_000, 0u64..6_000), 1..80),
        power in any::<bool>(),
        stop in any::<bool>(),
        three in any::<bool>(),
        rise_filter_s in prop_oneof![Just(0u16), Just(20), Just(60)],
        refresh_delay_s in prop_oneof![Just(5u16), Just(20), Just(60)],
    ) {
        let settings = Settings {
            rise_filter_s,
            refresh_delay_s,
            fallback: if stop { Fallback::Stop } else { Fallback::Min },
            ..limits(if power { 9_000 } else { 0 }, 40_000)
        };
        let mut with = Unit::charging(settings, 10_000);
        with.phases = if three { 3 } else { 1 };
        let mut without = Unit::charging(settings, 10_000);
        without.phases = with.phases;
        let quantities = [GridPower, GridCurrentL1, GridCurrentL2, GridCurrentL3];
        for (s, input, kind, value, pause_ms) in steps {
            let q = quantities[input];
            // -3 to 13 kW around 9 kW, 0 to 60 A around 40 A.
            let milli = if input == 0 { (value * 16 - 3_000) * 1_000 } else { value * 60 };
            let now = with.now;
            let reading = match kind {
                0..=5 => Some(RawReading::live(Ok(milli), now)),
                6..=8 => Some(RawReading::retained(Ok(milli), now)),
                _ => Some(RawReading::live(Err(PayloadError::NotANumber), now)),
            };
            let retained = (6..=8).contains(&kind);
            for (u, cell) in [
                (&mut with, reading),
                (&mut without, reading.filter(|_| !retained)),
            ] {
                u.cells[q.index()] = cell;
                u.meter_ma = s.meter_ma;
                if let Some(a) = s.commanded_a {
                    u.commanded_ma = a * 1_000;
                }
            }
            for _ in 0..=pause_ms / STEP_MS {
                with.run(STEP_MS);
                without.run(STEP_MS);
                let (a, b) = (with.cap().unwrap_or(u32::MAX), without.cap().unwrap_or(u32::MAX));
                prop_assert!(a <= b, "{a} with, {b} without");
                prop_assert_eq!(with.status(), without.status());
            }
        }
        // Without its cells' retained values, the same cap in force.
        for u in [&mut with, &mut without] {
            for q in quantities {
                u.put(q, 0);
            }
            u.turn();
        }
        prop_assert_eq!(with.state(), without.state());
    }
}

// ---- the overrun signal ------------------------------------------------------------------------

const SUPPLY_W: i32 = 9_000;

#[derive(Clone, Copy, Debug)]
enum Say {
    On,
    Off,
    Bad,
    RetainedOn,
    RetainedOff,
}

#[derive(Clone, Copy, Debug)]
enum Meter {
    Silent,
    /// A reading of this power now, then every so many seconds.
    Every(i32, u64),
    Error,
    Retained(i32),
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Nothing,
    Fallback,
    RiseFilter(u16),
    PowerLimit(u32),
    /// The measurement settings are stored: a new revision, no reading kept.
    Store,
    Toggle,
}

/// Some time with the same surroundings.
#[derive(Clone, Copy, Debug)]
struct Stretch {
    say: Option<Say>,
    /// ... and again every so many seconds.
    again_s: Option<u64>,
    meter: Meter,
    ev_ma: u32,
    change: Change,
    long_s: u64,
}

fn say() -> impl Strategy<Value = Say> {
    prop_oneof![
        6 => Just(Say::On),
        3 => Just(Say::Off),
        1 => Just(Say::Bad),
        1 => Just(Say::RetainedOn),
        1 => Just(Say::RetainedOff),
    ]
}

/// Readings within `power_w`; `changes`: the settings change too.
fn stretch(power_w: std::ops::Range<i32>, changes: bool) -> impl Strategy<Value = Stretch> {
    use proptest::option::weighted;
    let meter = prop_oneof![
        3 => Just(Meter::Silent),
        6 => (power_w.clone(), prop_oneof![1u64..=6, 10u64..=30]).prop_map(|(w, s)| Meter::Every(w, s)),
        1 => Just(Meter::Error),
        1 => power_w.prop_map(Meter::Retained),
    ];
    let change = prop_oneof![
        12 => Just(Change::Nothing),
        1 => Just(Change::Fallback),
        1 => prop_oneof![Just(0u16), Just(10), Just(60)].prop_map(Change::RiseFilter),
        1 => (5_000u32..15_000).prop_map(Change::PowerLimit),
        1 => Just(Change::Store),
        1 => Just(Change::Toggle),
    ];
    (
        weighted(0.6, say()),
        weighted(0.2, 5u64..=40),
        meter,
        prop_oneof![1 => Just(0u32), 3 => (6u32..=32).prop_map(|a| a * 1_000)],
        change,
        prop_oneof![1u64..=20, 5u64..=100],
    )
        .prop_map(
            move |(say, again_s, meter, ev_ma, change, long_s)| Stretch {
                say,
                again_s,
                meter,
                ev_ma,
                change: if changes { change } else { Change::Nothing },
                long_s,
            },
        )
}

#[derive(Clone, Copy, Debug)]
struct Setup {
    delay_s: u8,
    rise_filter_s: u16,
    refresh_delay_s: u16,
    stop: bool,
    three: bool,
    turn_ms: u64,
}

prop_compose! {
    fn setup()(
        delay_s in prop_oneof![Just(10u8), Just(15), 10u8..=60],
        rise_filter_s in prop_oneof![Just(0u16), Just(10), Just(60)],
        refresh_delay_s in prop_oneof![Just(10u16), Just(30), Just(90)],
        stop in any::<bool>(),
        three in any::<bool>(),
        turn_ms in 200u64..=1_000,
    ) -> Setup {
        Setup { delay_s, rise_filter_s, refresh_delay_s, stop, three, turn_ms }
    }
}

/// One control turn, as seen from the outside.
#[derive(Clone, Copy, Debug)]
struct Seen {
    at: u64,
    enabled: bool,
    /// Every needed input is live.
    live: bool,
    min: bool,
    /// The receipt of the message with which the signal came on, while it is on.
    on: Option<u64>,
    /// Which signal that is: the same number until it goes off.
    signal: u32,
    /// Shedding was enabled at this turn, the latest time.
    enabled_at: u64,
    /// The receipt of the newest reading over the limit.
    over_at: Option<u64>,
    cap: u32,
    /// Of the same run without the signal.
    twin: u32,
}

fn shown_cap(u: &Unit) -> u32 {
    u.cap().unwrap_or(u32::MAX)
}

/// The run of a unit beside its twin, which gets everything but the signal.
fn drive(setup: Setup, stretches: &[Stretch]) -> Result<Vec<Seen>, TestCaseError> {
    let settings = Settings {
        rise_filter_s: setup.rise_filter_s,
        refresh_delay_s: setup.refresh_delay_s,
        fallback: if setup.stop {
            Fallback::Stop
        } else {
            Fallback::Min
        },
        ..limits(SUPPLY_W as u32, 0)
    };
    let mut units = [(); 2].map(|()| {
        let mut u = Unit::charging(settings, 10_000);
        u.phases = if setup.three { 3 } else { 1 };
        u.overrun_delay_s = setup.delay_s;
        u
    });
    let mut seen: Vec<Seen> = Vec::new();
    // The latest live message of the signal, by the words of D2.
    let mut said: Option<(u64, bool)> = None;
    let (mut signal, mut stored, mut enabled_at) = (0, false, units[0].now);
    let mut over_at = None;
    for s in stretches {
        let begin = units[0].now;
        match s.change {
            Change::Store => (said, stored, over_at) = (None, true, None),
            Change::Toggle if !units[0].settings.enabled => enabled_at = begin,
            _ => {}
        }
        for u in &mut units {
            match s.change {
                Change::Nothing => {}
                Change::Fallback => {
                    u.settings.fallback = match u.settings.fallback {
                        Fallback::Stop => Fallback::Min,
                        Fallback::Min => Fallback::Stop,
                    }
                }
                Change::RiseFilter(s) => u.settings.rise_filter_s = s,
                Change::PowerLimit(w) => u.settings.power_limit_w = w,
                Change::Store => {
                    u.rev += 1;
                    u.cells = Default::default();
                }
                Change::Toggle => u.settings.enabled ^= true,
            }
            u.meter_ma = Some(s.ev_ma as i32);
            u.commanded_ma = s.ev_ma;
        }
        let (mut next_say, mut next_reading) = (begin, begin);
        while units[0].now < begin + s.long_s * 1_000 {
            let now = units[0].now;
            if let Some(say) = s.say.filter(|_| now >= next_say) {
                next_say = s.again_s.map_or(u64::MAX, |s| now + s * 1_000);
                let on = matches!(say, Say::On | Say::RetainedOn);
                let value = Ok(if on { 1_000 } else { 0 });
                let (live, value) = match say {
                    Say::On | Say::Off => (true, value),
                    Say::Bad => (true, Err(PayloadError::NotANumber)),
                    Say::RetainedOn | Say::RetainedOff => (false, value),
                };
                units[0].cells[GridOverrun.index()] = Some(if live {
                    said = Some((now, on));
                    RawReading::live(value, now)
                } else {
                    RawReading::retained(value, now)
                });
            }
            if now >= next_reading {
                next_reading = u64::MAX;
                let reading = match s.meter {
                    Meter::Silent => None,
                    Meter::Every(w, every_s) => {
                        next_reading = now + every_s * 1_000;
                        if w as u32 > units[0].settings.power_limit_w {
                            over_at = Some(now);
                        }
                        Some(RawReading::live(Ok(w * 1_000), now))
                    }
                    Meter::Error => Some(RawReading::live(Err(PayloadError::NotANumber), now)),
                    Meter::Retained(w) => Some(RawReading::retained(Ok(w * 1_000), now)),
                };
                if reading.is_some() {
                    for u in &mut units {
                        u.cells[GridPower.index()] = reading;
                    }
                }
            }
            for u in &mut units {
                u.now += setup.turn_ms;
                u.hear();
                u.turn();
            }
            let [with, twin] = &units;
            let at = with.now;
            let enabled = with.settings.enabled;
            let on = said
                .filter(|&(received, on)| on && enabled && at - received <= 900_000)
                .map(|(received, _)| received);
            let before = seen.last().and_then(|s| s.on);
            if before.is_none() || stored {
                signal += 1;
            }
            let on = on.map(|received| before.filter(|_| !stored).unwrap_or(received));
            stored = false;
            seen.push(Seen {
                at,
                enabled,
                live: with.status().state == SheddingState::Active,
                min: with.settings.fallback == Fallback::Min,
                on,
                signal,
                enabled_at: enabled_at + setup.turn_ms,
                over_at,
                cap: shown_cap(with),
                twin: shown_cap(twin),
            });
            prop_assert_eq!(with.status().state, twin.status().state);
            prop_assert_eq!(with.status().power_limit_w, twin.status().power_limit_w);
        }
    }
    Ok(seen)
}

/// The turns of each signal, in order.
fn signals(seen: &[Seen]) -> impl Iterator<Item = &[Seen]> {
    seen.chunk_by(|a, b| a.on.is_some() == b.on.is_some() && a.signal == b.signal)
        .filter(|turns| turns[0].on.is_some())
}

/// From when the delay of this signal counts: its receipt or the start of shedding, then once the
/// first reading over the limit from its receipt on, if it comes within the delay.
fn starts_at(turns: &[Seen], delay_ms: u64) -> u64 {
    let received = turns[0].on.unwrap();
    let start = received.max(turns[0].enabled_at);
    let over = turns.iter().filter_map(|t| t.over_at);
    let first_over = over.filter(|at| *at >= received).min();
    first_over
        .filter(|at| *at < start + delay_ms)
        .map_or(start, |at| at.max(start))
}

/// Readings from 0 to 15 kW under a limit of 9 kW.
fn any_run(changes: bool) -> impl Strategy<Value = Vec<Stretch>> {
    proptest::collection::vec(stretch(0..15_000, changes), 1..16)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// S1, whatever the readings, the fallback and the settings do.
    #[test]
    fn property_s1_the_cap_never_rises_while_the_signal_is_on(
        setup in setup(),
        stretches in any_run(true),
    ) {
        let seen = drive(setup, &stretches)?;
        for pair in seen.windows(2) {
            let [before, now] = pair else { unreachable!() };
            if now.on.is_some() && before.enabled {
                prop_assert!(now.cap <= before.cap, "{before:?} then {now:?}");
            }
        }
    }

    /// S2.
    #[test]
    fn property_s2_the_signal_lowers_to_6_a_after_its_delay(
        setup in setup(),
        stretches in any_run(false),
    ) {
        let delay_ms = u64::from(setup.delay_s) * 1_000;
        let seen = drive(setup, &stretches)?;
        for turns in signals(&seen) {
            let start = starts_at(turns, delay_ms);
            for t in turns.iter().filter(|t| t.at >= start + delay_ms) {
                prop_assert!(t.cap <= 6_000, "{t:?}, start {start}");
            }
            // The bound without any word about readings.
            for t in turns.iter().filter(|t| t.at >= turns[0].on.unwrap() + 2 * delay_ms) {
                prop_assert!(t.cap <= 6_000, "{t:?}");
            }
        }
    }

    /// S3: the pause when a needed input is not live from the second delay on, and none that the
    /// readings or the fallback do not explain: the twin is under 6 A too in the turn of the fall.
    #[test]
    fn property_s3_the_signal_pauses_only_without_live_readings(
        setup in setup(),
        stretches in any_run(false),
    ) {
        let delay_ms = u64::from(setup.delay_s) * 1_000;
        let seen = drive(setup, &stretches)?;
        let mut may_pause = vec![false; seen.len()];
        for turns in signals(&seen) {
            let second = starts_at(turns, delay_ms) + 2 * delay_ms;
            let Some(gap) = turns.iter().find(|t| t.at >= second && !t.live) else {
                continue;
            };
            for t in turns.iter().filter(|t| t.at >= gap.at) {
                prop_assert_eq!(t.cap, 0, "{:?}", t);
                may_pause[seen.partition_point(|s| s.at < t.at)] = true;
            }
        }
        for (i, pair) in seen.windows(2).enumerate() {
            let [before, now] = pair else { unreachable!() };
            if now.cap < 6_000 && before.cap >= 6_000 {
                prop_assert!(now.twin < 6_000 || may_pause[i + 1], "{before:?} then {now:?}");
            }
        }
    }

    /// S4.
    #[test]
    fn property_s4_the_cap_is_never_above_the_one_without_the_signal(
        setup in setup(),
        stretches in any_run(true),
    ) {
        for t in drive(setup, &stretches)? {
            prop_assert!(t.cap <= t.twin, "{t:?}");
        }
    }

    /// S5: a signal that is never on changes nothing, its reason included.
    #[test]
    fn property_s5_a_signal_that_is_never_on_changes_nothing(
        setup in setup(),
        mut stretches in any_run(true),
    ) {
        for s in &mut stretches {
            if matches!(s.say, Some(Say::On)) {
                s.say = Some(Say::RetainedOn);
            }
        }
        for t in drive(setup, &stretches)? {
            prop_assert_eq!(t.cap, t.twin, "{:?}", t);
        }
    }

    /// S9, with readings that always leave room, so that nothing but the signal and the fallback
    /// `stop` pauses.
    #[test]
    fn property_s9_the_pause_lasts_one_filter_time_after_the_signal(
        setup in setup(),
        stretches in proptest::collection::vec(stretch(0..2_000, false), 1..20),
    ) {
        let delay_ms = u64::from(setup.delay_s) * 1_000;
        let filter_ms = u64::from(setup.rise_filter_s.max(7)) * 1_000;
        let seen = drive(setup, &stretches)?;
        // The first turn after each signal that paused; the latest one rules.
        let mut ends: Vec<u64> = Vec::new();
        for turns in signals(&seen) {
            let received = turns[0].on.unwrap();
            // The wait ends with a turn that finds the signal off.
            let turn_before = turns[0].at - setup.turn_ms;
            let returns = ends.iter().any(|end| turn_before < end + filter_ms);
            let from = starts_at(turns, delay_ms) + if returns { delay_ms } else { 2 * delay_ms };
            prop_assert!(!returns || starts_at(turns, delay_ms) == received);
            if returns {
                prop_assert!(turns.iter().all(|t| t.cap == 0), "back during the wait");
            }
            if turns.iter().any(|t| t.at >= from && !t.live) {
                let last = turns.last().unwrap().at;
                ends.extend(seen.iter().find(|t| t.at > last).map(|t| t.at));
            }
        }
        for t in seen.iter().filter(|t| t.on.is_none()) {
            let since = ends.iter().filter(|end| **end <= t.at).max().map(|end| t.at - end);
            match since {
                Some(ms) if ms < filter_ms => prop_assert_eq!(t.cap, 0, "{:?}", t),
                _ if !t.live && !t.min => prop_assert_eq!(t.cap, 0, "{:?}", t),
                Some(ms) if ms < filter_ms + filter_ms.max(40_000) => {
                    prop_assert_eq!(t.cap, 6_000, "{:?}", t)
                }
                _ => prop_assert!(t.cap >= 6_000, "{t:?}"),
            }
        }
    }
}

/// One charge at 32 A in a house that goes from one constant load to another as the signal comes on
/// for good. Whether it ends paused.
#[derive(Clone, Copy, Debug)]
struct Loop {
    before_w: i64,
    house_w: i64,
    delay_s: u8,
    report_ms: u64,
    lag_ms: u64,
    /// From 32 A to 6 A.
    slows_ms: u64,
}

impl Loop {
    fn ends_paused(self, phase_ms: u64) -> bool {
        const TURN_MS: u64 = 250;
        let mut u = Unit::charging(
            Settings {
                refresh_delay_s: 90,
                ..limits(SUPPLY_W as u32, 0)
            },
            32_000,
        );
        u.overrun_delay_s = self.delay_s;
        let (from, mut ev_ma, mut paused) = (u.now + 120_000, 32_000i64, false);
        let mut in_flight = std::collections::VecDeque::new();
        // Two reports, the second delay and a gap of the longest report are over by then.
        while u.now < from + 240_000 {
            let house_w = if u.now < from {
                self.before_w
            } else {
                self.house_w
            };
            if (u.now + phase_ms).is_multiple_of(self.report_ms) {
                let value = house_w * 1_000 + ev_ma * 230;
                in_flight.push_back((u.now + self.lag_ms, value as i32));
            }
            while let Some((_, value)) = in_flight.pop_front_if(|(at, _)| *at <= u.now) {
                u.cells[GridPower.index()] = Some(RawReading::live(Ok(value), u.now));
            }
            if u.now == from {
                u.signal(true);
            }
            if u.now.is_multiple_of(1_000) {
                u.meter_ma = Some(ev_ma as i32);
                u.hear();
            }
            u.turn();
            u.commanded_ma = match u.cap().unwrap().min(32_000) / 1_000 {
                amps @ 6.. => amps * 1_000,
                _ => 0,
            };
            if u.now >= from {
                paused |= u.commanded_ma == 0;
            }
            let step = (26_000 * TURN_MS / self.slows_ms) as i64;
            let told = i64::from(u.commanded_ma);
            ev_ma = if told == 0 {
                0
            } else {
                (ev_ma - step).max(told)
            };
            u.now += TURN_MS;
        }
        assert_eq!(
            paused,
            u.commanded_ma == 0,
            "a pause under the signal lasts"
        );
        paused
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// S10, and which of the two it is: a pause when the house leaves less than 6 A.
    #[test]
    fn property_s10_the_phase_of_the_meter_does_not_change_the_outcome(
        // The charge starts within the limit.
        before_w in 0i64..=1_600,
        house_w in prop_oneof![0i64..=10_000, 7_000i64..=8_500],
        delay_s in 10u8..=60,
        report_s in 1u64..=60,
        lag in 0u64..=28,
        share in 0u64..=28,
        phases in proptest::collection::vec(0u64..240, 4),
    ) {
        // Together 7 s at most, in quarters of a second.
        let slows = share.min(28 - lag).max(1);
        let the = Loop {
            before_w,
            house_w,
            delay_s,
            report_ms: report_s * 1_000,
            lag_ms: lag * 250,
            slows_ms: slows * 250,
        };
        // 6 A take 1,380 W.
        let want = house_w + 1_380 > i64::from(SUPPLY_W);
        for phase in phases {
            prop_assert_eq!(the.ends_paused(phase * 250), want, "phase {}", phase);
        }
    }
}
