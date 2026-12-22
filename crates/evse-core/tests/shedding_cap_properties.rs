//! INV4, INV5, INV14 and the arithmetic of the cap (change `m2-load-shedding`, tasks 3.6 and
//! 3.8). The oracles keep the whole history and recompute every cap from it, in `i128` and
//! without buckets; they share no code with the shedder.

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
