//! Spec `session-limits` on the charger, one test per scenario (change `m2-session-limits`, group
//! 1). Every frame also meets the oracles of `charger_support`, the one of `charger_support::limit`
//! included. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{controller, option_on, House, Sun};
use charger_support::{by_nova, config};
use evse_core::charger::{
    ChargeStatus, ChargerConfig, Command, LimitValue, Mode, PauseCause, Rejected, SessionLimitView,
};
use evse_core::constraints::Gate;
use rapi::link::Health;
use LimitValue::{DurationS, EnergyWh};

const BY_GATE: ChargeStatus = by_nova(PauseCause::Gate);
const BY_USER: ChargeStatus = by_nova(PauseCause::UserPause);
const NJ_PER_WH: u64 = 3_600_000_000_000;

/// 32 A on three phases, 22 kW, for a minute, the vehicle shown by the EV-connected flag too.
fn charging() -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    let mut house = House::with(cfg, option_on(), Mode::Normal, Sun::Spare(25_000), ctl);
    house.start();
    house.run(60_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    house
}

fn set(house: &mut House, value: LimitValue) {
    house.command(Command::SetSessionLimit(value));
}

fn view(house: &House) -> SessionLimitView {
    house.h.ch.session_limit().expect("a session limit")
}

fn reached(house: &House) -> bool {
    house.h.ch.session_limit().is_some_and(|v| v.limit.reached)
}

fn closed(house: &House) -> Vec<Gate> {
    house.h.ch.state(house.h.now).closed.iter().collect()
}

fn rev(house: &House) -> u32 {
    house.h.ch.state(house.h.now).settings_rev
}

/// The energy of the session, by the counters.
fn session_wh(house: &House) -> u64 {
    let c = house.h.ch.state(house.h.now).energy;
    (c.energy_nj - c.at_plug_in.map_or(0, |at| at.0)) / NJ_PER_WH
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

/// The time and the frame count just before the limit was reached.
fn run_until_reached(house: &mut House, max_ms: u64) -> usize {
    let end = house.h.now + max_ms;
    loop {
        let from = house.h.sent.len();
        house.run(500);
        if reached(house) {
            return from;
        }
        assert!(house.h.now < end, "not reached within {max_ms} ms");
    }
}

fn unplug(house: &mut House) {
    house.plug(false);
    run_until(house, 15_000, |house| vehicle(house) == Some(false));
}

fn plug_in(house: &mut House) {
    house.plug(true);
    run_until(house, 15_000, |house| vehicle(house) == Some(true));
}

// ---- One session limit at a time ----------------------------------------------------------------

#[test]
fn scenario_energy_replaces_time() {
    let mut house = charging();
    set(&mut house, DurationS(7_200));
    run_until(&mut house, 1_810_000, |house| view(house).used == 1_800);
    set(&mut house, EnergyWh(10_000));
    let v = view(&house);
    assert_eq!((v.limit.value, v.used), (EnergyWh(10_000), 0));
}

#[test]
fn scenario_out_of_range() {
    let time = Rejected::DurationOutOfRange {
        min_s: 300,
        max_s: 86_400,
    };
    let energy = Rejected::EnergyOutOfRange {
        min_wh: 1_000,
        max_wh: 200_000,
    };
    let mut house = charging();
    set(&mut house, EnergyWh(10_000));
    house.run(60_000);
    let before = (house.h.ch.session_limit(), rev(&house));
    for (value, refused) in [
        (DurationS(200), time),
        (DurationS(299), time),
        (DurationS(86_401), time),
        (EnergyWh(0), energy),
        (EnergyWh(999), energy),
        (EnergyWh(200_001), energy),
        (EnergyWh(250_000), energy),
    ] {
        let r = house.h.command(Command::SetSessionLimit(value));
        assert_eq!(r, Err(refused), "{value:?}");
        assert_eq!((house.h.ch.session_limit(), rev(&house)), before);
    }
    for value in [
        DurationS(300),
        DurationS(86_400),
        EnergyWh(1_000),
        EnergyWh(200_000),
    ] {
        set(&mut house, value);
        assert_eq!(view(&house).limit.value, value);
    }
}

#[test]
fn scenario_set_during_a_user_pause() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(60_000);
    set(&mut house, DurationS(7_200));
    assert_eq!(view(&house).limit.value, DurationS(7_200));
    house.stays_asleep(300_000);
    assert_eq!(house.h.status(), BY_USER);
}

// ---- The limit counts charging from when it is set ----------------------------------------------

#[test]
fn scenario_set_during_a_charge() {
    let mut house = charging();
    run_until(&mut house, 1_200_000, |house| session_wh(house) >= 6_000);
    let from = session_wh(&house);
    assert!(from <= 6_010, "{from}");
    set(&mut house, EnergyWh(10_000));
    run_until_reached(&mut house, 2_000_000);
    let at = session_wh(&house) - from;
    assert!((9_999..=10_010).contains(&at), "{at} Wh");
    house.stays_asleep(300_000);
}

#[test]
fn scenario_pause_during_the_limit() {
    let mut house = charging();
    set(&mut house, DurationS(7_200));
    run_until(&mut house, 3_610_000, |house| view(house).used == 3_600);
    house.command(Command::Pause);
    house.run(1_800_000);
    assert!(view(&house).used <= 3_602, "{:?}", view(&house));
    house.command(Command::Resume);
    run_until(&mut house, 5_000, |house| house.h.ctl.state == 0x03);
    let resumed = house.h.now;
    run_until_reached(&mut house, 3_700_000);
    let charged = house.h.now - resumed;
    assert!(charged.abs_diff(3_600_000) <= 5_000, "{charged} ms");
}

#[test]
fn scenario_set_before_plug_in() {
    let mut house = charging();
    run_until(&mut house, 2_500_000, |house| session_wh(house) >= 12_400);
    unplug(&mut house);
    set(&mut house, EnergyWh(10_000));
    house.run_with(3_600_000, |house| {
        assert_eq!(view(house).used, 0);
        assert!(!reached(house));
    });
    plug_in(&mut house);
    assert!(view(&house).used <= 1);
    let plugged = house.h.now;
    run_until_reached(&mut house, 2_000_000);
    // 10 kWh at 22,080 W.
    let charged = house.h.now - plugged;
    assert!(charged.abs_diff(1_630_435) <= 5_000, "{charged} ms");
    assert!((10_000..=10_010).contains(&session_wh(&house)));
}

#[test]
fn scenario_link_lost_during_the_limit() {
    let mut house = charging();
    set(&mut house, DurationS(3_600));
    house.run(600_000);
    house.h.ctl.mute = true;
    run_until(&mut house, 60_000, |house| house.h.health() == Health::Down);
    let down = view(&house).used;
    house.run(600_000);
    assert_eq!(view(&house).used, down);
    house.h.ctl.mute = false;
    run_until(&mut house, 60_000, |house| house.h.health() == Health::Up);
    assert_eq!(view(&house).used, down);
    let up = house.h.now;
    run_until_reached(&mut house, 3_600_000);
    let charged = house.h.now - up;
    let left = u64::from(3_600 - down) * 1_000;
    assert!(charged.abs_diff(left) <= 5_000, "{charged} ms, {left} left");
}

// ---- A reached limit pauses the charge ----------------------------------------------------------

#[test]
fn scenario_time_reached() {
    let mut house = charging();
    house.command(Command::SetPermanentLimit { limit_ma: 16_000 });
    set(&mut house, DurationS(7_200));
    let permitted = house.h.ch.state(house.h.now).permitted_ma;
    run_until(&mut house, 7_250_000, |house| view(house).used >= 7_198);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    assert!(closed(&house).is_empty());
    let from = run_until_reached(&mut house, 5_000);
    assert_eq!(house.h.control_frames_from(from).first(), Some(&"FS"));
    assert_eq!(house.h.status(), BY_GATE);
    assert_eq!(closed(&house), [Gate::SessionLimit]);
    assert_eq!(view(&house).used, 7_200);
    let state = house.h.ch.state(house.h.now);
    assert_eq!(state.permitted_ma, permitted, "no current is changed");
    house.stays_asleep(3_600_000);
    assert_eq!(house.h.status(), BY_GATE);
}

/// Reached on 1 kWh.
fn stopped_by_the_limit() -> House {
    let mut house = charging();
    set(&mut house, EnergyWh(1_000));
    run_until_reached(&mut house, 200_000);
    house.run(1_000);
    assert_eq!(house.h.status(), BY_GATE);
    house
}

#[test]
fn scenario_controller_wakes_by_itself() {
    let mut house = stopped_by_the_limit();
    house.run(120_000);
    let from = house.h.sent.len();
    let woken = house.h.now;
    let at = house.h.ctl.wake_by_itself(woken);
    assert_eq!(house.h.ctl.state, 0x03);
    house.h.inject(&at);
    house.run(1_000);
    let sleep = house.h.index_of(from, "FS").expect("no $FS");
    assert!(house.h.sent[sleep].at_ms <= woken + 1_000);
    house.stays_asleep(300_000);
    assert_eq!(closed(&house), [Gate::SessionLimit]);
}

#[test]
fn scenario_other_gates() {
    let mut house = stopped_by_the_limit();
    house.h.ctl.mute = true;
    house.run(60_000);
    let gates = closed(&house);
    assert!(gates.contains(&Gate::HeartbeatUnavailable));
    assert!(gates.contains(&Gate::SessionLimit));
    house.h.ctl.mute = false;
    house.stays_asleep(600_000);
    assert_eq!(closed(&house), [Gate::SessionLimit]);
    assert_eq!(house.h.status(), BY_GATE);
}

// ---- charge-control: User settings boundary -----------------------------------------------------

#[test]
fn scenario_counting_is_not_a_settings_change() {
    let mut house = charging();
    let before = rev(&house);
    set(&mut house, EnergyWh(6_000));
    let set_rev = rev(&house);
    assert_eq!(set_rev, before + 1);
    let events = house.h.settings_events();
    run_until(&mut house, 1_000_000, |house| view(house).used >= 5_000);
    assert_eq!(rev(&house), set_rev);
    assert_eq!(house.h.settings_events(), events);
    run_until_reached(&mut house, 200_000);
    assert_eq!(rev(&house), set_rev + 1, "reached is one");
    house.run(300_000);
    assert_eq!(rev(&house), set_rev + 1);
    house.command(Command::ClearSessionLimit);
    assert_eq!(rev(&house), set_rev + 2);
    house.command(Command::ClearSessionLimit);
    assert_eq!(rev(&house), set_rev + 2, "none to remove");
}
