//! Battery power and solar power for the car, as inputs beside those of load shedding (change
//! `m2-solar-divert`, task 3.1; spec `grid-measurement`).
#[allow(unused_imports)]
mod shedding_support;

use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::inputs::{GridInput, InputStatus};
use evse_core::shedding::Settings;
use shedding_support::{limits, Unit};
use InputStatus::{Error, Live, Missing, Stale, Waiting};
use Quantity::{BatteryPower, GridCurrentL1, GridPower, SolarPower};

/// Shedding by power, 60 s of refresh delay, all eight topics configured.
fn unit() -> Unit {
    let mut u = Unit::new(limits(9_000, 0), 0);
    u.configured = u8::MAX;
    u
}

fn input(u: &Unit, q: Quantity) -> &GridInput {
    let (inputs, _) = u.shed.measured();
    match q {
        GridPower => inputs.power(),
        GridCurrentL1 => &inputs.currents()[0],
        BatteryPower => inputs.battery(),
        SolarPower => inputs.solar(),
        _ => panic!("not followed here: {q:?}"),
    }
}

fn status(u: &Unit, q: Quantity) -> InputStatus {
    input(u, q).status()
}

/// Watts, given in thousandths because the support module scales grid powers only.
fn watts(u: &mut Unit, q: Quantity, w: i32) {
    u.cells[q.index()] = Some(RawReading::live(Ok(w * 1000), u.now));
    u.turn();
}

#[test]
fn scenario_battery_charging() {
    let mut u = unit();
    watts(&mut u, BatteryPower, -1_500);
    assert_eq!(status(&u, BatteryPower), Waiting);
    u.run(10_000);
    watts(&mut u, BatteryPower, -1_500);
    assert_eq!(status(&u, BatteryPower), Live);
    let newest = input(&u, BatteryPower).newest().unwrap();
    assert_eq!(
        (newest.value_milli, newest.received_at_ms),
        (-1_500_000, 10_000)
    );
}

#[test]
fn scenario_retained_battery_power() {
    let mut u = unit();
    for q in [BatteryPower, SolarPower] {
        u.cells[q.index()] = Some(RawReading::retained(Ok(-1_500_000), u.now));
    }
    u.run(30_000);
    for q in [BatteryPower, SolarPower] {
        assert_eq!(status(&u, q), Waiting);
        assert_eq!(input(&u, q).newest(), None);
    }
}

#[test]
fn scenario_source_off_at_night() {
    let mut u = unit();
    for _ in 0..3 {
        watts(&mut u, SolarPower, 400);
        u.run(10_000);
    }
    // Last received 10 s ago.
    u.run(50_000);
    assert_eq!(status(&u, SolarPower), Live);
    u.run(250);
    assert_eq!(status(&u, SolarPower), Stale);
}

#[test]
fn scenario_battery_power_not_configured() {
    let mut u = unit();
    u.configured = 1 << GridPower.index();
    for _ in 0..3 {
        u.live(GridPower, 1_200);
        u.run(10_000);
    }
    assert_eq!(status(&u, BatteryPower), Missing);
    assert_eq!(status(&u, SolarPower), Missing);
    assert_eq!(status(&u, GridPower), Live);
    assert!(u.cap().is_some());
}

#[test]
fn scenario_grid_power_does_not_refresh_battery_power() {
    let mut u = unit();
    for _ in 0..2 {
        watts(&mut u, BatteryPower, 300);
        u.live(GridPower, 1_200);
        u.run(10_000);
    }
    // The battery power is 10 s old now, 61 s at the end.
    for _ in 0..5 {
        u.live(GridPower, 1_200);
        u.run(10_000);
    }
    u.live(GridPower, 1_200);
    u.run(1_000);
    assert_eq!(status(&u, GridPower), Live);
    assert_eq!(status(&u, BatteryPower), Stale);
    assert_eq!(status(&u, SolarPower), Waiting);
}

#[test]
fn an_implausible_or_broken_value_is_an_error() {
    for q in [BatteryPower, SolarPower] {
        let mut u = unit();
        u.cells[q.index()] = Some(RawReading::live(Ok(500_000_001), 0));
        u.turn();
        assert_eq!(status(&u, q), Error);
        watts(&mut u, q, -500_000);
        assert_eq!(status(&u, q), Waiting);
        u.error(q);
        assert_eq!(status(&u, q), Error);
    }
}

/// The delay that the solar settings store is the one of the shedding settings.
#[test]
fn scenario_changed_for_solar() {
    let mut u = unit();
    u.settings.refresh_delay_s = 90;
    for _ in 0..2 {
        u.live(GridPower, 1_200);
        watts(&mut u, BatteryPower, 0);
        u.run(10_000);
    }
    u.run(55_000);
    assert_eq!(status(&u, GridPower), Live);
    u.settings = Settings {
        refresh_delay_s: 60,
        ..u.settings
    };
    u.turn();
    assert_eq!(status(&u, GridPower), Stale);
    assert_eq!(status(&u, BatteryPower), Stale);
}

#[test]
fn scenario_topic_changed_during_a_charge() {
    let mut u = unit();
    let followed = [GridPower, GridCurrentL1, BatteryPower, SolarPower];
    for _ in 0..3 {
        for q in followed {
            watts(&mut u, q, 1);
        }
        u.run(10_000);
    }
    assert!(followed.iter().all(|&q| status(&u, q) == Live));
    let cap = u.cap().unwrap();
    u.rev += 1;
    u.cells = [None; Quantity::COUNT];
    u.turn();
    for q in followed {
        assert_eq!(status(&u, q), Waiting, "{q:?}");
        assert_eq!(input(&u, q).newest(), None, "{q:?}");
    }
    assert!(u.cap().unwrap() <= cap);
}
