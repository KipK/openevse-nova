//! The solar cap: the law, falls, rises and starts (change `m2-solar-divert`, task 3.2; spec
//! `solar-divert`), and INV1 to INV5 on random readings.
mod solar_support;

use evse_core::solar::{Battery, Charge, Reference, Settings, State};
use proptest::prelude::*;
use solar_support::{
    accepted, battery, grid, solar_power, BatteryPower, GridPower, SolarPower, Unit, STEP_MS,
};

const HOUR_MS: u64 = 3_600_000;

/// The start that steady readings give, `None` without one after ten minutes. The readings do not
/// change with the charge: only the current of the start is looked at.
fn start_with(
    settings: Settings,
    phases: u8,
    readings: &[(evse_core::measurement::Quantity, i32)],
) -> Option<u32> {
    let mut u = Unit::new(settings);
    u.phases = phases;
    while u.starts.is_empty() && u.now < 600_000 {
        u.feed(readings, 10_000, 10_000);
    }
    u.starts.first().map(|s| s.1)
}

// ---- the grid surplus ------------------------------------------------------------------------

#[test]
fn scenario_surplus_while_charging() {
    let mut u = Unit::charging(grid(), 8_000, 8_000, &[(GridPower, 0)]);
    u.feed(&[(GridPower, -690)], 10_000, 60_000);
    assert_eq!(u.cap(), 8_000);
    u.feed(&[(GridPower, -690)], 10_000, 20_000);
    assert_eq!(u.cap(), 11_000);
}

#[test]
fn scenario_surplus_too_small_on_three_phases() {
    assert_eq!(start_with(grid(), 3, &[(GridPower, -3_000)]), None);
    assert_eq!(start_with(grid(), 3, &[(GridPower, -4_140)]), Some(6_000));
}

#[test]
fn scenario_cloud() {
    let mut u = Unit::charging(grid(), 16_000, 16_000, &[(GridPower, 0)]);
    u.live(GridPower, 1_150);
    assert_eq!(u.cap(), 11_000);
}

#[test]
fn scenario_reading_held_for_30_s() {
    let mut u = Unit::charging(grid(), 16_000, 16_000, &[(GridPower, 0)]);
    for (w, cap_ma) in [(690, 13_000), (460, 11_000), (230, 10_000)] {
        u.live(GridPower, w);
        assert_eq!(u.cap(), cap_ma);
        u.meter_ma = Some(cap_ma as i32);
        for s in 0..29 {
            // Voltage and the other quantities, none of them needed.
            u.voltage_mv = 225_000 + 500 * (s % 20);
            u.put(BatteryPower, s as i32 * 100);
            u.put(SolarPower, 5_000);
            u.run_with(1_000, |u| assert_eq!(u.cap(), cap_ma));
        }
        u.voltage_mv = 230_000;
        u.run(1_000);
    }
}

/// The vehicle takes 10 s to go from 16 to 11 A.
#[test]
fn scenario_slow_vehicle() {
    let mut u = Unit::charging(grid(), 16_000, 16_000, &[(GridPower, 0)]);
    // 5 A too much at 16 A.
    for s in 0..60 {
        let ev_ma = (16_000 - 500 * s).max(11_000);
        u.meter_ma = Some(ev_ma);
        u.live(GridPower, (ev_ma - 11_000) * 230 / 1_000);
        u.run_with(1_000, |u| assert_eq!(u.cap(), 11_000, "after {s} s"));
    }
}

/// A controller that measures 10 % too much, at a constant import: seen for 15 s after a fall as a
/// vehicle that follows slowly, no longer.
#[test]
fn a_current_read_too_high_delays_a_fall_by_15_s_at_most() {
    let mut u = Unit::charging(grid(), 16_000, 17_600, &[(GridPower, 0)]);
    u.live(GridPower, 230);
    assert_eq!(u.cap(), 15_000);
    let fell = u.now;
    while u.cap() == 15_000 {
        u.meter_ma = Some(16_500);
        u.run(1_000);
        u.live(GridPower, 230);
        assert!(u.now <= fell + 15_000);
    }
    assert_eq!((u.now - fell, u.cap()), (15_000, 14_000));
}

// ---- accepted grid power ---------------------------------------------------------------------

#[test]
fn scenario_gap_filled() {
    let settings = accepted(700, grid());
    assert_eq!(start_with(settings, 1, &[(GridPower, -900)]), Some(6_000));
}

#[test]
fn scenario_more_sun_than_the_minimum() {
    let settings = accepted(700, grid());
    assert_eq!(start_with(settings, 1, &[(GridPower, -2_070)]), Some(9_000));
}

#[test]
fn scenario_import_above_6_a() {
    let mut u = Unit::charging(accepted(700, grid()), 10_000, 10_000, &[(GridPower, 0)]);
    u.live(GridPower, 500);
    assert_eq!(u.cap(), 7_000);
    assert_eq!(u.state(), State::Following);
}

#[test]
fn scenario_import_accepted_at_6_a() {
    let mut u = Unit::charging(accepted(700, grid()), 6_000, 6_000, &[(GridPower, 500)]);
    for _ in 0..360 {
        u.feed(&[(GridPower, 500)], 10_000, 10_000);
        assert_eq!((u.cap(), u.state()), (6_000, State::Following));
    }
}

#[test]
fn scenario_solar_power_for_the_car() {
    let settings = accepted(500, solar_power());
    assert_eq!(start_with(settings, 1, &[(SolarPower, 1_000)]), Some(6_000));
}

#[test]
fn scenario_not_enough_together() {
    let settings = accepted(300, grid());
    assert_eq!(start_with(settings, 1, &[(GridPower, -900)]), None);
}

// ---- enough sun ------------------------------------------------------------------------------

/// The house exports 1,500 W without the car, which takes what it is told.
#[test]
fn scenario_current_measured_too_low() {
    let mut u = Unit::new(grid());
    while u.now < 3 * HOUR_MS {
        let ev_ma = if u.charge == Charge::Running {
            6_000
        } else {
            0
        };
        u.meter_ma = Some(ev_ma * 9 / 10);
        u.feed(&[(GridPower, ev_ma * 230 / 1_000 - 1_500)], 10_000, 10_000);
    }
    assert_eq!(u.started_once_at(), 6_000);
    assert_eq!((u.cap(), u.state()), (6_000, State::Following));
}

#[test]
fn scenario_no_vehicle_drawing() {
    let mut u = Unit::charging(grid(), 6_000, 0, &[(GridPower, -1_500)]);
    // Nothing is bought: doubtful for 15 s, and the hold counts from the first reading.
    u.live(GridPower, -800);
    u.feed(&[(GridPower, -800)], 10_000, 14_750);
    assert_eq!((u.cap(), u.state()), (6_000, State::Following));
    assert_eq!(u.hold_left_ms(), None);
    u.run(250);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
    assert_eq!(u.hold_left_ms(), Some(285_000));
    u.feed(&[(GridPower, -800)], 10_000, 284_750);
    assert_eq!(u.cap(), 6_000);
    u.run(250);
    assert_eq!((u.cap(), u.state()), (0, State::Waiting));
}

/// Settings saved again and again do not prolong a doubt.
#[test]
fn a_changed_setting_does_not_restart_a_doubt() {
    let mut u = Unit::charging(grid(), 6_000, 0, &[(GridPower, -1_500)]);
    for accepted_w in [0, 1, 2] {
        u.settings.accepted_w = accepted_w;
        u.live(GridPower, -800);
        assert_eq!(u.hold_left_ms(), None);
        u.run(5_000);
    }
    assert_eq!(u.hold_left_ms(), Some(285_000));
}

#[test]
fn scenario_charge_finished() {
    let mut u = Unit::charging(grid(), 6_000, 0, &[(GridPower, -1_600)]);
    let mut below = None;
    for w in (-1_600..=200).step_by(20) {
        u.live(GridPower, w);
        if w > -1_380 {
            below.get_or_insert(u.now);
        }
        u.run_with(10_000, |u| {
            let over = below.is_some_and(|at| u.now >= at + 300_000);
            assert_eq!(u.cap() == 0, over, "at {}", u.now);
        });
    }
    assert_eq!(u.cap(), 0);
}

#[test]
fn scenario_solar_power_for_the_car_under_6_a() {
    let mut u = Unit::charging(solar_power(), 6_000, 6_000, &[(SolarPower, 1_400)]);
    u.put(GridPower, -3_000);
    u.live(SolarPower, 1_300);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
}

/// While `$GG` is silent, the last current known proves nothing about the grid.
#[test]
fn a_silent_current_does_not_prove_that_nothing_is_bought() {
    for silent in [false, true] {
        let mut u = Unit::charging(accepted(700, grid()), 6_000, 6_000, &[(GridPower, 0)]);
        u.meter_ma = Some(3_000);
        u.run(10_000);
        if silent {
            u.meter_ma = None;
            u.run(5_000);
        }
        // 3,000 mA and nothing bought: a target of 3 A, 6 A with the accepted power.
        u.settings.accepted_w = 0;
        u.feed(&[(GridPower, 0)], 1_000, 14_750);
        assert_eq!((u.cap(), u.state()), (6_000, State::Following));
        u.run(250);
        let state = if silent {
            State::Holding
        } else {
            State::Following
        };
        assert_eq!((u.cap(), u.state()), (6_000, state));
    }
}

// ---- home battery ----------------------------------------------------------------------------

/// What each battery setting takes for "nothing is bought", so for a doubtful reading: a car that
/// draws nothing, at 6 A, without enough sun.
#[test]
fn scenario_battery_feeding_the_car_leaves_no_doubt() {
    use Battery::{BatteryFirst, CarFirst, None as NoBattery};
    let sunny = [(GridPower, -1_600), (BatteryPower, 0)];
    let state = |settings, grid_w, battery_w: Option<i32>| {
        let mut u = Unit::charging(settings, 6_000, 0, &sunny);
        if let Some(w) = battery_w {
            u.put(BatteryPower, w);
        }
        u.live(GridPower, grid_w);
        assert_eq!(u.cap(), 6_000);
        u.state()
    };
    let cases = [
        // The battery is not in the law: only the grid counts.
        (battery(NoBattery), -10, 500, State::Following),
        (battery(NoBattery), 10, 0, State::Holding),
        // Its charge is for the car, its discharge counts like a purchase.
        (battery(CarFirst), 300, -310, State::Following),
        (battery(CarFirst), -300, 290, State::Following),
        (battery(CarFirst), -300, 310, State::Holding),
        // Up to the power accepted.
        (accepted(200, battery(CarFirst)), 0, 200, State::Following),
        (accepted(200, battery(CarFirst)), 0, 210, State::Holding),
        // Its discharge counts, and the 200 W that it takes first must be there.
        (battery(BatteryFirst), -200, 0, State::Following),
        (battery(BatteryFirst), -200, -500, State::Following),
        (battery(BatteryFirst), -200, 10, State::Holding),
        (battery(BatteryFirst), -190, 0, State::Holding),
        (
            accepted(500, battery(BatteryFirst)),
            -190,
            0,
            State::Holding,
        ),
    ];
    for (settings, grid_w, battery_w, expected) in cases {
        assert_eq!(
            state(settings, grid_w, Some(battery_w)),
            expected,
            "{settings:?}: grid {grid_w} W, battery {battery_w} W"
        );
    }
}

/// Battery first without a battery topic: only the 200 W sent to the grid tell that the battery
/// does not feed the car.
#[test]
fn battery_first_without_its_power_doubts_only_an_export() {
    for (grid_w, expected) in [(-200, State::Following), (-190, State::Holding)] {
        let mut u = Unit::new(battery(Battery::BatteryFirst));
        u.configured = 1 << GridPower.index();
        while u.charge != Charge::Running {
            u.feed(&[(GridPower, -1_600)], 10_000, 10_000);
        }
        u.live(GridPower, grid_w);
        assert_eq!((u.cap(), u.state()), (6_000, expected), "{grid_w} W");
    }
}

/// A battery power that is needed and missing or too old: the hold, at once.
#[test]
fn scenario_battery_power_lost_in_a_doubt() {
    for setting in [Battery::CarFirst, Battery::BatteryFirst] {
        let charging = || {
            let sunny = [(GridPower, -1_600), (BatteryPower, 0)];
            let mut u = Unit::charging(battery(setting), 6_000, 0, &sunny);
            u.put(BatteryPower, 0);
            u.live(GridPower, -500);
            assert_eq!(u.hold_left_ms(), None);
            u
        };
        let mut u = charging();
        u.run(5_000);
        u.error(BatteryPower);
        assert_eq!((u.cap(), u.hold_left_ms()), (6_000, Some(295_000)));

        // Too old, 2 s into a doubt.
        let mut u = charging();
        u.feed(&[(GridPower, -1_600)], 8_000, 88_000);
        u.live(GridPower, -500);
        u.run(2_000);
        assert_eq!(u.hold_left_ms(), None, "{setting:?}");
        u.run(1_000);
        assert_eq!(u.hold_left_ms(), Some(297_000));
    }
}

#[test]
fn scenario_battery_taking_the_surplus() {
    let readings = [(GridPower, 0), (BatteryPower, -2_500)];
    assert_eq!(
        start_with(battery(Battery::CarFirst), 1, &readings),
        Some(10_000)
    );
}

#[test]
fn scenario_battery_supplying_the_car_with_car_first() {
    let still = [(GridPower, 0), (BatteryPower, 0)];
    let mut u = Unit::charging(battery(Battery::CarFirst), 10_000, 10_000, &still);
    u.put(GridPower, 0);
    u.live(BatteryPower, 1_150);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
}

#[test]
fn scenario_battery_power_missing() {
    use evse_core::shedding::shedder::Reason;
    use evse_core::solar::Reason::Input;
    let mut u = Unit::new(battery(Battery::CarFirst));
    u.configured = 1 << GridPower.index();
    u.feed(&[(GridPower, -5_000)], 10_000, 200_000);
    assert_eq!(u.cap(), 0);
    assert_eq!(u.state(), State::NoData(Input(Reason::InputMissing)));
    // Nothing at all is configured.
    u.configured = 0;
    u.turn();
    assert_eq!(u.state(), State::NoData(Input(Reason::NoSource)));
}

#[test]
fn scenario_battery_still_charging() {
    let mut u = Unit::new(battery(Battery::BatteryFirst));
    u.configured = 1 << GridPower.index();
    for i in 0..360 {
        u.feed(&[(GridPower, (i * 37) % 201 - 100)], 10_000, 10_000);
        assert_eq!(u.cap(), 0);
    }
}

#[test]
fn scenario_battery_full() {
    let mut u = Unit::new(battery(Battery::BatteryFirst));
    u.configured = 1 << GridPower.index();
    u.feed(&[(GridPower, -2_000)], 10_000, 130_000);
    assert_eq!(u.started_once_at(), 7_000);
}

/// A battery with room keeps the grid at 0 W by taking less, so only the aim lowers the car.
#[test]
fn scenario_car_charging_when_the_battery_wants_power() {
    let mut u = Unit::charging(
        battery(Battery::BatteryFirst),
        16_000,
        16_000,
        &[(GridPower, -200), (BatteryPower, 0)],
    );
    u.configured = 1 << GridPower.index();
    let from = u.now;
    let mut at_6_a = None;
    while u.cap() > 0 {
        let before = u.cap();
        u.live(GridPower, 0);
        assert!(u.cap() < before || before == 6_000);
        if u.cap() == 6_000 {
            at_6_a.get_or_insert(u.now);
        }
        // The vehicle follows within a few seconds.
        u.run(5_000);
        u.meter_ma = Some(u.cap() as i32);
        u.run(25_000);
        assert!(u.now < from + 900_000, "never pauses");
    }
    let at_6_a = at_6_a.unwrap();
    assert!(at_6_a - from <= 360_000, "{} s", (at_6_a - from) / 1_000);
    assert!(u.now >= at_6_a + 300_000);
}

#[test]
fn scenario_accepted_grid_power_is_not_used() {
    let settings = accepted(1_000, battery(Battery::BatteryFirst));
    let export = |w: i32| start_with(settings, 1, &[(GridPower, -w), (BatteryPower, 0)]);
    assert_eq!(export(1_579), None);
    assert_eq!(export(1_580), Some(6_000));
}

#[test]
fn scenario_no_battery_power() {
    let mut u = Unit::new(battery(Battery::BatteryFirst));
    u.configured = 1 << GridPower.index();
    u.feed(&[(GridPower, 0)], 10_000, 20_000);
    assert_eq!(u.state(), State::Waiting);
}

#[test]
fn scenario_battery_emptying_into_the_grid() {
    let readings = [(GridPower, -3_000), (BatteryPower, 3_300)];
    assert_eq!(
        start_with(battery(Battery::BatteryFirst), 1, &readings),
        None
    );
    // A battery that charges is not a surplus with battery first.
    let readings = [(GridPower, 0), (BatteryPower, -3_300)];
    assert_eq!(
        start_with(battery(Battery::BatteryFirst), 1, &readings),
        None
    );
}

#[test]
fn scenario_battery_supplying_the_car_with_battery_first() {
    let still = [(GridPower, -200), (BatteryPower, 0)];
    let mut u = Unit::charging(battery(Battery::BatteryFirst), 16_000, 16_000, &still);
    u.put(GridPower, 0);
    u.live(BatteryPower, 2_500);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
}

// ---- the solar power for the car -------------------------------------------------------------

#[test]
fn scenario_steady_power() {
    assert_eq!(
        start_with(solar_power(), 1, &[(SolarPower, 3_000)]),
        Some(13_000)
    );
}

#[test]
fn scenario_less_power() {
    let mut u = Unit::charging(solar_power(), 13_000, 5_000, &[(SolarPower, 3_000)]);
    u.live(SolarPower, 2_000);
    assert_eq!(u.cap(), 8_000);
}

/// The car's own current is no part of this reference, after a fall neither.
#[test]
fn a_second_fall_ignores_what_the_car_draws() {
    let mut u = Unit::charging(solar_power(), 13_000, 13_000, &[(SolarPower, 3_000)]);
    u.live(SolarPower, 2_000);
    u.run(5_000);
    u.live(SolarPower, 1_610);
    assert_eq!(u.cap(), 7_000);
}

#[test]
fn scenario_nothing_for_the_car() {
    let mut u = Unit::charging(solar_power(), 13_000, 13_000, &[(SolarPower, 3_000)]);
    u.live(SolarPower, -900);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
    u.feed(&[(SolarPower, -900)], 10_000, 300_000);
    assert_eq!(u.cap(), 0);
    // As 0 W: the accepted power alone gives the 6 A.
    let settings = accepted(1_380, solar_power());
    assert_eq!(start_with(settings, 1, &[(SolarPower, -900)]), Some(6_000));
}

#[test]
fn scenario_value_above_what_the_meters_show() {
    let readings = [(SolarPower, 4_000), (GridPower, 0)];
    assert_eq!(start_with(solar_power(), 1, &readings), Some(17_000));
}

#[test]
fn scenario_battery_first_stored() {
    let settings = Settings {
        reference: Reference::SolarPower,
        ..accepted(200, battery(Battery::BatteryFirst))
    };
    // Neither the reserve nor the battery power counts.
    let readings = [(SolarPower, 3_000), (BatteryPower, 3_000), (GridPower, 0)];
    assert_eq!(start_with(settings, 1, &readings), Some(13_000));
    let grid = Settings {
        reference: Reference::Grid,
        ..settings
    };
    assert_eq!(
        start_with(grid, 1, &[(GridPower, -1_500), (BatteryPower, 0)]),
        None
    );
}

#[test]
fn scenario_short_peak() {
    let mut u = Unit::new(solar_power());
    u.feed(&[(SolarPower, 0)], 10_000, 20_000);
    u.feed(&[(SolarPower, 3_000)], 10_000, 40_000);
    u.feed(&[(SolarPower, 500)], 10_000, 200_000);
    assert!(u.starts.is_empty());
}

#[test]
fn scenario_home_automation_stops() {
    use evse_core::shedding::shedder::Reason;
    use evse_core::solar::Reason::Input;
    let mut u = Unit::charging(solar_power(), 13_000, 13_000, &[(SolarPower, 3_000)]);
    u.run(80_000);
    assert_eq!(u.cap(), 13_000);
    u.run(250);
    assert_eq!(
        (u.cap(), u.state()),
        (6_000, State::NoData(Input(Reason::InputStale)))
    );
    u.run(299_750);
    assert_eq!(u.cap(), 6_000);
    u.run(250);
    assert_eq!(u.cap(), 0);
}

// ---- one reference ---------------------------------------------------------------------------

#[test]
fn scenario_both_topics_received() {
    let caps = |other: bool| {
        let mut u = Unit::new(grid());
        let mut caps = Vec::new();
        for i in 0..40 {
            let w = [-2_500, -3_000, -1_500, -4_000][i / 10];
            u.live(GridPower, w);
            let at_reading = u.cap();
            for s in 0..30 {
                if other {
                    u.put(SolarPower, 500 * (s % 7));
                }
                u.run_with(1_000, |u| assert_eq!(u.cap(), at_reading));
            }
            caps.push(at_reading);
        }
        caps
    };
    let alone = caps(false);
    assert!(alone.contains(&0) && alone.iter().any(|&ma| ma > 10_000));
    assert_eq!(alone, caps(true));
}

#[test]
fn scenario_grid_feed_stops_the_other_goes_on() {
    use evse_core::shedding::shedder::Reason;
    use evse_core::solar::Reason::Input;
    let mut u = Unit::new(grid());
    u.feed(&[(GridPower, -500), (SolarPower, 5_000)], 10_000, 30_000);
    u.feed(&[(SolarPower, 5_000)], 10_000, 200_000);
    assert_eq!(
        (u.cap(), u.state()),
        (0, State::NoData(Input(Reason::InputStale)))
    );
    assert!(u.starts.is_empty());
}

// ---- starts and rises ------------------------------------------------------------------------

#[test]
fn scenario_short_sunny_spell() {
    let mut u = Unit::new(grid());
    u.feed(&[(GridPower, 200)], 10_000, 20_000);
    u.feed(&[(GridPower, -2_300)], 10_000, 40_000);
    u.feed(&[(GridPower, 200)], 10_000, 200_000);
    assert!(u.starts.is_empty());
}

#[test]
fn scenario_steady_sun() {
    // Whenever the sun comes within a bucket of the window.
    for phase in (0..5_000).step_by(500) {
        let mut u = Unit::new(grid());
        u.run(phase);
        u.feed(&[(GridPower, 200)], 10_000, 20_000);
        let from = u.now;
        u.feed(&[(GridPower, -2_300)], 10_000, 120_000);
        assert_eq!(u.started_once_at(), 10_000);
        let after = u.starts[0].0 - from;
        assert!((60_000..=120_000).contains(&after), "{after} ms");
    }
}

#[test]
fn scenario_one_low_reading() {
    let mut u = Unit::charging(grid(), 8_000, 8_000, &[(GridPower, 0)]);
    let from = u.now;
    // 12 A allowed; the reading at 30 s allows 8 A.
    while u.cap() == 8_000 {
        let w = if u.now == from + 30_000 { 0 } else { -920 };
        u.live(GridPower, w);
        if u.now <= from + 90_000 {
            assert_eq!(u.cap(), 8_000, "after {} ms", u.now - from);
        }
        u.run(10_000);
        assert!(u.now <= from + 110_000);
    }
    assert_eq!(u.cap(), 12_000);
}

/// The sun falls while the charge waits for its dwell: it starts at what is left.
#[test]
fn a_waiting_charge_starts_at_the_lowest_target_not_the_first() {
    let mut u = Unit::new(grid());
    while u.cap() == 0 {
        u.feed(&[(GridPower, -3_680)], 10_000, 10_000);
    }
    assert_eq!(u.cap(), 16_000);
    u.feed(&[(GridPower, -1_840)], 10_000, 60_000);
    assert_eq!(u.started_once_at(), 8_000);
}

// ---- INV1 to INV5 ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Feed {
    Value(i32),
    Bad,
    Silence,
}

/// A house, its sun and its meters, in steps of one period of the grid meter.
#[derive(Clone, Debug)]
struct Day {
    settings: Settings,
    phases: u8,
    voltage_mv: u32,
    delay_s: u16,
    period_ms: u64,
    /// The battery has its own topic: how often, and the first time.
    battery_ms: u64,
    shift_ms: u64,
    /// mA per second.
    ramp: i32,
    ev_max_ma: i32,
    gg_permille: i32,
    /// Surplus without the car, for so many periods.
    surplus: Vec<(Feed, u8)>,
    battery: Vec<Feed>,
}

fn feed(range: std::ops::Range<i32>) -> impl Strategy<Value = Feed> {
    prop_oneof![
        12 => range.prop_map(Feed::Value),
        1 => Just(Feed::Bad),
        1 => Just(Feed::Silence),
    ]
}

fn settings() -> impl Strategy<Value = Settings> {
    (
        any::<bool>(),
        prop_oneof![Just(0u32), 0u32..3_000],
        prop_oneof![Just(0u16), 1u16..60, 60u16..400],
        prop_oneof![
            Just(Battery::None),
            Just(Battery::BatteryFirst),
            Just(Battery::CarFirst)
        ],
    )
        .prop_map(|(by_grid, accepted_w, hold_s, battery)| Settings {
            enabled: true,
            reference: if by_grid {
                Reference::Grid
            } else {
                Reference::SolarPower
            },
            accepted_w,
            hold_s,
            battery,
        })
}

fn period_ms() -> impl Strategy<Value = u64> {
    prop_oneof![
        Just(1_000u64),
        Just(10_000),
        (1u64..120).prop_map(|s| s * 1_000)
    ]
}

prop_compose! {
    fn day()(
        settings in settings(),
        three in proptest::bool::weighted(0.2),
        voltage_mv in 210_000u32..250_000,
        delay_s in prop_oneof![Just(90u16), 10u16..600],
        period_ms in period_ms(),
        battery_ms in period_ms(),
        shift in 0u64..1_000,
        ramp in 200i32..10_000,
        ev_max_ma in prop_oneof![2 => Just(32_000i32), 1 => 0i32..32_000],
        gg_permille in 900i32..1_100,
        surplus in prop::collection::vec((feed(-3_000..7_000), 1u8..20), 5..25),
        battery in prop::collection::vec(feed(-1_500..1_500), 1..20),
    ) -> Day {
        Day {
            settings, phases: if three { 3 } else { 1 }, voltage_mv, delay_s, period_ms, battery_ms,
            shift_ms: battery_ms * shift / 1_000, ramp, ev_max_ma, gg_permille, surplus, battery,
        }
    }
}

/// What the oracle keeps of one turn: how the readings then allowed the charge, computed apart
/// from the code under test.
#[derive(Clone, Copy, Debug)]
struct Seen {
    at: u64,
    /// With the lowest current; `None`: a needed input was not live.
    low_ma: Option<i64>,
}

fn floor_amps(ma: i64) -> i64 {
    ma.div_euclid(1_000) * 1_000
}

/// D1 written again in W and mA, from the newest readings the shedder holds.
struct Allowed {
    low_ma: i64,
    high_ma: i64,
    /// `G' > aim`; always with the other reference.
    falls: bool,
}

fn allowed(u: &Unit, mv: u32) -> Option<Allowed> {
    use evse_core::shedding::inputs::InputStatus::{Live, Missing};
    let s = u.settings;
    let (inputs, _) = u.shed.measured();
    let per_amp_mw = i64::from(mv) * i64::from(u.phases);
    let ma = |mw: i64| (mw * 1_000).div_euclid(per_amp_mw);
    let accepted_mw = i64::from(s.accepted_w) * 1_000;
    if s.reference == Reference::SolarPower {
        let r = inputs
            .solar()
            .newest()
            .filter(|_| inputs.solar().status() == Live)?;
        let mw = i64::from(r.value_milli).max(0);
        let t = ma(mw).max(ma(mw + accepted_mw).min(6_000));
        return Some(Allowed {
            low_ma: t,
            high_ma: t,
            falls: true,
        });
    }
    let g = inputs
        .power()
        .newest()
        .filter(|_| inputs.power().status() == Live)?;
    let battery = inputs.battery();
    let d = match (s.battery, battery.status()) {
        (Battery::None, _) | (Battery::BatteryFirst, Missing) => 0,
        (_, Live) => i64::from(battery.newest()?.value_milli),
        _ => return None,
    };
    let (d, aim, accepted_mw) = match s.battery {
        Battery::BatteryFirst => (d.max(0), -200_000, 0),
        _ => (d, 0, accepted_mw),
    };
    let spare = aim - i64::from(g.value_milli) - d;
    let target = |ev: u32| {
        let alone = i64::from(ev) + ma(spare);
        alone
            .max((i64::from(ev) + ma(spare + accepted_mw)).min(6_000))
            .max(0)
    };
    Some(Allowed {
        low_ma: target(g.ev.low_ma),
        high_ma: target(g.ev.high_ma.max(u.heard.map_or(0, |o| o.value as u32))),
        falls: spare < 0,
    })
}

/// The needed inputs that have a new reading in this turn; `None`: not needed.
fn fresh(u: &Unit) -> [Option<bool>; 2] {
    let (inputs, _) = u.shed.measured();
    let battery = inputs.battery().is_fresh();
    match (u.settings.reference, u.settings.battery) {
        (Reference::SolarPower, _) => [Some(inputs.solar().is_fresh()), None],
        (Reference::Grid, Battery::None) => [Some(inputs.power().is_fresh()), None],
        (Reference::Grid, _) => [Some(inputs.power().is_fresh()), Some(battery)],
    }
}

fn tell(u: &mut Unit, q: evse_core::measurement::Quantity, feed: Feed) {
    match feed {
        Feed::Value(w) => u.put(q, w),
        Feed::Bad => {
            let bad = Err(evse_core::measurement::PayloadError::NotANumber);
            u.cells[q.index()] = Some(evse_core::measurement::RawReading::live(bad, u.now));
        }
        Feed::Silence => {}
    }
}

#[derive(Default)]
struct Reached {
    starts: usize,
    rises: usize,
    falls: usize,
}

fn run_day(day: &Day) -> Result<Reached, TestCaseError> {
    let mut u = Unit::new(day.settings);
    (u.phases, u.voltage_mv, u.delay_s) = (day.phases, day.voltage_mv, day.delay_s);
    let mut reached = Reached::default();
    let mut seen: Vec<Seen> = Vec::new();
    let mut ev_ma = 0i32;
    let mut battery = day.battery.iter().cycle();
    let mut next_battery = day.shift_ms;
    // Times of the last two readings of each needed input, the newest first.
    let mut readings = [[None; 2]; 2];
    let mut bad_since_0 = false;
    for &(surplus, periods) in &day.surplus {
        for _ in 0..periods.min((240_000 / day.period_ms + 1) as u8) {
            let grid = match surplus {
                Feed::Value(w) => {
                    let car_w = i64::from(ev_ma) * i64::from(day.voltage_mv) / 1_000_000;
                    Feed::Value((car_w * i64::from(day.phases)) as i32 - w)
                }
                other => other,
            };
            tell(&mut u, GridPower, grid);
            tell(&mut u, SolarPower, surplus);
            let end = u.now + day.period_ms;
            while u.now < end {
                if u.now >= next_battery {
                    next_battery = u.now + day.battery_ms;
                    tell(&mut u, BatteryPower, *battery.next().unwrap());
                }
                // The vehicle follows what it was asked.
                let wanted = if u.charge == Charge::Running {
                    (u.asked_ma as i32).min(day.ev_max_ma)
                } else {
                    0
                };
                let step = day.ramp * STEP_MS as i32 / 1_000;
                ev_ma = if wanted == 0 {
                    0
                } else {
                    ev_ma + (wanted - ev_ma).clamp(-step.max(1), step.max(1))
                };
                u.meter_ma = Some((i64::from(ev_ma) * i64::from(day.gg_permille) / 1_000) as i32);

                let (before, was) = (i64::from(u.cap()), u.charge);
                u.now += STEP_MS;
                if u.now.is_multiple_of(1_000) {
                    u.hear();
                }
                u.turn();
                let cap = i64::from(u.cap());
                let now = allowed(&u, day.voltage_mv);
                // One target per reading, at its turn, and what the vehicle's current makes of it
                // until the next one.
                let low_ma = now.as_ref().map(|a| a.low_ma);
                let new = fresh(&u);
                for (input, _) in new
                    .iter()
                    .enumerate()
                    .filter(|(_, new)| **new == Some(true))
                {
                    readings[input] = [Some(u.now), readings[input][0]];
                }
                let fresh = new.contains(&Some(true));
                if fresh || low_ma.is_none() || seen.last().is_none_or(|s| s.low_ma != low_ma) {
                    seen.push(Seen { at: u.now, low_ma });
                }
                prop_assert!(cap == 0 || cap >= 6_000 && cap % 1_000 == 0, "{} mA", cap);

                let from = u.now.saturating_sub(60_000);
                let last_minute = || seen.iter().rev().take_while(|s| s.at >= from);
                if cap > before {
                    // INV1 and INV4: every target of the last 60 s, and live throughout.
                    prop_assert!(fresh, "raised without a reading at {}", u.now);
                    // And since the reading before the newest of each needed input, however old.
                    let needed = readings.iter().zip(new).filter(|(_, new)| new.is_some());
                    let Some(proof) = needed.map(|(times, _)| times[1]).min().flatten() else {
                        return Err(TestCaseError::fail("raised without two readings of each"));
                    };
                    let proven = |s: &&Seen| s.at >= proof.min(from);
                    for s in seen.iter().rev().take_while(proven) {
                        let low_ma = s.low_ma.unwrap_or(-1);
                        prop_assert!(
                            low_ma >= cap,
                            "{cap} mA at {}, {low_ma} mA at {}",
                            u.now,
                            s.at
                        );
                    }
                    reached.rises += 1;
                    // INV5.
                    if before == 0 {
                        prop_assert!(seen[0].at <= from, "started after {} ms", u.now);
                        prop_assert!(!bad_since_0 || last_minute().all(|s| s.low_ma.is_some()));
                        reached.starts += 1;
                        bad_since_0 = false;
                    }
                }
                match &now {
                    None => {
                        // INV4.
                        prop_assert!(cap <= 6_000, "{cap} mA without a reading at {}", u.now);
                        prop_assert!(cap == 0 || was != Charge::None, "at {}", u.now);
                        bad_since_0 |= cap == 0;
                    }
                    Some(a) if fresh && a.falls && was != Charge::None => {
                        // INV2.
                        let bound = floor_amps(a.high_ma).max(6_000);
                        prop_assert!(cap <= bound, "{cap} mA above {bound} at {}", u.now);
                        reached.falls += usize::from(cap < before);
                    }
                    Some(_) if !fresh && cap < before => {
                        // INV3: only the end of the hold.
                        prop_assert!(
                            before == 6_000 && cap == 0,
                            "{before} to {cap} at {}",
                            u.now
                        );
                    }
                    Some(_) => {}
                }
            }
        }
    }
    Ok(reached)
}

/// INV1 to INV5. Longer by hand: `PROPTEST_CASES=20000`.
#[test]
fn property_the_cap_follows_the_readings() {
    let reached = std::cell::RefCell::new(Reached::default());
    let cases = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(300);
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        source_file: Some(file!()),
        ..ProptestConfig::with_cases(cases)
    });
    let result = runner.run(&day(), |day| {
        let r = run_day(&day)?;
        let mut sum = reached.borrow_mut();
        sum.starts += r.starts;
        sum.rises += r.rises;
        sum.falls += r.falls;
        Ok(())
    });
    if let Err(e) = result {
        panic!("{e}");
    }
    let r = reached.into_inner();
    eprintln!(
        "{} starts, {} rises, {} falls in {cases} days",
        r.starts, r.rises, r.falls
    );
    let least = cases as usize / 10;
    assert!(r.starts > least && r.rises > r.starts && r.falls > least);
}
