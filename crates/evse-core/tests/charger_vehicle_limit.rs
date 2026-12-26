//! Spec `session-limits` for the limits by state of charge and by range (change `m3-vehicle-data`,
//! task 1.3), one test per scenario of its delta. The rest of that spec is in
//! `charger_session_limit.rs` and `charger_session_limit_restart.rs`. Every frame and every state
//! also meet the oracles of `charger_support`: [`charger_support::limit`] stops at the limit when
//! the model of [`charger_support::vehicle`] says so, and at no other time. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::flash::METER_AGE_MS;
use charger_support::house::{controller, option_on, House, Sun};
use charger_support::{by_nova, config};
use evse_core::charger::{
    ChargeStatus, ChargerConfig, Command, LimitValue, Mode, PauseCause, Rejected, SessionLimit,
    MIN_OFF_MS,
};
use evse_core::constraints::Gate;
use evse_core::measurement::{Quantity, RangeUnit};
use LimitValue::{DurationS, EnergyWh, RangeKm, RangeMi, SocPct};

const SOC: Quantity = Quantity::VehicleSoc;
const RANGE: Quantity = Quantity::VehicleRange;
const BY_GATE: ChargeStatus = by_nova(PauseCause::Gate);
const BY_USER: ChargeStatus = by_nova(PauseCause::UserPause);
/// The minimum off time, the readings of a resync and the resume dwell.
const START_MS: u64 = 2 * MIN_OFF_MS + 15_000;

/// 32 A on three phases, 22 kW, the vehicle shown by the EV-connected flag too. Not started.
fn house() -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    House::with(cfg, option_on(), Mode::Normal, Sun::Spare(25_000), ctl)
}

/// For a minute.
fn charging() -> House {
    let mut house = house();
    house.start();
    house.run(60_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    house
}

/// Charging with this state of charge told since the plug-in, and this limit.
fn charging_with(soc: &str, value: LimitValue) -> House {
    let mut house = charging();
    house.car_tells(SOC, soc);
    set(&mut house, value);
    house
}

fn set(house: &mut House, value: LimitValue) {
    house.command(Command::SetSessionLimit(value));
}

fn limit(house: &House) -> Option<SessionLimit> {
    house.h.ch.session_limit().map(|v| v.limit)
}

fn reached(house: &House) -> bool {
    limit(house).is_some_and(|limit| limit.reached)
}

fn closed(house: &House) -> Vec<Gate> {
    house.h.ch.state(house.h.now).closed.iter().collect()
}

fn rev(house: &House) -> u32 {
    house.h.ch.state(house.h.now).settings_rev
}

fn vehicle(house: &House) -> Option<bool> {
    house.h.ch.state(house.h.now).energy.presence
}

fn run_until(house: &mut House, max_ms: u64, cond: impl Fn(&House) -> bool) {
    let end = house.h.now + max_ms;
    while !cond(house) {
        assert!(house.h.now < end, "not within {max_ms} ms");
        house.run(500);
    }
}

fn plug(house: &mut House, there: bool) {
    house.plug(there);
    run_until(house, 15_000, |house| vehicle(house) == Some(there));
}

/// The charge goes on for ten minutes, with `value` in force and not reached.
fn goes_on(house: &mut House, value: LimitValue) {
    let from = house.h.sent.len();
    house.run(600_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    assert!(house.h.control_frames_from(from).is_empty());
    let limit = limit(house).expect("a limit");
    assert_eq!((limit.value, limit.reached), (value, false));
}

/// Reached at 80 %, two minutes ago.
fn stopped_at_eighty() -> House {
    let mut house = charging_with("62", SocPct(80));
    house.car_tells(SOC, "80");
    assert!(reached(&house));
    house.stays_asleep(120_000);
    assert_eq!(house.h.status(), BY_GATE);
    house
}

/// A command that is accepted and changes nothing: not a revision, an event, a gate nor a frame.
fn changes_nothing(house: &mut House, value: LimitValue) {
    let from = house.h.sent.len();
    let before = (limit(house), rev(house), house.h.settings_events());
    set(house, value);
    let after = (limit(house), rev(house), house.h.settings_events());
    assert_eq!(after, before, "{value:?}");
    assert!(reached(house));
    assert_eq!(closed(house), [Gate::SessionLimit]);
    house.stays_asleep(300_000);
    assert!(house.h.control_frames_from(from).is_empty());
    assert_eq!(limit(house), before.0);
}

// ---- One session limit at a time ----------------------------------------------------------------

#[test]
fn scenario_state_of_charge_replaces_energy() {
    let mut house = charging();
    set(&mut house, EnergyWh(10_000));
    house.car_tells(SOC, "62");
    set(&mut house, SocPct(80));
    let set_with_a_car = SessionLimit {
        value: SocPct(80),
        from: 1,
        reached: false,
    };
    assert_eq!(limit(&house), Some(set_with_a_car));
    // Far past the 10 kWh.
    house.run(1_800_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    set(&mut house, DurationS(300));
    assert_eq!(limit(&house).unwrap().value, DurationS(300));
    house.car_tells(SOC, "81");
    assert!(!reached(&house), "the one of 80 % is gone");
}

#[test]
fn scenario_out_of_range() {
    let soc = Rejected::SocOutOfRange {
        min_pct: 1,
        max_pct: 100,
    };
    let range = |unit| Rejected::RangeOutOfRange {
        unit,
        min: 10,
        max: 1_000,
    };
    let (km, mi) = (range(RangeUnit::Km), range(RangeUnit::Mi));
    // With the values there, or not: the bounds come first.
    for told in [true, false] {
        let mut house = charging();
        if told {
            house.car_tells(SOC, "62");
            house.car_tells(RANGE, "200");
        }
        set(&mut house, EnergyWh(10_000));
        let before = (limit(&house), rev(&house));
        for (value, refused) in [
            (SocPct(101), soc),
            (SocPct(0), soc),
            (SocPct(u32::MAX), soc),
            (RangeKm(5), km),
            (RangeKm(9), km),
            (RangeKm(1_001), km),
            (RangeMi(5), mi),
            (RangeMi(1_001), mi),
        ] {
            let r = house.h.command(Command::SetSessionLimit(value));
            assert_eq!(r, Err(refused), "{value:?}");
            assert_eq!((limit(&house), rev(&house)), before);
        }
    }
    let mut house = charging();
    house.car_tells(SOC, "0");
    house.car_tells(RANGE, "0");
    for value in [SocPct(1), SocPct(100), RangeKm(10), RangeKm(1_000)] {
        set(&mut house, value);
        assert_eq!(limit(&house).unwrap().value, value);
    }
}

/// In every mode, and never the end of a pause.
#[test]
fn scenario_set_during_a_user_pause() {
    let mut house = charging();
    house.car_tells(SOC, "62");
    house.command(Command::Pause);
    house.run(60_000);
    set(&mut house, SocPct(80));
    house.stays_asleep(300_000);
    assert_eq!(house.h.status(), BY_USER);
    house.command(Command::SetMode(Mode::Off));
    set(&mut house, SocPct(90));
    house.command(Command::ClearSessionLimit);
    house.stays_asleep(300_000);
}

// ---- Removing or replacing a reached limit reopens its gate ---------------------------------------

#[test]
fn scenario_same_limit_repeated_after_a_retained_value() {
    let mut house = stopped_at_eighty();
    house.broker_replays(SOC, "80");
    changes_nothing(&mut house, SocPct(80));
}

#[test]
fn scenario_same_limit_repeated_at_a_lower_value() {
    let mut house = stopped_at_eighty();
    house.car_tells(SOC, "79");
    changes_nothing(&mut house, SocPct(80));
}

/// Even with the value gone, by the source or by a store.
#[test]
fn a_reached_limit_asked_again_needs_no_value() {
    for by_a_store in [false, true] {
        let mut house = stopped_at_eighty();
        if by_a_store {
            house.store_vehicle(RangeUnit::Km);
        } else {
            house.car_tells(SOC, "unavailable");
        }
        changes_nothing(&mut house, SocPct(80));
        let refused = house.h.command(Command::SetSessionLimit(SocPct(90)));
        assert_eq!(refused, Err(Rejected::VehicleValueUnavailable));
        assert!(reached(&house));
        house.stays_asleep(60_000);
    }
}

#[test]
fn scenario_lower_target() {
    let mut house = stopped_at_eighty();
    changes_nothing(&mut house, SocPct(70));
    assert_eq!(limit(&house).unwrap().value, SocPct(80));
    changes_nothing(&mut house, SocPct(1));
}

#[test]
fn scenario_higher_target() {
    let mut house = stopped_at_eighty();
    let from = house.h.sent.len();
    let replaced = house.h.now;
    set(&mut house, SocPct(90));
    assert!(closed(&house).is_empty());
    house.starts_once(from, 40_000);
    assert!(house.first_wake(from).unwrap() >= replaced + 30_000);
    goes_on(&mut house, SocPct(90));
    house.car_tells(SOC, "89");
    goes_on(&mut house, SocPct(90));
    house.car_tells(SOC, "90");
    assert!(reached(&house));
    house.stays_asleep(300_000);
}

/// Another kind or unit is another limit: it replaces the one reached.
#[test]
fn another_kind_replaces_a_reached_limit() {
    for value in [EnergyWh(10_000), RangeKm(300)] {
        let mut house = stopped_at_eighty();
        house.car_tells(RANGE, "200");
        let from = house.h.sent.len();
        set(&mut house, value);
        assert_eq!(limit(&house).unwrap().value, value);
        house.starts_once(from, 40_000);
    }
}

// ---- A vehicle limit needs its value to be set ---------------------------------------------------

#[test]
fn scenario_no_state_of_charge() {
    let mut house = charging();
    house.car_tells(RANGE, "200");
    set(&mut house, EnergyWh(10_000));
    let before = (limit(&house), rev(&house));
    let refused = house.h.command(Command::SetSessionLimit(SocPct(80)));
    assert_eq!(refused, Err(Rejected::VehicleValueUnavailable));
    assert_eq!((limit(&house), rev(&house)), before);
}

#[test]
fn scenario_other_unit() {
    let mut house = charging();
    house.car_tells(RANGE, "150");
    let refused = house.h.command(Command::SetSessionLimit(RangeMi(200)));
    assert_eq!(refused, Err(Rejected::VehicleValueUnavailable));
    set(&mut house, RangeKm(200));
    house.store_vehicle(RangeUnit::Mi);
    house.car_tells(RANGE, "150");
    let refused = house.h.command(Command::SetSessionLimit(RangeKm(300)));
    assert_eq!(refused, Err(Rejected::VehicleValueUnavailable));
    set(&mut house, RangeMi(200));
}

#[test]
fn scenario_value_lost_after_the_limit_was_set() {
    let mut house = charging_with("62", SocPct(80));
    house.car_tells(SOC, "unavailable");
    goes_on(&mut house, SocPct(80));
    house.store_vehicle(RangeUnit::Km);
    goes_on(&mut house, SocPct(80));
    let mut removed = charging_with("62", SocPct(80));
    removed.car_tells(SOC, "");
    removed.command(Command::ClearSessionLimit);
    assert_eq!(limit(&removed), None);
    // Still in force, it stops the charge when the car is heard again.
    house.car_tells(SOC, "85");
    assert!(reached(&house));
    house.stays_asleep(60_000);
}

// ---- A vehicle limit is reached by a new live value of this plug-in ------------------------------

#[test]
fn scenario_eighty_percent() {
    let mut house = charging_with("62", SocPct(80));
    house.car_tells(SOC, "79");
    goes_on(&mut house, SocPct(80));
    let from = house.h.sent.len();
    let before = (rev(&house), house.h.settings_events());
    house.car_tells(SOC, "80");
    assert_eq!(closed(&house), [Gate::SessionLimit]);
    house.run(1_000);
    assert_eq!(house.h.control_frames_from(from), ["FS"]);
    assert_eq!(house.h.status(), BY_GATE);
    assert!(limit(&house).unwrap().reached);
    let after = (rev(&house), house.h.settings_events());
    assert_eq!(after, (before.0 + 1, before.1 + 1), "stored once");
    house.stays_asleep(3_600_000);
}

#[test]
fn a_limit_by_range_is_reached_in_its_unit() {
    for (unit, value) in [(RangeUnit::Km, RangeKm(300)), (RangeUnit::Mi, RangeMi(300))] {
        let mut house = charging();
        house.store_vehicle(unit);
        house.car_tells(RANGE, "200");
        set(&mut house, value);
        house.car_tells(RANGE, "299.999");
        // The state of charge reaches no range.
        house.car_tells(SOC, "100");
        goes_on(&mut house, value);
        house.car_tells(RANGE, "300");
        assert!(reached(&house), "{value:?}");
        house.stays_asleep(60_000);
    }
}

#[test]
fn scenario_just_below() {
    let mut house = charging_with("62", SocPct(80));
    house.car_tells(SOC, "79.9");
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "79.999");
    goes_on(&mut house, SocPct(80));
}

#[test]
fn scenario_already_above() {
    let mut house = charging();
    house.car_tells(SOC, "62");
    house.run(600_000);
    let from = house.h.sent.len();
    set(&mut house, SocPct(50));
    assert!(reached(&house));
    house.run(1_000);
    assert_eq!(house.h.control_frames_from(from), ["FS"]);
}

/// A message and the command read in the same control turn.
#[test]
fn a_value_and_the_limit_in_one_turn() {
    let mut house = charging();
    house.run(1);
    let now = house.h.now;
    house.h.vehicle.tells(SOC, "85", false, now);
    house.h.hand_over_grid();
    set(&mut house, SocPct(80));
    assert!(reached(&house));
    house.stays_asleep(60_000);
}

#[test]
fn scenario_retained_value() {
    let mut house = charging_with("62", SocPct(80));
    house.broker_replays(SOC, "90");
    goes_on(&mut house, SocPct(80));
    // With no live value since the plug-in either.
    let mut house = charging();
    house.broker_replays(SOC, "90");
    set(&mut house, SocPct(80));
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "90");
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "91");
    assert!(reached(&house));
}

#[test]
fn scenario_value_from_before_the_plug_in() {
    let mut house = charging();
    plug(&mut house, false);
    house.car_tells(SOC, "90");
    set(&mut house, SocPct(80));
    assert_eq!(limit(&house).unwrap().from, 0);
    house.run(60_000);
    plug(&mut house, true);
    house.run(60_000);
    goes_on(&mut house, SocPct(80));
}

#[test]
fn scenario_old_value_sent_again() {
    let mut house = charging();
    plug(&mut house, false);
    house.car_tells(SOC, "90");
    house.run(3_600_000);
    plug(&mut house, true);
    house.run(60_000);
    set(&mut house, SocPct(80));
    house.car_tells(SOC, "90");
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "90");
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "40");
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "80");
    assert!(reached(&house));
    house.stays_asleep(60_000);
}

/// No message between two plug-ins: what the first car told does not stop the second.
#[test]
fn a_value_of_the_car_before_reaches_nothing() {
    let mut house = charging();
    house.car_tells(SOC, "90");
    plug(&mut house, false);
    plug(&mut house, true);
    set(&mut house, SocPct(80));
    house.run(60_000);
    goes_on(&mut house, SocPct(80));
}

#[test]
fn scenario_reconnection() {
    let mut house = charging();
    house.car_tells(SOC, "62");
    house.run(600_000);
    house.broker_replays(SOC, "62");
    set(&mut house, SocPct(50));
    assert!(reached(&house));
    house.stays_asleep(60_000);
}

/// Nova starts with the car there, and finds the limit stored.
#[test]
fn scenario_message_before_presence_is_known() {
    let mut house = charging_with("62", SocPct(80));
    let settings = house.h.ch.settings();
    house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
    // The controller says nothing yet.
    house.h.ctl.mute = true;
    house.h.restart_nova(settings);
    house.run(2_000);
    assert_eq!(vehicle(&house), None);
    house.car_tells(SOC, "90");
    assert_eq!(vehicle(&house), None);
    house.h.ctl.mute = false;
    run_until(&mut house, START_MS, |house| vehicle(house) == Some(true));
    assert!(!reached(&house));
    house.car_tells(SOC, "90");
    house.run(START_MS);
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "91");
    assert!(reached(&house));
}

/// I9: after a start with the car connected, what the broker replays is known, not new.
#[test]
fn a_start_with_the_car_connected() {
    let mut house = charging_with("62", SocPct(80));
    house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
    run_until(&mut house, START_MS, |house| vehicle(house) == Some(true));
    house.broker_replays(SOC, "90");
    house.car_tells(SOC, "90");
    house.run(START_MS);
    goes_on(&mut house, SocPct(80));
    house.car_tells(SOC, "80");
    assert!(reached(&house));
}

#[test]
fn scenario_unit_changed_under_a_limit() {
    let mut house = charging();
    house.car_tells(RANGE, "200");
    set(&mut house, RangeKm(300));
    house.store_vehicle(RangeUnit::Mi);
    house.car_tells(RANGE, "400");
    goes_on(&mut house, RangeKm(300));
    plug(&mut house, false);
    assert_eq!(limit(&house), None);
}

#[test]
fn scenario_resume_after_the_limit() {
    let mut house = stopped_at_eighty();
    let from = house.h.sent.len();
    house.command(Command::Resume);
    assert_eq!(limit(&house), None);
    house.starts_once(from, 0);
    let from = house.h.sent.len();
    for soc in ["81", "85", "100"] {
        house.car_tells(SOC, soc);
        house.run(60_000);
    }
    assert!(house.h.control_frames_from(from).is_empty());
    assert_eq!(house.h.status(), ChargeStatus::Charging);
}

/// The same limit sent again after that resume stops the charge again: the guide says so.
#[test]
fn the_same_limit_after_a_resume_stops_again() {
    let mut house = stopped_at_eighty();
    house.command(Command::Resume);
    house.run(60_000);
    set(&mut house, SocPct(80));
    assert!(reached(&house));
    house.stays_asleep(60_000);
}

#[test]
fn a_boost_ends_a_reached_vehicle_limit() {
    let mut house = stopped_at_eighty();
    house.command(Command::SetMode(Mode::Solar));
    assert!(reached(&house));
    house.command(Command::Boost {
        duration_s: Some(900),
    });
    assert_eq!(limit(&house), None);
    house.car_tells(SOC, "85");
    house.run(60_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
}

#[test]
fn scenario_next_car() {
    let mut house = stopped_at_eighty();
    let from = house.h.sent.len();
    plug(&mut house, false);
    assert_eq!(limit(&house), None);
    house.run(60_000);
    plug(&mut house, true);
    house.starts_once(from, 60_000);
    house.car_tells(SOC, "90");
    house.run(600_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
}

// ---- A vehicle limit does not pass to another car after a power cut ------------------------------

#[test]
fn scenario_car_gone_during_the_cut() {
    // The stored meter is from the session, or from before it.
    for (was_reached, meter_age_ms) in [
        (false, 0),
        (false, METER_AGE_MS),
        (true, 0),
        (true, METER_AGE_MS),
    ] {
        let mut house = if was_reached {
            stopped_at_eighty()
        } else {
            charging_with("62", SocPct(80))
        };
        house.h.ctl.awake_state = 0x01;
        house.power_cut(3_600_000, meter_age_ms, 0);
        assert_eq!(limit(&house).unwrap().reached, was_reached);
        run_until(&mut house, START_MS, |house| vehicle(house) == Some(false));
        assert_eq!(limit(&house), None);
        run_until(&mut house, START_MS, |house| house.h.ctl.state == 0x01);
        house.run(60_000);
        plug(&mut house, true);
        for soc in ["50", "90"] {
            house.car_tells(SOC, soc);
        }
        house.run(60_000);
        assert_eq!(house.h.status(), ChargeStatus::Charging);
    }
}

#[test]
fn scenario_set_before_the_car() {
    for power_cut in [false, true] {
        let mut house = charging();
        plug(&mut house, false);
        house.car_tells(SOC, "62");
        set(&mut house, SocPct(80));
        house.run(60_000);
        if power_cut {
            house.power_cut(3_600_000, 0, 0);
        } else {
            house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
            let settings = house.h.ch.settings();
            house.h.restart_nova(settings);
        }
        run_until(&mut house, START_MS, |house| vehicle(house) == Some(false));
        house.run(START_MS);
        plug(&mut house, true);
        let waited = limit(&house).expect("still in force");
        assert_eq!((waited.value, waited.reached), (SocPct(80), false));
        house.run(60_000);
        house.car_tells(SOC, "80");
        assert!(reached(&house));
        house.stays_asleep(60_000);
    }
}

/// Reached, the limit survives a cut with the car there, without its value.
#[test]
fn a_reached_vehicle_limit_survives_a_power_cut() {
    let mut house = stopped_at_eighty();
    house.power_cut(3_600_000, 0, 0);
    house.stays_asleep(600_000);
    assert!(reached(&house));
    changes_nothing(&mut house, SocPct(80));
}
