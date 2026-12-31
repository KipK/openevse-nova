//! Spec `session-limits` on the charger, one test per scenario (change `m2-session-limits`, group
//! 1). Every frame also meets the oracles of `charger_support`, the one of `charger_support::limit`
//! included. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{controller, option_on, House, Sun};
use charger_support::{by_nova, config, BY_USER};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, LimitValue, Mode, PauseCause,
    Rejected, SessionLimitView,
};
use evse_core::constraints::Gate;
use rapi::link::Health;
use LimitValue::{DurationS, EnergyWh};

const BY_GATE: ChargeStatus = by_nova(PauseCause::Gate);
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

/// Spec `charge-control`, "Unplugged after a reached limit" (change `m5-plug-visible`).
#[test]
fn scenario_unplugged_after_a_reached_limit() {
    let mut house = charging();
    set(&mut house, EnergyWh(1_000));
    run_until_reached(&mut house, 600_000);
    house.run(60_000);
    assert_eq!(house.h.status(), BY_GATE);
    unplug(&mut house);
    run_until(&mut house, 1_000, |house| {
        house.h.status() == ChargeStatus::Disconnected
    });
    assert_eq!(house.h.ch.state(house.h.now).resume_at_ms, None);
    // Before the controller wakes: Nova still holds its own pause, and hands it over.
    assert_eq!(house.h.ctl.state, 0xFE);
    assert!(house.h.ch.own_pause_to_hand_over());
    // A car plugged in again before the end of that pause is a paused car.
    plug_in(&mut house);
    if house.h.ctl.state == 0xFE {
        assert!(matches!(house.h.status(), ChargeStatus::Paused { .. }));
    }
}

/// Spec `charge-control`, "Unplugged in mode Off or during a user pause".
#[test]
fn scenario_unplugged_during_a_chosen_pause() {
    for (command, status) in [
        (Command::Pause, BY_USER),
        (Command::SetMode(Mode::Off), by_nova(PauseCause::ModeOff)),
    ] {
        let mut house = charging();
        house.command(command);
        house.run(60_000);
        unplug(&mut house);
        house.run(1_000);
        assert_eq!(house.h.status(), status);
    }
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

// ---- Unplugging ends the limit -------------------------------------------------------------------

#[test]
fn scenario_next_car() {
    for (sleeping_controller_wakes, gap_ms) in [(true, 60_000), (false, 0)] {
        let mut house = stopped_by_the_limit();
        house.run(120_000);
        let from = house.h.sent.len();
        let before = (rev(&house), house.h.settings_events());
        unplug(&mut house);
        let gone = house.h.now;
        assert_eq!(house.h.ch.session_limit(), None);
        let after = (rev(&house), house.h.settings_events());
        assert_eq!(after, (before.0 + 1, before.1 + 1));
        assert!(closed(&house).is_empty());
        house.run(gap_ms);
        assert_eq!(house.wakes(from) == 1, sleeping_controller_wakes);
        plug_in(&mut house);
        house.starts_once(from, 60_000);
        assert!(
            house.first_wake(from).unwrap() >= gone + 30_000,
            "the dwell"
        );
        house.run(600_000);
        assert_eq!(house.h.status(), ChargeStatus::Charging, "with no limit");
    }
}

#[test]
fn scenario_limit_not_reached() {
    let mut house = charging();
    set(&mut house, EnergyWh(10_000));
    run_until(&mut house, 700_000, |house| view(house).used >= 4_000);
    unplug(&mut house);
    assert_eq!(house.h.ch.session_limit(), None);
    plug_in(&mut house);
    house.run(3_600_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
}

/// Charging, then asleep with the limit reached.
#[test]
fn scenario_one_reading_without_a_vehicle() {
    let mut house = charging();
    set(&mut house, EnergyWh(10_000));
    house.run(60_000);
    let used = view(&house).used;
    house.plug(false);
    house.plug(true);
    house.run(60_000);
    assert!(view(&house).used > used);

    let mut house = stopped_by_the_limit();
    house.run(120_000);
    for there in [false, true] {
        house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
        let at = house.h.ctl.at_line();
        house.h.inject(&at);
    }
    house.stays_asleep(300_000);
    assert!(reached(&house));
}

/// Until the lock is released, the state shows "no vehicle"; the limit follows the debounced
/// presence, which skips those readings (design D4).
#[test]
fn a_boot_locked_controller_does_not_end_the_limit() {
    let mut house = stopped_by_the_limit();
    house.run(120_000);
    house.reboot();
    let connected = |house: &House| house.h.ch.state(house.h.now).vehicle_connected;
    let mut hidden = 0;
    while house.h.unlocks.is_empty() {
        house.stays_asleep(100);
        hidden += u32::from(connected(&house) == Some(false));
        assert_eq!(vehicle(&house), Some(true));
        assert!(reached(&house));
    }
    assert!(hidden > 0, "never read locked and asleep");
    house.stays_asleep(600_000);
    assert_eq!(connected(&house), Some(true));
    assert!(reached(&house));
}

// ---- Removing or replacing a reached limit reopens its gate ---------------------------------------

#[test]
fn scenario_ten_more_kilowatt_hours() {
    let mut house = charging();
    set(&mut house, EnergyWh(10_000));
    run_until_reached(&mut house, 2_000_000);
    house.run(120_000);
    let session = session_wh(&house);
    let from = house.h.sent.len();
    let replaced = house.h.now;
    set(&mut house, EnergyWh(10_000));
    assert_eq!(view(&house).used, 0);
    assert!(closed(&house).is_empty());
    house.starts_once(from, 40_000);
    assert!(house.first_wake(from).unwrap() >= replaced + 30_000);
    run_until_reached(&mut house, 2_000_000);
    let more = session_wh(&house) - session;
    assert!((9_999..=10_010).contains(&more), "{more} Wh");
    house.stays_asleep(300_000);
}

#[test]
fn a_reached_limit_that_is_removed_reopens_its_gate() {
    let mut house = stopped_by_the_limit();
    house.run(120_000);
    let from = house.h.sent.len();
    let removed = house.h.now;
    house.command(Command::ClearSessionLimit);
    house.starts_once(from, 40_000);
    assert!(house.first_wake(from).unwrap() >= removed + 30_000);
}

#[test]
fn scenario_removed_while_the_user_paused() {
    let mut house = stopped_by_the_limit();
    house.command(Command::Pause);
    house.run(60_000);
    house.command(Command::ClearSessionLimit);
    assert_eq!(house.h.ch.session_limit(), None);
    house.stays_asleep(600_000);
    assert_eq!(house.h.status(), BY_USER);
}

// ---- A resume ends a reached limit ---------------------------------------------------------------

/// What a short press did.
fn press(house: &mut House) -> ButtonAction {
    let from = house.h.events.len();
    house.press();
    let mut actions = house.h.events[from..].iter().filter_map(|e| match e.kind {
        EventKind::Button { action, .. } => Some(action),
        _ => None,
    });
    actions.next().expect("no button event")
}

/// The charge goes on from the frame `from` on, and no limit stops it.
fn goes_on_without_limit(house: &mut House, from: usize) {
    assert_eq!(house.h.ch.session_limit(), None);
    assert!(closed(house).is_empty());
    house.starts_once(from, 0);
    house.run(3_600_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
}

/// "Resume without limit", and charge-control "Resume with only the session limit reached".
#[test]
fn scenario_resume_without_limit() {
    let mut house = stopped_by_the_limit();
    house.run(31_000);
    let (from, now) = (house.h.sent.len(), house.h.now);
    house.command(Command::Resume);
    assert_eq!(house.first_wake(from), Some(now), "without the dwell");
    goes_on_without_limit(&mut house, from);
}

#[test]
fn scenario_short_press() {
    let mut house = stopped_by_the_limit();
    house.run(31_000);
    let from = house.h.sent.len();
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    goes_on_without_limit(&mut house, from);
}

#[test]
fn scenario_resume_too_soon() {
    let mut house = charging();
    set(&mut house, EnergyWh(1_000));
    run_until_reached(&mut house, 200_000);
    let fs = house.h.sent.iter().rfind(|s| s.body == "FS").unwrap().at_ms;
    house.run(fs + 10_000 - house.h.now);
    let before = rev(&house);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::TooSoon { retry_after_s: 20 }));
    assert_eq!(press(&mut house), ButtonAction::ResumeRefusedTooSoon);
    assert!(reached(&house));
    assert_eq!(rev(&house), before);
    house.stays_asleep(300_000);
}

#[test]
fn scenario_resume_with_another_gate_closed() {
    let mut house = stopped_by_the_limit();
    house.h.ctl.mute = true;
    house.run(60_000);
    assert!(closed(&house).contains(&Gate::HeartbeatUnavailable));
    let refused = house.h.command(Command::Resume);
    let Err(Rejected::GateClosed(gates)) = refused else {
        panic!("{refused:?}");
    };
    // The answer that would be given without the limit.
    assert!(gates.contains(Gate::HeartbeatUnavailable));
    assert!(!gates.contains(Gate::SessionLimit));
    assert!(reached(&house));
    house.h.ctl.mute = false;
    house.stays_asleep(300_000);
    assert!(reached(&house));
}

/// Mode Solar, the limit reached in the sun, then the night.
fn stopped_before_the_night() -> House {
    let mut house = charging();
    house.command(Command::SetMode(Mode::Solar));
    house.run(120_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    set(&mut house, EnergyWh(1_000));
    run_until_reached(&mut house, 200_000);
    house.sun(Sun::Spare(-300));
    house.stays_asleep(600_000);
    assert_eq!(closed(&house), [Gate::BelowMinimum, Gate::SessionLimit]);
    house
}

/// The sun comes back and starts the charge.
fn morning_starts(house: &mut House) {
    let from = house.h.sent.len();
    house.sun(Sun::Spare(25_000));
    house.starts_once(from, 110_000);
}

#[test]
fn scenario_resume_at_night_in_mode_solar() {
    for by_press in [false, true] {
        let mut house = stopped_before_the_night();
        if by_press {
            assert_eq!(press(&mut house), ButtonAction::Resumed);
        } else {
            house.command(Command::Resume);
        }
        assert_eq!(house.h.ch.session_limit(), None);
        house.stays_asleep(3_600_000);
        assert_eq!(house.h.status(), BY_GATE);
        assert_eq!(closed(&house), [Gate::BelowMinimum]);
        morning_starts(&mut house);
    }
}

/// The sun alone starts nothing while the limit is reached.
#[test]
fn a_reached_limit_holds_through_the_next_day() {
    let mut house = stopped_before_the_night();
    house.sun(Sun::Spare(25_000));
    house.stays_asleep(600_000);
    assert_eq!(closed(&house), [Gate::SessionLimit]);
}

#[test]
fn scenario_resume_before_the_limit_is_reached() {
    let mut house = charging();
    set(&mut house, DurationS(7_200));
    run_until(&mut house, 3_610_000, |house| view(house).used == 3_600);
    house.command(Command::Pause);
    house.run(60_000);
    let paused = house.h.ch.session_limit();
    assert!(view(&house).used <= 3_602);
    house.command(Command::Resume);
    assert_eq!(house.h.ch.session_limit(), paused);
    run_until_reached(&mut house, 3_610_000);
}

/// The user paused too: one resume ends both, by command and by press, and a stop of the
/// controller's own likewise.
#[test]
fn one_resume_ends_the_limit_and_the_pause_on_top_of_it() {
    for by_press in [false, true] {
        for unexplained in [false, true] {
            let mut house = stopped_by_the_limit();
            if unexplained {
                let awake = house.h.ctl.wake_by_itself(house.h.now);
                let asleep = house
                    .h
                    .ctl
                    .sleep_by_itself(house.h.now, link_support::Cause::Own);
                house.h.ch.handle_bytes(house.h.now, &awake);
                house.h.inject(&asleep);
                assert_eq!(house.h.status(), BY_USER);
            } else {
                house.command(Command::Pause);
            }
            house.run(60_000);
            let from = house.h.sent.len();
            if by_press {
                assert_eq!(press(&mut house), ButtonAction::Resumed);
            } else {
                house.command(Command::Resume);
            }
            goes_on_without_limit(&mut house, from);
        }
    }
}

#[test]
fn leaving_mode_off_ends_a_reached_limit() {
    let mut house = stopped_by_the_limit();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    assert!(reached(&house), "Off itself does not");
    let from = house.h.sent.len();
    house.command(Command::SetMode(Mode::Normal));
    goes_on_without_limit(&mut house, from);

    // At night into mode Solar: the start waits for the sun.
    let mut house = stopped_before_the_night();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.command(Command::SetMode(Mode::Solar));
    assert_eq!(house.h.ch.session_limit(), None);
    house.stays_asleep(600_000);
    morning_starts(&mut house);

    // With another gate closed nothing is resumed, but the limit is over.
    let mut house = stopped_by_the_limit();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.gate(true);
    house.command(Command::SetMode(Mode::Normal));
    assert_eq!(house.h.ch.session_limit(), None);
    house.stays_asleep(60_000);
    let from = house.h.sent.len();
    house.gate(false);
    house.starts_once(from, 40_000);
}

#[test]
fn leaving_mode_off_keeps_a_limit_that_is_not_reached() {
    let mut house = charging();
    set(&mut house, EnergyWh(10_000));
    house.run(600_000);
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    let paused = house.h.ch.session_limit();
    house.command(Command::SetMode(Mode::Normal));
    assert_eq!(house.h.ch.session_limit(), paused);
    assert!(paused.is_some());
}

/// Between two modes that charge, nothing ends the limit.
#[test]
fn a_mode_change_keeps_a_reached_limit() {
    let mut house = stopped_by_the_limit();
    house.run(60_000);
    for mode in [Mode::Solar, Mode::Normal] {
        house.command(Command::SetMode(mode));
        house.stays_asleep(300_000);
        assert!(reached(&house), "{mode:?}");
    }
}

/// The turn that reaches the limit, before its `$FS` is taken.
fn just_reached() -> House {
    let mut house = charging();
    set(&mut house, DurationS(300));
    run_until(&mut house, 310_000, |house| view(house).used >= 298);
    for _ in 0..1_000 {
        while let Some(chunks) = house.h.send_one() {
            for chunk in chunks {
                house.h.receive(&chunk);
            }
            if reached(&house) {
                return house;
            }
        }
        house.h.now += 10;
        house.h.ctl.tick(house.h.now);
        house.h.hand_over_grid();
        house.h.ch.handle_tick(house.h.now);
    }
    panic!("not reached");
}

/// Design, failure modes S3: a resume in the instant of the limit. Before the `$FS` there is
/// nothing to wake; once it left, the minimum off time runs, read or not.
#[test]
fn a_resume_in_the_instant_of_the_limit() {
    let mut house = just_reached();
    let from = house.h.sent.len();
    house.command(Command::Resume);
    assert_eq!(house.h.ch.session_limit(), None);
    house.run(600_000);
    assert!(house.h.control_frames_from(from).is_empty());
    assert_eq!(house.h.status(), ChargeStatus::Charging);

    let mut house = just_reached();
    let answer = house.h.send_one().expect("$FS");
    assert_eq!(house.h.sent.last().unwrap().body, "FS");
    let refused = house.h.ch.command(house.h.now, Command::Resume);
    assert_eq!(refused, Err(Rejected::TooSoon { retry_after_s: 30 }));
    assert!(reached(&house));
    for chunk in answer {
        house.h.receive(&chunk);
    }
    house.stays_asleep(300_000);
}

/// A factory reset takes a press back: the user pause that it ended returns, not the limit (D3).
/// Held, a press ends nothing.
#[test]
fn a_factory_reset_gives_the_user_pause_back_but_not_the_limit() {
    let mut house = stopped_before_the_night();
    house.command(Command::Pause);
    house.run(1_000);
    house.h.hold_local_resume(true);
    assert_eq!(press(&mut house), ButtonAction::ResumeHeld);
    assert!(reached(&house));
    house.h.hold_local_resume(false);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.h.hold_local_resume(true);
    assert_eq!(house.h.status(), BY_USER);
    assert_eq!(house.h.ch.session_limit(), None);
    house.sun(Sun::Spare(25_000));
    house.stays_asleep(600_000);
}

/// Second press at night: "stay paused", as without the limit.
#[test]
fn a_second_press_at_night_pauses_again() {
    let mut house = stopped_before_the_night();
    house.command(Command::Pause);
    house.run(1_000);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.stays_asleep(60_000);
    assert_eq!(press(&mut house), ButtonAction::Paused);
    house.sun(Sun::Spare(25_000));
    house.stays_asleep(600_000);
    assert_eq!(house.h.status(), BY_USER);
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
    let changes = |house: &House| {
        let events = (house.h.settings_events() - events) as u32;
        assert_eq!(events, rev(house) - set_rev);
        events
    };
    run_until_reached(&mut house, 200_000);
    assert_eq!(changes(&house), 1, "reached is one");
    house.run(300_000);
    assert_eq!(changes(&house), 1);
    house.command(Command::Resume);
    assert_eq!(house.h.ch.session_limit(), None);
    assert_eq!(changes(&house), 2, "ended by a resume");
    set(&mut house, EnergyWh(6_000));
    house.command(Command::ClearSessionLimit);
    assert_eq!(changes(&house), 4);
    house.command(Command::ClearSessionLimit);
    assert_eq!(changes(&house), 4, "none to remove");
}
