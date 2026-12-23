//! The hold, missing readings and the entry into mode Solar, on the solar cap alone (change
//! `m2-solar-divert`, task 3.3; spec `solar-divert`). What needs the controller is in
//! `charger_solar.rs`.
mod solar_support;

use evse_core::constraints::CapState;
use evse_core::shedding::shedder::Reason;
use evse_core::solar::Reason::{Input, OptionOff};
use evse_core::solar::{Battery, Charge, Reference, Settings, State};
use solar_support::{
    accepted, battery, grid, solar_power, BatteryPower, GridPower, SolarPower, Unit,
};

const STALE: State = State::NoData(Input(Reason::InputStale));

/// Charging at 16 A, all the surplus used, a reading every 10 s.
fn at_16_a() -> Unit {
    Unit::charging(grid(), 16_000, 16_000, &[(GridPower, 0)])
}

/// Feeds the surplus that is left once the car draws its 6 A, until the cap is 0.
fn until_paused(u: &mut Unit, readings: &[(evse_core::measurement::Quantity, i32)]) -> u64 {
    let from = u.now;
    while u.cap() > 0 {
        assert_eq!(u.cap(), 6_000);
        u.feed(readings, 10_000, 1_000);
        assert!(u.now < from + 1_000_000, "never pauses");
    }
    u.now
}

#[test]
fn scenario_cloud_longer_than_the_hold() {
    let mut u = at_16_a();
    let from = u.now;
    u.live(GridPower, 3_680);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
    u.meter_ma = Some(6_000);
    let paused = until_paused(&mut u, &[(GridPower, 1_380)]);
    assert!(
        (299_000..=301_000).contains(&(paused - from)),
        "{}",
        paused - from
    );
    assert_eq!(u.state(), State::Waiting);
    assert_eq!(u.hold_left_ms(), None);
}

#[test]
fn scenario_sun_back_during_the_hold() {
    let mut u = at_16_a();
    u.live(GridPower, 3_680);
    u.meter_ma = Some(6_000);
    u.feed(&[(GridPower, 1_380)], 10_000, 100_000);
    // 9 A for a car at 6 A.
    let back = u.now;
    while u.cap() == 6_000 {
        u.feed(&[(GridPower, -690)], 10_000, 10_000);
        assert!(u.now <= back + 90_000);
    }
    assert!(u.now >= back + 60_000);
    assert_eq!((u.cap(), u.state()), (9_000, State::Following));
    u.meter_ma = Some(9_000);
    u.run_with(3_000, |u| assert_eq!(u.cap(), 9_000));
    u.feed(&[(GridPower, 0)], 10_000, 600_000);
    assert_eq!(u.cap(), 9_000);
}

#[test]
fn scenario_flicker() {
    let mut u = at_16_a();
    let from = u.now;
    u.meter_ma = Some(6_000);
    while u.cap() > 0 {
        u.feed(&[(GridPower, 1_380)], 10_000, 40_000);
        u.feed(&[(GridPower, -500)], 10_000, 20_000);
        assert!(u.cap() <= 6_000);
        assert!(u.now <= from + 360_000);
    }
    assert!(u.now >= from + 300_000);
    // Nor does it start again.
    for _ in 0..30 {
        u.feed(&[(GridPower, 200)], 10_000, 40_000);
        u.feed(&[(GridPower, -2_000)], 10_000, 20_000);
        assert_eq!(u.cap(), 0);
    }
}

#[test]
fn scenario_one_good_reading_of_a_slow_meter() {
    let mut u = Unit::new(grid());
    u.delay_s = 180;
    let car = |u: &Unit| {
        if u.charge == Charge::Running {
            1_380
        } else {
            0
        }
    };
    while u.charge != Charge::Running {
        u.feed(&[(GridPower, -4_000)], 75_000, 75_000);
    }
    u.meter_ma = Some(6_000);
    let w = car(&u);
    u.live(GridPower, w);
    let from = u.now;
    u.run(75_000);
    let mut sunny = true;
    let mut paused = None;
    while u.now < from + 1_200_000 {
        let w = car(&u) - if sunny { 4_000 } else { 0 };
        sunny = !sunny;
        u.live(GridPower, w);
        u.run_with(75_000, |u| {
            if u.cap() == 0 {
                paused.get_or_insert(u.now);
                u.meter_ma = Some(0);
            }
        });
    }
    let paused = paused.expect("never pauses");
    assert!(
        (299_000..=301_000).contains(&(paused - from)),
        "{}",
        paused - from
    );
    assert_eq!(u.starts.len(), 1);
}

#[test]
fn scenario_sun_for_a_short_part_of_every_hold() {
    let mut u = Unit::charging(grid(), 6_000, 6_000, &[(GridPower, 0)]);
    for _ in 0..20 {
        for (w, ms) in [(1_380 - 4_000, 80_000), (1_380, 220_000)] {
            for _ in 0..ms / 10_000 {
                u.put(GridPower, w);
                u.run_with(10_000, |u| assert!(u.cap() >= 6_000, "at {}", u.now));
            }
        }
    }
    assert!(u.starts.is_empty());
}

#[test]
fn scenario_no_hold() {
    let mut u = at_16_a();
    u.settings.hold_s = 0;
    u.live(GridPower, 3_680);
    assert_eq!((u.cap(), u.state()), (0, State::Waiting));
}

/// A cloud while the outcome of the start command is not read yet, with a hold of 0 s.
#[test]
fn a_start_in_progress_is_never_under_6_a() {
    let mut u = Unit::new(Settings {
        hold_s: 0,
        ..grid()
    });
    while u.cap() == 0 {
        u.feed(&[(GridPower, -2_300)], 10_000, 10_000);
    }
    u.acts = false;
    u.charge = Charge::Starting;
    u.asked_ma = 10_000;
    u.turn();
    assert_eq!(u.cap(), 10_000);
    u.live(GridPower, 300);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
    u.run_with(5_000, |u| assert_eq!(u.cap(), 6_000));
    u.charge = Charge::Running;
    u.turn();
    assert_eq!(u.cap(), 0);
}

#[test]
fn a_pause_of_another_cause_ends_the_hold() {
    let mut u = at_16_a();
    u.live(GridPower, 3_680);
    u.run(100_000);
    u.acts = false;
    u.asked_ma = 0;
    u.turn();
    assert_eq!((u.cap(), u.hold_left_ms()), (0, None));
    // The same without a hold: the next start needs its own 60 s.
    let mut u = at_16_a();
    u.acts = false;
    (u.asked_ma, u.charge) = (0, Charge::None);
    u.turn();
    assert_eq!(u.cap(), 0);
    let from = u.now;
    u.meter_ma = Some(0);
    while u.cap() == 0 {
        u.feed(&[(GridPower, -3_680)], 1_000, 1_000);
    }
    assert!(u.now >= from + 60_000);
}

/// The surplus is lost before the start command: nothing is held, and 60 s are needed again.
#[test]
fn a_waiting_charge_has_no_hold() {
    for lost in [Some(200), None] {
        let mut u = Unit::new(grid());
        while u.cap() == 0 {
            u.feed(&[(GridPower, -2_300)], 10_000, 10_000);
        }
        u.run(5_000);
        match lost {
            Some(w) => u.live(GridPower, w),
            None => u.error(GridPower),
        }
        assert_eq!((u.cap(), u.hold_left_ms()), (0, None));
        let from = u.now;
        u.run(5_000);
        while u.cap() == 0 {
            u.feed(&[(GridPower, -2_300)], 5_000, 5_000);
        }
        assert!(u.now >= from + 60_000);
        assert!(u.starts.is_empty());
    }
}

// ---- no recent reading -----------------------------------------------------------------------

#[test]
fn scenario_meter_stops() {
    let mut u = at_16_a();
    u.run(80_000);
    assert_eq!(u.cap(), 16_000);
    u.run(1_000);
    let stale = u.now;
    assert_eq!((u.cap(), u.state()), (6_000, STALE));
    assert_eq!(u.cap_state(), CapState::Stale { value_ma: 6_000 });
    while u.cap() > 0 {
        assert_eq!(u.state(), STALE);
        u.run(250);
    }
    assert!((298_000..=301_000).contains(&(u.now - stale)));
    assert_eq!((u.state(), u.hold_left_ms()), (STALE, None));
}

#[test]
fn scenario_bad_value_every_two_minutes() {
    let mut u = Unit::new(grid());
    while u.charge != Charge::Running {
        u.feed(&[(GridPower, -3_500)], 10_000, 10_000);
    }
    for i in 0..4 * 30 {
        u.error(GridPower);
        let mut highest = 0;
        for _ in 0..12 {
            u.run(10_000);
            u.meter_ma = Some(u.cap() as i32);
            highest = highest.max(u.cap());
            let car_w = u.cap() as i32 * 230 / 1_000;
            u.live(GridPower, car_w - 3_500);
        }
        assert!(highest > 6_000, "period {i}: {highest} mA");
    }
    assert_eq!(u.starts.len(), 1);
    assert!(u.cap() > 0);
}

#[test]
fn scenario_bad_and_good_values_take_turns() {
    let mut u = Unit::charging(grid(), 16_000, 16_000, &[(GridPower, 0)]);
    let from = u.now;
    let mut paused = None;
    while u.now < from + 3_600_000 {
        u.error(GridPower);
        for _ in 0..5 {
            u.run_with(10_000, |u| {
                if u.cap() == 0 {
                    paused.get_or_insert(u.now);
                    u.meter_ma = Some(0);
                }
            });
            u.live(GridPower, -5_000);
        }
    }
    let paused = paused.expect("never pauses");
    assert!(
        (299_000..=301_000).contains(&(paused - from)),
        "{}",
        paused - from
    );
    assert_eq!((u.cap(), u.starts.len()), (0, 0));
}

#[test]
fn scenario_cloud_then_a_dead_meter() {
    let mut u = at_16_a();
    let from = u.now;
    u.meter_ma = Some(6_000);
    u.live(GridPower, 3_680);
    u.run(10_000);
    u.feed(&[(GridPower, 1_380)], 10_000, 100_000);
    u.run(90_000);
    assert_eq!(u.state(), STALE);
    while u.cap() > 0 {
        u.run(250);
    }
    assert_eq!(u.now - from, 300_000);
}

#[test]
fn scenario_battery_feed_alone_stops() {
    let still = [(GridPower, 0), (BatteryPower, 0)];
    let mut u = Unit::charging(battery(Battery::CarFirst), 10_000, 10_000, &still);
    let last = u.now - 10_000;
    while u.now < last + 90_000 {
        u.feed(&[(GridPower, 0)], 10_000, 10_000);
        assert_eq!(u.cap(), 10_000);
    }
    u.run(250);
    let from = u.now;
    assert_eq!((u.cap(), u.state()), (6_000, STALE));
    until_paused(&mut u, &[(GridPower, 0)]);
    assert!(u.now >= from + 299_000);
}

#[test]
fn scenario_slow_meter() {
    let mut u = Unit::new(grid());
    let mut stale = false;
    for _ in 0..20 {
        u.live(GridPower, -5_000);
        u.run_with(540_000, |u| {
            assert_eq!(u.cap(), 0);
            stale |= u.state() == STALE;
        });
        assert_eq!(u.state(), STALE);
    }
    assert!(stale && u.starts.is_empty());
}

// ---- the entry -------------------------------------------------------------------------------

/// A charge of mode Normal at 16 A over readings of `w`, then mode Solar.
fn chosen_during_a_charge(w: i32) -> Unit {
    let mut u = Unit::new(grid());
    u.selected = false;
    u.acts = false;
    (u.asked_ma, u.charge, u.meter_ma) = (16_000, Charge::Running, Some(16_000));
    u.feed(&[(GridPower, w)], 10_000, 30_000);
    // Between two readings.
    u.run(3_000);
    assert_eq!(u.cap_state(), CapState::Absent);
    assert_eq!(u.state(), State::Off);
    u.selected = true;
    u.turn();
    u.acts = true;
    u
}

#[test]
fn chosen_without_sun_the_charge_falls_to_6_a_then_pauses() {
    let mut u = chosen_during_a_charge(4_000);
    let from = u.now;
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
    u.meter_ma = Some(6_000);
    until_paused(&mut u, &[(GridPower, 1_700)]);
    assert!((299_000..=301_000).contains(&(u.now - from)));
}

#[test]
fn chosen_with_enough_sun_the_charge_goes_on() {
    let mut u = chosen_during_a_charge(-200);
    for _ in 0..60 {
        assert_eq!((u.cap(), u.state()), (16_000, State::Following));
        u.feed(&[(GridPower, -200)], 10_000, 10_000);
    }
    // A big surplus does not raise it before 60 s either.
    let mut u = chosen_during_a_charge(-3_000);
    let from = u.now;
    while u.cap() == 16_000 {
        u.feed(&[(GridPower, -3_000)], 5_000, 5_000);
    }
    assert!(u.now >= from + 60_000);
}

#[test]
fn chosen_without_a_reading_the_charge_uses_the_hold() {
    let mut u = Unit::new(grid());
    u.acts = false;
    (u.asked_ma, u.charge, u.meter_ma) = (16_000, Charge::Running, Some(16_000));
    u.turn();
    assert_eq!(u.cap_state(), CapState::Stale { value_ma: 6_000 });
    u.acts = true;
    u.run(300_000);
    assert_eq!(u.cap(), 0);
}

#[test]
fn scenario_reference_changed_during_a_charge() {
    let mut u = Unit::charging(
        solar_power(),
        21_000,
        16_000,
        &[(SolarPower, 5_000), (GridPower, 1_000)],
    );
    u.meter_ma = Some(21_000);
    u.run(10_000);
    u.feed(&[(SolarPower, 5_000), (GridPower, 3_000)], 10_000, 20_000);
    assert_eq!(u.cap(), 21_000);
    u.settings.reference = Reference::Grid;
    u.turn();
    // 21 A less 3,000 W.
    assert_eq!(u.cap(), 7_000);
    let from = u.now;
    u.meter_ma = Some(7_000);
    u.run(9_000);
    while u.cap() == 7_000 {
        u.feed(&[(GridPower, -4_000)], 5_000, 5_000);
    }
    assert!(u.now >= from + 60_000);
}

#[test]
fn scenario_settings_saved_again_during_a_hold() {
    let mut u = at_16_a();
    let from = u.now;
    u.meter_ma = Some(6_000);
    u.live(GridPower, 3_680);
    u.run(10_000);
    u.feed(&[(GridPower, 1_380)], 10_000, 190_000);
    u.settings.battery = Battery::BatteryFirst;
    u.put(BatteryPower, 0);
    u.configured = 1 << GridPower.index();
    until_paused(&mut u, &[(GridPower, 1_380)]);
    assert!(
        (299_000..=301_000).contains(&(u.now - from)),
        "{}",
        u.now - from
    );
}

/// Every setting that changes the targets, stored every 20 s: the hold ends all the same.
#[test]
fn settings_stored_again_and_again_do_not_prolong_a_hold() {
    let mut u = at_16_a();
    let from = u.now;
    u.meter_ma = Some(6_000);
    u.live(GridPower, 1_380);
    let mut i = 0;
    while u.cap() > 0 {
        i += 1;
        match i % 3 {
            0 => u.settings.accepted_w = 100 * (i % 5),
            1 => u.settings.reference = Reference::SolarPower,
            _ => u.settings.reference = Reference::Grid,
        }
        u.put(SolarPower, 0);
        u.put(GridPower, 1_380);
        u.run(20_000);
        assert!(u.now <= from + 320_000);
    }
}

/// INV13: what waits, waits again.
#[test]
fn a_changed_setting_drops_a_proven_start() {
    let armed = || {
        let mut u = Unit::new(grid());
        while u.cap() == 0 {
            u.feed(&[(GridPower, -6_000), (SolarPower, 6_000)], 10_000, 10_000);
        }
        u
    };
    let changes: [fn(&mut Unit); 4] = [
        |u| u.settings.reference = Reference::SolarPower,
        |u| u.settings.battery = Battery::BatteryFirst,
        |u| u.settings.accepted_w = 500,
        |u| u.phases = 3,
    ];
    for change in changes {
        let mut u = armed();
        change(&mut u);
        u.turn();
        assert_eq!(u.cap(), 0);
        let from = u.now;
        while u.cap() == 0 {
            u.feed(
                &[(GridPower, -6_000), (SolarPower, 6_000), (BatteryPower, 0)],
                10_000,
                10_000,
            );
        }
        assert!(u.now >= from + 60_000);
    }
    // The hold time and the delay prove nothing.
    let mut u = armed();
    u.settings.hold_s = 600;
    u.delay_s = 300;
    u.turn();
    assert!(u.cap() > 0);
}

#[test]
fn scenario_accepted_grid_power_lowered() {
    let mut u = Unit::charging(accepted(700, grid()), 6_000, 6_000, &[(GridPower, 500)]);
    u.settings.accepted_w = 0;
    u.live(GridPower, 500);
    assert_eq!((u.cap(), u.state()), (6_000, State::Holding));
}

/// INV11.
#[test]
fn the_option_off_permits_nothing() {
    let mut u = at_16_a();
    u.settings.enabled = false;
    u.turn();
    assert_eq!(u.cap_state(), CapState::Fresh { value_ma: 0 });
    assert_eq!(u.state(), State::NoData(OptionOff));
    u.feed(&[(GridPower, -9_000)], 10_000, 200_000);
    assert_eq!(u.cap(), 0);
}

/// A reading of the surplus taken in every turn, and never the state of what it does not need.
#[test]
fn the_status_shows_the_live_readings_while_the_option_is_on() {
    let mut u = Unit::new(grid());
    u.selected = false;
    u.feed(&[(GridPower, -1_200), (BatteryPower, 300)], 10_000, 20_000);
    let status = |u: &Unit| u.solar.status(u.shed.measured().0);
    let s = status(&u);
    assert_eq!((s.enabled, s.state), (true, State::Off));
    assert_eq!(
        (s.grid_power_w, s.battery_power_w, s.solar_power_w),
        (Some(-1_200), Some(300), None)
    );
    u.run(90_000);
    assert_eq!(status(&u).grid_power_w, None);
    u.feed(&[(GridPower, -1_200)], 10_000, 20_000);
    u.settings.enabled = false;
    u.turn();
    let s = status(&u);
    assert_eq!((s.enabled, s.grid_power_w), (false, None));
}
