//! The start by hand of a car (change `m5-manual-start`, group 1): spec `manual-start`, one test per
//! scenario of the core. Oracles: the frames, the fake controller, and the model of
//! `charger_support::manual`, which also judges every start and every frame. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{House, Sun};
use charger_support::week::{
    afternoon, at, car, cut_the_link, fault, fe, mend_the_link, night, no_heartbeat, plug,
    presence, press, shed, update, DAY, HEAVY, NIGHT,
};
use charger_support::BY_USER;
use evse_core::charger::{
    ButtonAction, Command, LimitValue, Mode, Rejected, TapEffect, WakeOptions, HANDOVER_MAX_MS,
    MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use evse_core::schedule::Schedule;
use link_support::{FakeController, FrontButton, Override};

const RESUME: Command = Command::Resume;
/// Past the minimum off time and the readings after it.
const RESTED_MS: u64 = MIN_OFF_MS + 5_000;
/// The resume dwell and the off time, whichever ends last.
const BACK_MS: u64 = 75_000;
const UNSEEN_MS: u64 = 60_000;
const HOUR_MS: u64 = 3_600_000;
const NOON: (u64, u64, u64) = (0, 12, 0);

fn refused(gates: &[Gate]) -> Rejected {
    let mut closed = Gates::NONE;
    for gate in gates {
        closed.insert(*gate);
    }
    Rejected::GateClosed(closed)
}

/// The controller of [`car`] without a car.
fn alone() -> FakeController {
    let mut ctl = car();
    ctl.state = 0x01;
    ctl.awake_state = 0x01;
    ctl
}

/// Its button acts on it, whatever Nova asks: Nova then never releases the boot lock in a pause.
fn keeps_its_button(mut ctl: FakeController) -> FakeController {
    ctl.button = FrontButton::Kept;
    ctl
}

/// No car, and the option turned on since.
fn empty_with(ctl: FakeController, mode: Mode, schedule: Schedule, sun: Sun) -> House {
    let (day, hour, minute) = NOON;
    let mut house = House::with_schedule(ctl, mode, schedule, sun, Some(at(day, hour, minute)));
    house.h.set_manual_start(true);
    house.run(40_000);
    assert_eq!(presence(&house), Some(false));
    house
}

fn empty_of(ctl: FakeController) -> House {
    let house = empty_with(ctl, Mode::Normal, night(), DAY);
    waits(&house);
    house
}

fn empty() -> House {
    empty_of(alone())
}

/// A car plugged in waits, for longer than the minimum off time.
fn waiting_of(ctl: FakeController) -> House {
    let mut house = empty_of(ctl);
    plug(&mut house, true);
    house.run(RESTED_MS);
    waits(&house);
    house
}

fn waiting() -> House {
    waiting_of(alone())
}

/// Started from the page, charging for a minute.
fn started_of(ctl: FakeController) -> House {
    let mut house = waiting_of(ctl);
    starts_by(&mut house, |house| house.command(RESUME));
    assert!(house.h.ch.start_given());
    house
}

fn started() -> House {
    started_of(alone())
}

/// Started, then no room: asleep by load shedding.
fn started_without_room() -> House {
    let mut house = started();
    no_room(&mut house);
    house.run(60_000);
    assert_eq!(
        (house.closed(), house.h.ctl.state),
        (vec![Gate::BelowMinimum], 0xFE)
    );
    house
}

fn no_room(house: &mut House) {
    shed(house);
    house.sun(HEAVY);
    assert!(house.closed().contains(&Gate::BelowMinimum));
}

/// Only a start is missing, and the relay is open.
fn waits(house: &House) {
    assert_eq!(house.closed(), [Gate::ManualStart]);
    assert_eq!(house.h.ctl.state, 0xFE);
    assert!(!house.h.ch.start_given());
}

fn starts_by(house: &mut House, act: impl FnOnce(&mut House)) {
    let from = house.h.sent.len();
    act(house);
    house.starts_once(from, 1_000);
}

/// The next car waits for a start of its own.
fn the_next_car_waits(house: &mut House) {
    plug(house, false);
    house.run(20_000);
    assert_eq!(presence(house), Some(false));
    let from = house.h.sent.len();
    plug(house, true);
    house.run(BACK_MS);
    assert_eq!(house.wakes(from), 0);
    waits(house);
}

fn fs(house: &House, from: usize) -> usize {
    house.h.count(from, "FS")
}

// ---- A car waits for a start when the option is on -----------------------------------------------

#[test]
fn scenario_option_off() {
    for told in [false, true] {
        let mut house =
            House::with_schedule(alone(), Mode::Normal, night(), DAY, Some(at(0, 12, 0)));
        if told {
            house.h.set_manual_start(false);
        }
        let rev = house.h.ch.state(house.h.now).settings_rev;
        plug(&mut house, true);
        house.run(20_000);
        assert!(house.is_charging());
        plug(&mut house, false);
        house.run(20_000);
        assert!(!house.h.ch.start_given());
        assert_eq!(house.h.ch.state(house.h.now).settings_rev, rev);
    }
}

#[test]
fn scenario_plugged_in() {
    let mut house = empty();
    let from = house.h.sent.len();
    plug(&mut house, true);
    house.run(10 * 60_000);
    assert_eq!(house.wakes(from), 0);
    waits(&house);
}

#[test]
fn scenario_other_modes() {
    let mut solar = empty_with(alone(), Mode::Solar, night(), DAY);
    plug(&mut solar, true);
    solar.run(BACK_MS);
    assert!(solar.is_charging());

    let mut slot = empty_with(alone(), Mode::Scheduled, afternoon(), DAY);
    plug(&mut slot, true);
    slot.run(BACK_MS);
    assert!(slot.is_charging());

    let mut boost = empty_with(alone(), Mode::Scheduled, night(), DAY);
    plug(&mut boost, true);
    boost.run(RESTED_MS);
    assert_eq!(boost.closed(), [Gate::Schedule]);
    starts_by(&mut boost, |house| {
        house.command(Command::Boost { duration_s: None })
    });
    for house in [solar, slot, boost] {
        assert!(!house.h.ch.start_given());
    }
}

/// The harness allows no `$FD`, and the short charge would send a `$FE`.
#[test]
fn scenario_no_short_charge_while_waiting() {
    let mut house = empty();
    house.h.starts.others = WakeOptions {
        wake_vehicle: true,
        short_charge: true,
        manual_start: false,
    };
    house.run(1_000);
    plug(&mut house, true);
    house.stays_asleep(10 * 60_000);
    assert_eq!(house.h.ch.state(house.h.now).vehicle_wake, None);
    waits(&house);
}

#[test]
fn scenario_badge_required() {
    let mut house = empty();
    house.h.set_access(true, false);
    plug(&mut house, true);
    house.run(RESTED_MS);
    assert_eq!(house.closed(), [Gate::Rfid]);
    assert_eq!(house.h.command(RESUME), Err(refused(&[Gate::Rfid])));
    assert_eq!(press(&mut house), {
        let mut closed = Gates::NONE;
        closed.insert(Gate::Rfid);
        ButtonAction::ResumeRefused(closed)
    });
    starts_by(&mut house, |house| {
        assert_eq!(house.h.tap(3), TapEffect::Started);
    });
    assert!(!house.h.ch.start_given());
}

// ---- Only a person's request starts the car --------------------------------------------------------

#[test]
fn scenario_start_from_the_page() {
    let mut house = waiting();
    let from = house.h.sent.len();
    house.command(RESUME);
    assert_eq!(fe(&house, from), 1, "in the same millisecond");
    house.starts_once(from, 1_000);
}

#[test]
fn scenario_front_button() {
    let mut house = waiting();
    starts_by(&mut house, |house| {
        assert_eq!(press(house), ButtonAction::Resumed);
    });
    assert!(house.h.ch.start_given());
    assert_eq!(press(&mut house), ButtonAction::Paused);
    house.run(RESTED_MS);
    assert_eq!(house.h.status(), BY_USER);
    assert!(house.h.ch.start_given(), "kept by a pause");
    starts_by(&mut house, |house| {
        assert_eq!(press(house), ButtonAction::Resumed);
    });
}

#[test]
fn scenario_long_press() {
    let mut house = waiting();
    let at = house.h.ctl.press_button(house.h.now, true);
    house.h.inject(&at);
    house.stays_asleep(BACK_MS);
    waits(&house);
}

#[test]
fn scenario_no_start_in_advance() {
    let mut house = empty();
    let missing = refused(&[Gate::ManualStart]);
    assert_eq!(house.h.command(RESUME), Err(missing));
    let Rejected::GateClosed(closed) = missing else {
        unreachable!()
    };
    assert_eq!(press(&mut house), ButtonAction::ResumeRefused(closed));
    plug(&mut house, true);
    house.stays_asleep(BACK_MS);
    waits(&house);
}

/// Mode Normal has none to start.
#[test]
fn a_boost_gives_no_start() {
    let mut house = waiting();
    let boost = Command::Boost { duration_s: None };
    assert_eq!(house.h.command(boost), Err(Rejected::BoostNotNeeded));
    house.stays_asleep(BACK_MS);
    waits(&house);
}

#[test]
fn scenario_start_under_the_boot_lock() {
    for ctl in [alone(), keeps_its_button(alone())] {
        let mut house = waiting_of(ctl);
        house.power_cut(60_000, 0, 0);
        let (from, back) = (house.h.sent.len(), house.h.now);
        house.run(5_000);
        house.command(RESUME);
        house.starts_once(from, BACK_MS);
        let release = house.h.index_of(from, "SB").expect("the release");
        assert!(house.h.sent[release].at_ms >= back + MIN_OFF_MS);
        assert!(house.h.ch.start_given());
    }
}

#[test]
fn scenario_old_absence_under_the_boot_lock() {
    let mut house = empty_of(keeps_its_button(alone()));
    house.reboot();
    house.plug(true);
    house.run(5_000);
    assert_eq!(presence(&house), Some(false), "from before the reboot");
    let from = house.h.sent.len();
    house.command(RESUME);
    house.starts_once(from, BACK_MS);
}

#[test]
fn scenario_start_without_a_car_under_the_boot_lock() {
    let mut house = empty();
    house.power_cut(60_000, 0, 0);
    house.run(5_000);
    house.command(RESUME);
    assert!(house.closed().is_empty());
    house.run(UNSEEN_MS);
    waits(&house);
    plug(&mut house, true);
    house.stays_asleep(BACK_MS);
    waits(&house);
}

/// A start whose wake has not left, by a press or by the page.
#[test]
fn scenario_press_during_a_factory_reset() {
    for by_press in [false, true] {
        let (mut house, _) = waiting_in_the_off_time();
        if by_press {
            assert_eq!(press(&mut house), ButtonAction::Resumed);
        } else {
            house.command(RESUME);
        }
        assert!(house.closed().is_empty());
        house.h.hold_local_resume(true);
        assert_eq!(house.closed(), [Gate::ManualStart]);
        assert_eq!(
            house.h.command(RESUME),
            Err(refused(&[Gate::ManualStart])),
            "none after the latch"
        );
        house.stays_asleep(BACK_MS);
        waits(&house);
    }
}

#[test]
fn a_press_taken_back_takes_an_earlier_start_with_it() {
    let mut house = started();
    house.command(Command::Pause);
    house.run(RESTED_MS);
    let bytes = house.h.ctl.press_button(house.h.now, false);
    house.h.receive(&bytes);
    assert!(house.h.ch.start_given());
    let from = house.h.sent.len();
    house.h.hold_local_resume(true);
    assert_eq!(fe(&house, from), 0);
    house.run(1_000);
    waits(&house);
    // One that charges is left to the Off of the reset.
    let mut house = started();
    let from = house.h.sent.len();
    house.h.hold_local_resume(true);
    house.run(10_000);
    assert_eq!(fs(&house, from), 0);
}

// ---- A start without a car seen lasts 60 s ---------------------------------------------------------

/// The absence of a car is old, the lock is kept, and load shedding leaves no room.
fn locked_without_room() -> House {
    let mut house = empty_of(keeps_its_button(alone()));
    no_room(&mut house);
    house.reboot();
    house.run(5_000);
    assert!(house.h.ctl.boot_locked);
    house
}

#[test]
fn scenario_empty_charger_during_load_shedding_lock_kept() {
    let mut house = locked_without_room();
    house.command(RESUME);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    house.run(UNSEEN_MS - 1);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    house.run(1);
    assert_eq!(house.closed(), [Gate::BelowMinimum, Gate::ManualStart]);
    house.run(HOUR_MS);
    house.plug(true);
    house.sun(DAY);
    house.stays_asleep(BACK_MS);
    waits(&house);
}

/// Its end is a deadline of its own: nothing else is due then.
#[test]
fn the_end_of_an_unseen_start_is_a_deadline() {
    let mut house = locked_without_room();
    // At no multiple of a poll.
    house.run(237);
    house.command(RESUME);
    let end = house.h.now + UNSEEN_MS;
    house.run(UNSEEN_MS - 1);
    // The refresh of the target is a second after the last turn.
    house.h.ch.handle_tick(house.h.now);
    assert_eq!(house.h.ch.next_deadline_ms(), Some(end));
}

/// The first reading after the 60 s, with no turn in between, does not save the start.
#[test]
fn a_car_seen_too_late_does_not_keep_the_start() {
    for late_ms in [UNSEEN_MS - 1, UNSEEN_MS] {
        let mut house = locked_without_room();
        house.command(RESUME);
        house.h.now += late_ms;
        house.h.ctl.boot_locked = false;
        house.h.ctl.awake_state = 0x03;
        let line = house.h.ctl.at_line();
        house.h.ch.handle_bytes(house.h.now, &line);
        assert_eq!(house.h.ch.start_given(), late_ms < UNSEEN_MS);
    }
}

#[test]
fn a_later_resume_does_not_extend_an_unseen_start() {
    let mut house = locked_without_room();
    house.command(RESUME);
    house.run(50_000);
    let again = house.h.command(RESUME);
    assert_eq!(again, Err(refused(&[Gate::BelowMinimum])));
    house.run(10_000);
    assert!(house.closed().contains(&Gate::ManualStart));
}

#[test]
fn scenario_room_lost_right_after_the_start() {
    let mut house = empty_of(keeps_its_button(alone()));
    house.power_cut(60_000, 0, 0);
    house.run(5_000);
    house.command(RESUME);
    assert!(house.closed().is_empty());
    no_room(&mut house);
    house.run(UNSEEN_MS);
    assert!(house.h.ctl.boot_locked);
    assert_eq!(house.closed(), [Gate::BelowMinimum, Gate::ManualStart]);
}

#[test]
fn scenario_car_that_left_under_a_kept_lock() {
    let mut house = waiting_of(keeps_its_button(alone()));
    no_room(&mut house);
    house.reboot();
    house.run(5_000);
    house.plug(false);
    house.run(60_000);
    assert_eq!(presence(&house), Some(true), "of the car that left");
    house.command(RESUME);
    assert!(!house.h.ch.start_given());
    house.run(UNSEEN_MS + HOUR_MS);
    house.plug(true);
    house.sun(DAY);
    house.stays_asleep(BACK_MS);
    waits(&house);
}

#[test]
fn scenario_option_turned_on_during_a_link_cut() {
    let mut house = House::with_schedule(car(), Mode::Normal, night(), DAY, Some(at(0, 12, 0)));
    house.run(60_000);
    assert!(house.is_charging());
    let from = house.h.sent.len();
    cut_the_link(&mut house);
    house.h.set_manual_start(true);
    house.run(5 * 60_000);
    mend_the_link(&mut house);
    house.run(60_000);
    assert!(house.is_charging() && house.h.ch.start_given());
    assert_eq!(fs(&house, from), 0);
}

#[test]
fn scenario_power_back_during_load_shedding_with_the_lock_kept() {
    let mut house = started_of(keeps_its_button(alone()));
    no_room(&mut house);
    house.power_cut(60_000, 0, 0);
    house.run(3 * UNSEEN_MS);
    assert!(house.h.ctl.boot_locked);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, BACK_MS);
}

#[test]
fn scenario_car_seen_in_time() {
    let mut house = waiting();
    house.power_cut(60_000, 0, 0);
    let (from, back) = (house.h.sent.len(), house.h.now);
    house.run(5_000);
    house.command(RESUME);
    assert!(!house.h.ch.start_given(), "not stored before a car is seen");
    house.starts_once(from, BACK_MS);
    house.run(back + 2 * UNSEEN_MS - house.h.now);
    assert!(house.is_charging() && house.h.ch.start_given());
}

#[test]
fn scenario_car_exchanged_under_a_kept_lock() {
    let mut house = started_of(keeps_its_button(alone()));
    no_room(&mut house);
    house.reboot();
    house.run(10_000);
    house.plug(false);
    house.run(60_000);
    house.plug(true);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, BACK_MS);
    the_next_car_waits(&mut house);
}

// ---- A start waits for what ends by itself -------------------------------------------------------

#[test]
fn scenario_start_during_load_shedding() {
    let mut house = waiting();
    no_room(&mut house);
    let both = [Gate::BelowMinimum, Gate::ManualStart];
    assert_eq!(house.closed(), both);
    let caps = |house: &House| house.h.ch.state(house.h.now).caps;
    let before = caps(&house);
    house.command(RESUME);
    assert_eq!((house.closed(), caps(&house)), (vec![both[0]], before));
    house.stays_asleep(HOUR_MS);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, BACK_MS);
}

/// A car that comes after the relay opened.
fn waiting_in_the_off_time() -> (House, u64) {
    let mut house = started();
    let from = house.h.sent.len();
    plug(&mut house, false);
    house.until_it(20_000, |house| fs(house, from) == 1);
    let off_ms = house.h.now;
    plug(&mut house, true);
    house.run(10_000);
    assert_eq!(house.closed(), [Gate::ManualStart]);
    (house, off_ms + MIN_OFF_MS)
}

#[test]
fn scenario_start_inside_the_minimum_off_time() {
    let (mut house, end_ms) = waiting_in_the_off_time();
    let from = house.h.sent.len();
    house.command(RESUME);
    let state = house.h.ch.state(house.h.now);
    assert_eq!(state.resume_at_ms, Some(end_ms));
    house.starts_once(from, BACK_MS);
    assert_eq!(house.first_wake(from), Some(end_ms));
}

#[test]
fn scenario_start_with_a_fault_or_any_further_gate() {
    let cases = [
        (fault as fn(&mut House, bool), Gate::ControllerFault),
        (no_heartbeat, Gate::HeartbeatUnavailable),
        (update, Gate::FirmwareUpdate),
        (
            |house, closed| house.gate(closed),
            Gate::InstallerConfigInvalid,
        ),
    ];
    for (close, gate) in cases {
        let mut house = waiting();
        close(&mut house, true);
        house.run(1_000);
        let closed = house.closed();
        assert!(closed.contains(&gate) && closed.contains(&Gate::ManualStart));
        assert!(
            matches!(house.h.command(RESUME), Err(Rejected::GateClosed(gates)) if gates.contains(gate))
        );
        assert!(!house.h.starts.is_given());
        close(&mut house, false);
        house.run(10_000);
        house.stays_asleep(BACK_MS);
        waits(&house);
    }
}

#[test]
fn a_start_is_refused_in_off_and_on_a_disabled_controller() {
    let mut house = waiting();
    house.command(Command::SetMode(Mode::Off));
    assert_eq!(house.h.command(RESUME), Err(Rejected::ModeOff));
    assert_eq!(press(&mut house), ButtonAction::IgnoredModeOff);
    house.command(Command::SetMode(Mode::Normal));
    waits(&house);
    house.h.ctl.state = 0xFF;
    let line = house.h.ctl.at_line();
    house.h.inject(&line);
    assert_eq!(house.h.command(RESUME), Err(Rejected::ControllerDisabled));
    assert_eq!(house.closed(), [Gate::ManualStart]);
}

#[test]
fn scenario_start_twice() {
    let mut house = waiting();
    let from = house.h.sent.len();
    house.command(RESUME);
    house.run(500);
    house.command(RESUME);
    house.starts_once(from, 1_000);
}

#[test]
fn scenario_start_again_while_the_first_one_waits() {
    let (mut house, end_ms) = waiting_in_the_off_time();
    let from = house.h.sent.len();
    house.command(RESUME);
    let retry_after_s = u32::try_from((end_ms - house.h.now).div_ceil(1_000)).unwrap();
    let too_soon = Rejected::TooSoon { retry_after_s };
    assert_eq!(house.h.command(RESUME), Err(too_soon));
    assert_eq!(press(&mut house), ButtonAction::ResumeRefusedTooSoon);
    house.starts_once(from, BACK_MS);

    let mut house = waiting();
    no_room(&mut house);
    house.command(RESUME);
    let no_current = refused(&[Gate::BelowMinimum]);
    assert_eq!(house.h.command(RESUME), Err(no_current));
    assert!(house.h.ch.start_given());
}

#[test]
fn scenario_pause_while_the_start_waits() {
    let (mut house, _) = waiting_in_the_off_time();
    house.command(RESUME);
    house.run(1_000);
    house.command(Command::Pause);
    house.stays_asleep(BACK_MS);
    assert!(house.closed().is_empty() && house.h.ch.start_given());
    starts_by(&mut house, |house| house.command(RESUME));
}

/// A limit reached in a slot, by a car never started.
#[test]
fn scenario_limit_reached() {
    let mut house = empty_with(alone(), Mode::Scheduled, afternoon(), DAY);
    plug(&mut house, true);
    house.run(BACK_MS);
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    house.until_it(600_000, |house| {
        house.closed().contains(&Gate::SessionLimit)
    });
    house.run(RESTED_MS);
    house.command(Command::SetMode(Mode::Normal));
    assert_eq!(house.closed(), [Gate::SessionLimit, Gate::ManualStart]);
    starts_by(&mut house, |house| house.command(RESUME));
    assert!(house.h.ch.session_limit().is_none());
}

// ---- The start lasts until the car is unplugged --------------------------------------------------

#[test]
fn scenario_next_car() {
    the_next_car_waits(&mut started());
    // Gone while Nova only waits for the current.
    let mut house = started_without_room();
    plug(&mut house, false);
    house.run(20_000);
    house.sun(DAY);
    the_next_car_waits(&mut house);
}

#[test]
fn scenario_link_cut() {
    let mut house = started();
    cut_the_link(&mut house);
    house.run(60_000);
    mend_the_link(&mut house);
    house.run(BACK_MS);
    assert!(house.is_charging() && house.h.ch.start_given());
}

#[test]
fn scenario_link_cut_while_waiting() {
    let mut house = waiting();
    let from = house.h.sent.len();
    house.link_flap();
    house.run(BACK_MS);
    assert_eq!(house.wakes(from), 0);
    waits(&house);
}

#[test]
fn scenario_one_reading_without_a_car() {
    let mut house = started();
    let from = house.h.sent.len();
    plug(&mut house, false);
    plug(&mut house, true);
    house.run(20_000);
    assert!(house.is_charging() && house.h.ch.start_given());
    assert_eq!(fs(&house, from), 0);
}

#[test]
fn scenario_controller_reboot() {
    let mut house = started();
    let from = house.h.sent.len();
    house.reboot();
    house.starts_once(from, BACK_MS);
    assert!(house.h.ch.start_given());
}

#[test]
fn a_fault_and_an_old_state_end_no_start() {
    let mut house = started();
    fault(&mut house, true);
    house.run(60_000);
    fault(&mut house, false);
    house.run(BACK_MS);
    assert!(house.is_charging() && house.h.ch.start_given());
    charger_support::week::let_the_state_get_old(&mut house);
    assert!(house.h.ch.start_given());
}

#[test]
fn scenario_through_another_mode() {
    let mut house = started();
    house.sun(NIGHT);
    house.command(Command::SetMode(Mode::Solar));
    house.run(20 * 60_000);
    assert_eq!(house.h.ctl.state, 0xFE);
    let from = house.h.sent.len();
    house.command(Command::SetMode(Mode::Normal));
    house.starts_once(from, BACK_MS);
}

// ---- A started charge survives a restart, a waiting car keeps waiting ----------------------------

#[test]
fn scenario_power_cut_during_a_started_charge() {
    let mut house = started();
    house.power_cut(60_000, 0, 0);
    let (from, back) = (house.h.sent.len(), house.h.now);
    house.starts_once(from, BACK_MS);
    assert!(house.first_wake(from).unwrap() >= back + MIN_OFF_MS);
}

#[test]
fn scenario_power_cut_while_waiting() {
    let mut house = waiting();
    let from = house.h.sent.len();
    house.power_cut(60_000, 0, 0);
    assert_eq!(house.closed(), [Gate::ManualStart]);
    house.run(10 * 60_000);
    let frames = house.h.control_frames_from(from);
    let sleep = frames.iter().position(|f| *f == "FS").expect("a pause");
    let unlock = frames.iter().position(|f| *f == "SB").expect("a release");
    assert!(sleep < unlock && !frames.contains(&"FE"), "{frames:?}");
    waits(&house);
    starts_by(&mut house, |house| house.command(RESUME));

    // Before the lock is released too.
    let mut house = waiting();
    house.power_cut(60_000, 0, 0);
    house.run(2_000);
    let from = house.h.sent.len();
    house.command(RESUME);
    house.starts_once(from, BACK_MS);
}

/// The first resolution closes the gate, whatever comes first.
#[test]
fn a_waiting_car_waits_from_the_first_moment() {
    use evse_core::charger::{Charger, RfidPolicy};
    let options = WakeOptions {
        manual_start: true,
        ..WakeOptions::default()
    };
    let closed = |start: bool, options_last: bool| {
        let mut ch = Charger::new(charger_support::config(), charger_support::normal(16_000));
        ch.restore_start(start);
        if !options_last {
            ch.set_wake_options(options);
        }
        ch.restore_rfid(RfidPolicy::FREE);
        if options_last {
            ch.set_wake_options(options);
        }
        ch.state(0).closed.contains(Gate::ManualStart)
    };
    for options_last in [false, true] {
        assert!(closed(false, options_last));
        assert!(!closed(true, options_last));
    }
}

#[test]
fn scenario_unplugged_during_the_cut() {
    let mut house = started();
    house.plug(false);
    house.h.starts.stored_instead = Some(true);
    house.power_cut(60_000, 0, 0);
    assert!(house.h.ch.start_given());
    house.run(BACK_MS);
    assert!(!house.h.ch.start_given());
    the_next_car_waits(&mut house);
}

#[test]
fn scenario_cut_before_the_start_is_stored() {
    let mut house = waiting();
    house.command(RESUME);
    house.h.starts.stored_instead = Some(false);
    house.power_cut(60_000, 0, 0);
    house.run(BACK_MS);
    waits(&house);
    starts_by(&mut house, |house| house.command(RESUME));
}

#[test]
fn scenario_power_cut_in_off() {
    let mut house = started();
    house.command(Command::SetMode(Mode::Off));
    house.power_cut(60_000, 0, 0);
    house.run(1_000);
    house.stays_asleep(10 * 60_000);
    assert!(house.h.ch.start_given());
}

// ---- A dip that restarts only Nova does not hold a started charge ----------------------------------

#[test]
fn scenario_dip_during_a_load_shedding_stop() {
    let mut house = started_without_room();
    house.dip();
    house.run(30_000);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, BACK_MS);
    assert_eq!(fe(&house, from), 1);
}

#[test]
fn scenario_dip_after_a_cut_under_the_boot_lock() {
    let mut house = started();
    no_room(&mut house);
    house.power_cut(60_000, 0, 0);
    house.run(10_000);
    assert!(house.h.ctl.boot_locked && house.h.ctl.state == 0xFE);
    house.dip();
    house.run(5_000);
    assert!(house.h.cov.handover_applied && house.h.ctl.boot_locked);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, BACK_MS);
}

/// Held as a user pause: no wake until a resume.
fn held_until_a_resume(house: &mut House) {
    assert_eq!(house.h.status(), BY_USER);
    house.sun(DAY);
    house.stays_asleep(5 * 60_000);
    assert_eq!(house.h.status(), BY_USER);
    let from = house.h.sent.len();
    house.command(RESUME);
    assert_eq!(fe(house, from), 1);
}

#[test]
fn scenario_delay_timer_on_no_boot_lock() {
    let mut ctl = alone();
    ctl.boot_lock_enabled = false;
    let mut house = started_of(ctl);
    no_room(&mut house);
    // Early: the `$AT` that tells it must not come during the resync after the dip.
    house.h.ctl.delay_timer_valid = true;
    house.run(60_000);
    house.dip();
    house.run(1_000);
    held_until_a_resume(&mut house);
}

#[test]
fn scenario_user_pause_before_a_dip() {
    let mut house = started();
    house.command(Command::Pause);
    house.run(60_000);
    let from = house.h.sent.len();
    house.dip();
    house.starts_once(from, BACK_MS);
}

#[test]
fn scenario_dip_in_solar_or_scheduled() {
    let mut house = started();
    house.sun(NIGHT);
    house.command(Command::SetMode(Mode::Solar));
    house.run(20 * 60_000);
    house.dip();
    house.stays_asleep(10 * 60_000);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, 5 * 60_000);

    let mut house = started();
    house.command(Command::SetMode(Mode::Scheduled));
    house.run(60_000);
    house.dip();
    house.h.set_wall_clock(at(0, 21, 50));
    house.run(1_000);
    house.stays_asleep(9 * 60_000);
    let from = house.h.sent.len();
    house.starts_once(from, 5 * 60_000);
}

#[test]
fn scenario_unknown_reset_cause() {
    let mut house = started_without_room();
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
    house.run(1_000);
    held_until_a_resume(&mut house);
}

#[test]
fn scenario_dip_while_a_car_waits() {
    let mut house = waiting();
    house.dip();
    house.run(1_000);
    house.stays_asleep(5 * 60_000);
    waits(&house);
    starts_by(&mut house, |house| house.command(RESUME));
}

#[test]
fn scenario_dip_in_off() {
    let mut house = started();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.dip();
    house.run(1_000);
    house.stays_asleep(5 * 60_000);
    let from = house.h.sent.len();
    house.command(Command::SetMode(Mode::Normal));
    house.starts_once(from, BACK_MS);
}

/// The previous run left no note, or a valid one of its own pause.
#[test]
fn scenario_planned_restart_during_a_user_pause() {
    let mut house = started();
    house.command(Command::Pause);
    house.run(60_000);
    assert!(!house.h.ch.own_pause_to_hand_over());
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
    house.run(1_000);
    held_until_a_resume(&mut house);
}

#[test]
fn scenario_dip_with_the_option_off() {
    let mut house = started_without_room();
    house.h.set_manual_start(false);
    // A start left in the record, too.
    house.h.starts.stored_instead = Some(true);
    house.dip();
    house.run(1_000);
    held_until_a_resume(&mut house);
}

#[test]
fn a_dip_with_a_badge_required_is_no_hint() {
    let mut house = started_without_room();
    house.h.set_access(true, false);
    house.dip();
    house.run(1_000);
    assert!(house.h.ch.start_given());
    assert_eq!(house.h.status(), BY_USER);
}

/// The first reading comes too late, or after a controller reboot into sleep. The control: in time.
#[test]
fn a_dip_needs_an_early_first_reading_of_the_same_controller_boot() {
    for (cut_ms, reboots, applies) in [
        (HANDOVER_MAX_MS, false, false),
        (4_000, true, false),
        (4_000, false, true),
    ] {
        let mut house = started_without_room();
        house.h.ctl.mute = true;
        house.dip();
        house.run(cut_ms);
        house.h.ctl.mute = false;
        if reboots {
            let at = house.h.ctl.boot(house.h.now, true);
            house.h.inject(&at);
        }
        house.run(8_000);
        assert_eq!(house.h.status() != BY_USER, applies, "{cut_ms} {reboots}");
        assert_eq!(house.h.cov.handover_applied, applies);
    }
}

// ---- The option does not stop an authorised charge -------------------------------------------------

/// Charging with the option off.
fn charging() -> House {
    let mut house = House::with_schedule(car(), Mode::Normal, night(), DAY, Some(at(0, 12, 0)));
    house.run(60_000);
    assert!(house.is_charging());
    house
}

#[test]
fn scenario_turned_on_during_a_charge() {
    let mut house = charging();
    let from = house.h.sent.len();
    house.h.set_manual_start(true);
    house.run(60_000);
    assert_eq!(fs(&house, from), 0);
    assert!(house.h.ch.start_given());
    the_next_car_waits(&mut house);
}

#[test]
fn scenario_turned_on_without_a_car() {
    // `empty` turns it on without a car.
    let mut house = empty();
    plug(&mut house, true);
    house.stays_asleep(BACK_MS);
    waits(&house);
    // A start left by an earlier use of the option is not one for the next car.
    let mut house = empty();
    house.h.set_manual_start(false);
    house.run(60_000);
    house.h.starts.stored_instead = Some(true);
    house.dip();
    house.run(60_000);
    house.h.set_manual_start(true);
    house.run(60_000);
    waits(&house);
}

fn charging_by_badge() -> House {
    let mut house = charging();
    house.h.set_access(true, false);
    house.run(RESTED_MS);
    assert_eq!(house.closed(), [Gate::Rfid]);
    starts_by(&mut house, |house| {
        assert_eq!(house.h.tap(3), TapEffect::Started);
    });
    house
}

#[test]
fn scenario_badges_turned_off_during_a_badge_started_charge() {
    let mut house = charging_by_badge();
    house.h.set_manual_start(true);
    house.run(10_000);
    assert!(!house.h.ch.start_given(), "not in use yet");
    let from = house.h.sent.len();
    house.h.set_access(false, false);
    house.run(60_000);
    assert_eq!(fs(&house, from), 0);
    assert!(house.is_charging() && house.h.ch.start_given());
    the_next_car_waits(&mut house);
}

#[test]
fn scenario_badges_turned_off_while_a_car_waits_for_a_badge() {
    let mut house = charging();
    house.h.set_access(true, false);
    house.run(RESTED_MS);
    let from = house.h.sent.len();
    house.h.set_manual_start(true);
    house.run(10_000);
    assert_eq!(house.closed(), [Gate::Rfid]);
    house.h.set_access(false, false);
    house.run(BACK_MS);
    assert_eq!(house.wakes(from), 0);
    waits(&house);
}

#[test]
fn scenario_badges_required_then_not_any_more() {
    let mut house = started();
    house.h.set_access(true, false);
    house.run(RESTED_MS);
    assert_eq!(house.closed(), [Gate::Rfid]);
    let from = house.h.sent.len();
    house.h.set_access(false, false);
    house.starts_once(from, BACK_MS);
    // The unplug ends the start while a badge is required, too.
    house.h.set_access(true, false);
    plug(&mut house, false);
    house.run(20_000);
    assert!(!house.h.ch.start_given());
    plug(&mut house, true);
    house.run(20_000);
    house.h.set_access(false, false);
    house.run(BACK_MS);
    waits(&house);
}

#[test]
fn scenario_turned_off_while_a_car_waits() {
    let mut house = waiting();
    let (from, now) = (house.h.sent.len(), house.h.now);
    house.h.set_manual_start(false);
    house.starts_once(from, BACK_MS);
    let dwell_ms = u64::from(house.h.ch.config().resume_dwell_ms);
    assert_eq!(house.first_wake(from), Some(now + dwell_ms));
}

#[test]
fn scenario_turned_off_then_on_again() {
    let mut house = waiting();
    let from = house.h.sent.len();
    house.h.set_manual_start(false);
    house.run(10_000);
    house.h.set_manual_start(true);
    assert!(house.h.ch.start_given());
    house.starts_once(from, BACK_MS);
    the_next_car_waits(&mut house);
}

/// The options are set before the stored badge policy, which at first requires a badge.
#[test]
fn scenario_restart_with_the_option_on() {
    let mut house = waiting();
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
    house.run(BACK_MS);
    waits(&house);
    let from = house.h.sent.len();
    house.power_cut(60_000, 0, 0);
    house.run(BACK_MS);
    assert_eq!(house.wakes(from), 0);
    waits(&house);
}

/// The policy given before the first input call, and the one of that call, may differ.
#[test]
fn the_first_badge_policy_is_no_change() {
    use evse_core::charger::{Charger, RfidInput, RfidPolicy};
    let mut ch = Charger::new(charger_support::config(), charger_support::normal(16_000));
    ch.set_wake_options(WakeOptions {
        manual_start: true,
        ..WakeOptions::default()
    });
    ch.restore_rfid(RfidPolicy {
        required: true,
        ..RfidPolicy::FREE
    });
    let free = RfidInput {
        policy: RfidPolicy::FREE,
        ..RfidInput::default()
    };
    assert_eq!(ch.observe_rfid(0, &free), None);
    assert!(ch.state(0).closed.contains(Gate::ManualStart));
}

// ---- Normal chosen with a car connected ------------------------------------------------------------

#[test]
fn scenario_waiting_for_sun_or_a_slot() {
    for mode in [Mode::Solar, Mode::Scheduled] {
        let mut house = empty_with(alone(), mode, night(), NIGHT);
        plug(&mut house, true);
        house.run(BACK_MS);
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Normal));
        house.run(BACK_MS);
        assert_eq!(house.wakes(from), 0, "{mode:?}");
        waits(&house);
        starts_by(&mut house, |house| house.command(RESUME));
    }
}

/// Charging in this mode, never started.
fn charging_in(mode: Mode, schedule: Schedule, sun: Sun, boost: bool) -> House {
    let mut house = empty_with(alone(), mode, schedule, sun);
    plug(&mut house, true);
    house.run(RESTED_MS);
    if boost {
        house.command(Command::Boost { duration_s: None });
    }
    house.run(BACK_MS);
    assert!(house.is_charging() && !house.h.ch.start_given());
    house
}

#[test]
fn scenario_charging_from_the_sun_in_a_slot_or_by_boost() {
    for (mode, schedule, sun, boost) in [
        (Mode::Solar, night(), DAY, false),
        (Mode::Scheduled, afternoon(), DAY, false),
        (Mode::Scheduled, night(), DAY, true),
        (Mode::Solar, night(), NIGHT, true),
    ] {
        let mut house = charging_in(mode, schedule, sun, boost);
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Normal));
        house.run(60_000);
        assert_eq!(fs(&house, from), 0);
        assert!(house.is_charging() && house.h.ch.start_given());
        house.command(Command::Pause);
        house.run(RESTED_MS);
        starts_by(&mut house, |house| house.command(RESUME));
        the_next_car_waits(&mut house);
    }
}

#[test]
fn scenario_pause_then_normal_at_once() {
    for stop in [Command::Pause, Command::SetMode(Mode::Off)] {
        let mut house = charging_in(Mode::Solar, night(), DAY, false);
        house.h.ctl.override_next("FS", Override::Mute);
        house.command(stop);
        assert_eq!(house.h.ctl.state, 0x03);
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Normal));
        assert!(!house.h.starts.is_given());
        house.run(10_000);
        house.stays_asleep(5 * 60_000);
        assert_eq!(house.wakes(from), 0);
        waits(&house);
    }
}

#[test]
fn scenario_off_then_normal() {
    let mut house = waiting();
    house.command(Command::SetMode(Mode::Off));
    house.run(RESTED_MS);
    house.command(Command::SetMode(Mode::Normal));
    house.stays_asleep(5 * 60_000);
    waits(&house);
}

fn off_then_normal(house: &mut House) -> usize {
    house.command(Command::SetMode(Mode::Off));
    house.run(RESTED_MS);
    let from = house.h.sent.len();
    house.command(Command::SetMode(Mode::Normal));
    from
}

#[test]
fn scenario_off_then_normal_after_a_start() {
    let mut house = started();
    let from = off_then_normal(&mut house);
    assert_eq!(fe(&house, from), 1, "without the dwell");
    house.starts_once(from, 1_000);
}

#[test]
fn off_then_normal_with_a_badge_required_or_the_option_off() {
    let mut house = started();
    house.h.set_access(true, false);
    house.run(RESTED_MS);
    let from = off_then_normal(&mut house);
    house.run(BACK_MS);
    assert_eq!(house.wakes(from), 0);
    assert_eq!(house.closed(), [Gate::Rfid]);

    let mut house = waiting();
    house.h.set_manual_start(false);
    let from = off_then_normal(&mut house);
    assert_eq!(fe(&house, from), 1);
    house.starts_once(from, 1_000);
}

// ---- The state (spec `local-api`, "State reports vehicle presence") --------------------------------

/// Asleep under the boot lock, a car being there: the controller cannot tell.
fn asleep_under_the_lock(ctl: FakeController) -> House {
    let mut house = waiting_of(ctl);
    house.power_cut(60_000, 0, 0);
    house.run(5_000);
    assert!(house.h.ctl.boot_locked && house.h.ctl.state == 0xFE);
    house
}

fn vehicle(house: &House) -> (Option<bool>, bool) {
    let state = house.h.ch.state(house.h.now);
    (
        state.vehicle_connected,
        state.vehicle_fresh_until_ms.is_some(),
    )
}

#[test]
fn scenario_asleep_under_the_boot_lock() {
    let mut house = asleep_under_the_lock(alone());
    assert_eq!(vehicle(&house), (None, false));
    // Released: read again.
    house.run(RESTED_MS);
    assert_eq!(vehicle(&house), (Some(true), true));
    plug(&mut house, false);
    assert_eq!(vehicle(&house), (Some(false), true));
}

#[test]
fn scenario_under_the_boot_lock_without_the_option() {
    let mut house = asleep_under_the_lock(alone());
    house.h.set_access(true, false);
    assert_eq!(vehicle(&house), (Some(false), true), "a badge required");
    house.h.set_access(false, false);
    assert_eq!(vehicle(&house), (None, false));
    house.command(Command::SetMode(Mode::Solar));
    assert_eq!(vehicle(&house), (None, false), "in use in every mode");
    house.h.set_manual_start(false);
    assert_eq!(vehicle(&house), (Some(false), true), "the option off");
}
