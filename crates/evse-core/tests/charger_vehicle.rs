//! Spec `vehicle-data` on the charger, one test per scenario that needs neither the hand-off of core
//! 0 nor the API (change `m3-vehicle-data`, tasks 1.1 to 1.3): when each value of the car is
//! available, and that losing one never acts on the charge. The model of `charger_support::vehicle`
//! judges every call too. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::config;
use charger_support::house::{controller, option_on, House, Sun};
use evse_core::charger::{
    ChargeStatus, ChargerConfig, Command, LimitValue, Mode, Rejected, VehicleStatus, VehicleValue,
};
use evse_core::measurement::{Quantity, RangeUnit, RawReading};
use evse_core::shedding::shedder::SheddingState;
use evse_core::shedding::Settings as Shedding;

const SOC: Quantity = Quantity::VehicleSoc;
const RANGE: Quantity = Quantity::VehicleRange;
const TIME_LEFT: Quantity = Quantity::VehicleChargeTimeLeft;
const CAR_LIMIT: Quantity = Quantity::VehicleChargeLimit;
const EIGHTY: LimitValue = LimitValue::SocPct(80);

/// 32 A on three phases, 22 kW, the vehicle shown by the EV-connected flag too. Not started.
fn house(sun: Sun) -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    House::with(cfg, option_on(), Mode::Normal, sun, ctl)
}

fn charging() -> House {
    let mut house = house(Sun::Spare(25_000));
    house.start();
    house.run(60_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    house
}

fn status(house: &House) -> VehicleStatus {
    house.h.ch.vehicle_status(house.h.now)
}

fn whole(value: Option<VehicleValue>) -> Option<u32> {
    value.map(|v| v.value)
}

fn soc(house: &House) -> Option<u32> {
    whole(status(house).soc_pct)
}

fn time_left_s(house: &House) -> Option<u32> {
    status(house).charge_time_left_s(house.h.now)
}

fn run_until(house: &mut House, max_ms: u64, cond: impl Fn(&House) -> bool) {
    let end = house.h.now + max_ms;
    while !cond(house) {
        assert!(house.h.now < end, "not within {max_ms} ms");
        house.run(500);
    }
}

// ---- Four optional vehicle topics ----------------------------------------------------------------

#[test]
fn scenario_state_of_charge_only() {
    let mut house = charging();
    house.car_tells(SOC, "62.4");
    let value = VehicleValue {
        value: 62,
        received_at_ms: Some(house.h.now - 1),
    };
    let only = VehicleStatus {
        soc_pct: Some(value),
        ..VehicleStatus::default()
    };
    assert_eq!(status(&house), only);
}

#[test]
fn each_topic_gives_its_own_value() {
    let mut house = charging();
    house.car_tells(RANGE, "312.5");
    house.car_tells(TIME_LEFT, "5400");
    house.car_tells(CAR_LIMIT, "90");
    let all = status(&house);
    assert_eq!(all.soc_pct, None);
    assert_eq!(
        (whole(all.range), all.range_unit),
        (Some(312), RangeUnit::Km)
    );
    assert_eq!(whole(all.charge_limit_pct), Some(90));
    // Received a few milliseconds ago.
    assert_eq!(time_left_s(&house), Some(5_399));
}

#[test]
fn scenario_range_in_miles() {
    let mut house = charging();
    house.store_vehicle(RangeUnit::Mi);
    house.car_tells(RANGE, "187.5");
    let all = status(&house);
    assert_eq!(
        (whole(all.range), all.range_unit),
        (Some(187), RangeUnit::Mi)
    );
}

/// The domain part: without a message no value, and no limit by one.
#[test]
fn scenario_no_topic() {
    let mut house = charging();
    house.run(600_000);
    assert_eq!(status(&house), VehicleStatus::default());
    for value in [EIGHTY, LimitValue::RangeKm(300), LimitValue::RangeMi(300)] {
        let refused = house.h.command(Command::SetSessionLimit(value));
        assert_eq!(refused, Err(Rejected::VehicleValueUnavailable));
    }
}

// ---- A vehicle value is available for 24 hours ---------------------------------------------------

#[test]
fn scenario_sleeping_car() {
    let mut house = charging();
    house.car_tells(SOC, "62");
    let told_ms = house.h.now - 1;
    let later = house.h.ch.vehicle_status(told_ms + 20 * 3_600_000);
    let value = later.soc_pct.expect("20 h old");
    assert_eq!(value.value, 62);
    assert_eq!(value.age_s(told_ms + 20 * 3_600_000), Some(72_000));
}

#[test]
fn scenario_too_old() {
    let mut house = charging();
    house.car_tells(SOC, "62");
    let told_ms = house.h.now - 1;
    let at = |age_ms: u64| house.h.ch.vehicle_status(told_ms + age_ms).soc_pct;
    assert_eq!(whole(at(86_400_000)), Some(62));
    assert_eq!(at(86_400_001), None);
    assert_eq!(at(86_401_000), None);
}

#[test]
fn scenario_source_gone() {
    for payload in ["unavailable", "", "140", "-1", "nan"] {
        let mut house = charging();
        house.car_tells(SOC, "62");
        assert_eq!(soc(&house), Some(62));
        house.car_tells(SOC, payload);
        assert_eq!(status(&house), VehicleStatus::default(), "{payload:?}");
        house.car_tells(SOC, "62");
        assert_eq!(soc(&house), Some(62), "after {payload:?}");
    }
}

#[test]
fn the_ends_of_each_range() {
    let mut house = charging();
    for (quantity, most, beyond) in [
        (SOC, "100", "100.001"),
        (RANGE, "2000", "2000.001"),
        (CAR_LIMIT, "100", "100.001"),
        (TIME_LEFT, "604800", "604800.001"),
    ] {
        let there = |house: &House| {
            let all = status(house);
            match quantity {
                Quantity::VehicleSoc => all.soc_pct.is_some(),
                Quantity::VehicleRange => all.range.is_some(),
                Quantity::VehicleChargeLimit => all.charge_limit_pct.is_some(),
                _ => all.charge_ends_at_ms.is_some(),
            }
        };
        house.car_tells(quantity, most);
        assert!(there(&house), "{quantity:?}");
        house.car_tells(quantity, beyond);
        assert!(!there(&house), "{quantity:?}");
        house.car_tells(quantity, "0");
        // No time left is no value.
        assert_eq!(there(&house), quantity != TIME_LEFT, "{quantity:?}");
    }
}

#[test]
fn scenario_restart_or_new_settings() {
    for by in 0..3 {
        let mut house = charging();
        house.store_vehicle(RangeUnit::Mi);
        house.car_tells(SOC, "62");
        house.car_tells(RANGE, "187");
        match by {
            0 => {
                house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
                let settings = house.h.ch.settings();
                house.h.restart_nova(settings);
            }
            1 => house.store_vehicle(RangeUnit::Mi),
            _ => house.store_mqtt(),
        }
        let none = VehicleStatus {
            range_unit: RangeUnit::Mi,
            ..VehicleStatus::default()
        };
        assert_eq!(status(&house), none, "{by}");
        house.run(60_000);
        assert_eq!(status(&house), none, "{by}");
        house.car_tells(SOC, "62");
        assert_eq!(soc(&house), Some(62), "{by}");
    }
}

#[test]
fn scenario_car_plugged_in_again() {
    let mut house = charging();
    house.car_tells(SOC, "62");
    let presence = |house: &House| house.h.ch.state(house.h.now).energy.presence;
    for there in [false, true] {
        house.plug(there);
        run_until(&mut house, 15_000, |house| presence(house) == Some(there));
        assert_eq!(soc(&house), Some(62), "{there}");
    }
}

// ---- Vehicle settings leave the measurements alone -----------------------------------------------

/// All that the grid readings decide.
fn decisions(house: &House) -> impl PartialEq + core::fmt::Debug {
    let s = house.h.ch.state(house.h.now);
    let sent = house.h.sent.iter().map(|f| (f.at_ms, f.body.clone()));
    (
        (s.status, s.permitted_ma, s.binding, s.closed, s.requested),
        (s.shedding, s.voltage, house.h.ch.shedding_inputs()),
        (house.h.ch.solar_status(), sent.collect::<Vec<_>>()),
    )
}

/// 10 A, by a limit of 9 kW received over MQTT, with 2 kW used elsewhere and a meter of 1 s.
fn shed_to_10_a() -> House {
    let mut house = house(Sun::Spare(-2_000));
    *house.shedding() = Shedding {
        enabled: true,
        power_limit_w: 12_000,
        rise_filter_s: 0,
        ..Shedding::DISABLED
    };
    house.period_ms = 1_000;
    let grid = house.h.grid.as_mut().unwrap();
    for (quantity, value) in [
        (Quantity::GridPowerLimit, 9_000_000),
        (Quantity::GridVoltage, 230_000),
    ] {
        grid.configured |= 1 << quantity.index();
        grid.readings[quantity.index()] = Some(RawReading::live(Ok(value), 0));
    }
    house.start();
    house.run(120_000);
    assert_eq!(house.h.ctl.state, 0x03, "charging");
    let state = house.h.ch.state(house.h.now);
    assert_eq!(state.shedding.power_limit_w, Some(9_000));
    assert_eq!(state.permitted_ma / 1_000, 10);
    house
}

#[test]
fn scenario_stored_during_a_charge_with_load_shedding() {
    let (mut stored, mut twin) = (shed_to_10_a(), shed_to_10_a());
    stored.car_tells(RANGE, "300");
    twin.run(1);
    twin.run(1);
    stored.store_vehicle(RangeUnit::Mi);
    twin.run(1);
    assert_eq!(status(&stored).range, None);
    assert_eq!(decisions(&stored), decisions(&twin), "at the store");
    let both = |stored: &mut House, twin: &mut House, ms| {
        for _ in 0..ms / 500 {
            stored.run(500);
            twin.run(500);
            assert_eq!(decisions(stored), decisions(twin), "at {}", twin.h.now);
        }
    };
    both(&mut stored, &mut twin, 60_000);
    // The meter falls silent right after another store: one refresh delay from its last value.
    for house in [&mut stored, &mut twin] {
        house.sun = Sun::Silent;
    }
    stored.store_vehicle(RangeUnit::Km);
    twin.run(1);
    let shedding = |house: &House| house.h.ch.state(house.h.now).shedding.state;
    both(&mut stored, &mut twin, 88_000);
    assert_eq!(shedding(&stored), SheddingState::Active);
    both(&mut stored, &mut twin, 5_000);
    assert!(matches!(shedding(&stored), SheddingState::Fallback { .. }));
}

// ---- Retained vehicle values are shown -----------------------------------------------------------

/// The domain part of "Value kept by the broker": the mark is the unknown receive time.
#[test]
fn a_retained_value_is_shown_without_an_age_and_gives_no_remaining_time() {
    let mut house = charging();
    house.broker_replays(SOC, "62");
    house.broker_replays(TIME_LEFT, "3600");
    let value = status(&house).soc_pct.expect("shown");
    assert_eq!((value.value, value.received_at_ms), (62, None));
    assert_eq!(value.age_s(house.h.now), None);
    assert_eq!(time_left_s(&house), None);
    house.car_tells(TIME_LEFT, "3600");
    assert_eq!(time_left_s(&house), Some(3_599));
}

// ---- The remaining charge time counts down -------------------------------------------------------

#[test]
fn scenario_two_minutes_later() {
    let mut house = charging();
    house.car_tells(TIME_LEFT, "3600");
    // The turn that takes the message is a millisecond after it.
    house.run(119_999);
    assert_eq!(time_left_s(&house), Some(3_480));
    house.run(3_480_000);
    assert_eq!(time_left_s(&house), None);
    assert_eq!(status(&house).charge_ends_at_ms, None);
}

#[test]
fn scenario_charge_paused() {
    let mut house = charging();
    house.car_tells(TIME_LEFT, "3600");
    house.command(Command::Pause);
    house.run(60_000);
    assert_eq!(time_left_s(&house), None);
    house.command(Command::Resume);
    run_until(&mut house, 60_000, |house| {
        house.h.status() == ChargeStatus::Charging
    });
    house.run(60_000);
    assert_eq!(time_left_s(&house), None);
    house.car_tells(TIME_LEFT, "3500");
    assert_eq!(time_left_s(&house), Some(3_499));
}

// ---- Losing a vehicle value never acts on the charge ---------------------------------------------

/// A charge with a limit of 80 % set at 60 %, and its frames so far.
fn with_a_limit() -> (House, usize, u32) {
    let mut house = charging();
    house.car_tells(SOC, "60");
    house.command(Command::SetSessionLimit(EIGHTY));
    house.run(10_000);
    let from = house.h.sent.len();
    let permitted_ma = house.h.ch.state(house.h.now).permitted_ma;
    (house, from, permitted_ma)
}

/// Not a control frame, the same current, the limit still there.
fn went_on(house: &House, from: usize, permitted_ma: u32) {
    let frames = house.h.control_frames_from(from);
    assert!(frames.is_empty(), "{frames:?}");
    let state = house.h.ch.state(house.h.now);
    assert_eq!(state.status, ChargeStatus::Charging);
    assert_eq!(state.permitted_ma, permitted_ma);
    let limit = house.h.ch.session_limit().expect("the limit").limit;
    assert_eq!((limit.value, limit.reached), (EIGHTY, false));
}

#[test]
fn scenario_source_silent_during_a_charge() {
    let (mut house, from, permitted_ma) = with_a_limit();
    house.run(3_600_000);
    went_on(&house, from, permitted_ma);
}

#[test]
fn no_bad_value_acts_on_a_charge() {
    let (mut house, from, permitted_ma) = with_a_limit();
    for payload in ["unavailable", "", "140", "-5", "1e2"] {
        for quantity in Quantity::VEHICLE {
            house.car_tells(quantity, payload);
            house.broker_replays(quantity, payload);
        }
        house.run(60_000);
        assert_eq!(soc(&house), None);
        went_on(&house, from, permitted_ma);
    }
}

/// Nothing more from the meter nor from the car, then the replay at the reconnection.
#[test]
fn scenario_broker_lost() {
    let (mut house, from, permitted_ma) = with_a_limit();
    house.sun = Sun::Silent;
    house.run(1_800_000);
    went_on(&house, from, permitted_ma);
    house.broker_replays(SOC, "60");
    house.run(600_000);
    went_on(&house, from, permitted_ma);
}
