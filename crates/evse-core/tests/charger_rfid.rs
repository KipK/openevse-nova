//! Permission by badge (change `m4-rfid`, tasks 2.1 to 2.3b, design D2 to D4, D7): spec
//! `rfid-access`. Oracles: the frames, the fake controller, and the model of
//! `charger_support::badge`, which also judges every tap and every frame. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{House, Sun};
use charger_support::week::{at, car, night, press, shed, DAY, HEAVY, NIGHT};
use charger_support::{by_nova, ChargerHarness, EXTERNAL};
use evse_core::charger::{
    ButtonAction, ChargeStatus, Command, EventKind, LimitValue, Mode, PauseCause, Rejected,
    RfidAccess, RfidPolicy, TapEffect, MIN_OFF_MS,
};
use evse_core::constraints::{ControllerTarget, Gate, Gates};
use link_support::{without_boot_notice, FakeController, FrontButton, Override};
use rapi::link::{ConsoleRefused, ConsoleResult, Health};
use TapEffect::{Ignored, Started, Stopped};

const A: u8 = 3;
const B: u8 = 7;
const BY_USER: ChargeStatus = by_nova(PauseCause::UserPause);
/// Past the minimum off time and the readings after it.
const RESTED_MS: u64 = MIN_OFF_MS + 5_000;

/// A badge is needed for a minute, a car is there, the time is known.
fn needing(ctl: FakeController, mode: Mode, sun: Sun, unix_s: u64) -> House {
    let mut house = House::with_schedule(ctl, mode, night(), sun, Some(unix_s));
    house.h.set_access(true, false);
    house.run(60_000);
    assert!(house.closed().contains(&Gate::Rfid));
    assert_eq!(house.h.ctl.state, 0xFE);
    assert_eq!(house.h.access(), RfidAccess::Waiting);
    house
}

fn waiting() -> House {
    let house = needing(car(), Mode::Normal, DAY, at(0, 12, 0));
    assert_eq!(house.closed(), [Gate::Rfid]);
    house
}

/// Mode Normal, no car.
fn empty() -> House {
    let mut house = waiting();
    plug(&mut house, false);
    house.run(20_000);
    assert_eq!(presence(&house), Some(false));
    house
}

/// Charging for a minute with the badge A.
fn charging() -> House {
    let mut house = waiting();
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house
}

/// The badge A was accepted at 18:51 for the slot of 22:00.
fn before_the_slot() -> House {
    let mut house = needing(car(), Mode::Scheduled, NIGHT, at(0, 18, 50));
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.closed(), [Gate::Schedule]);
    house
}

/// A car comes or leaves, and the controller tells it now, asleep too.
fn plug(house: &mut House, there: bool) {
    house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
    if house.h.ctl.state == 0xFE {
        let line = house.h.ctl.at_line();
        house.h.inject(&line);
    } else {
        house.plug(there);
    }
}

fn presence(house: &House) -> Option<bool> {
    house.h.ch.state(house.h.now).energy.presence
}

fn fe(house: &House, from: usize) -> usize {
    house.h.count(from, "FE")
}

fn cut_the_link(house: &mut House) {
    house.h.ctl.mute = true;
    while house.h.health() != Health::Down {
        house.run(500);
    }
}

fn mend_the_link(house: &mut House) {
    house.h.ctl.mute = false;
    while house.h.health() != Health::Up {
        house.run(500);
    }
}

/// `$GS` alone gets no answer: the link stays up on a state that gets old.
fn let_the_state_get_old(house: &mut House) {
    house.h.ctl.at_events = false;
    for _ in 0..200 {
        house.h.ctl.override_next("GS", Override::Mute);
    }
    house.run(20_000);
    assert_eq!(house.h.health(), Health::Up);
    assert!(house.closed().contains(&Gate::ControllerFault));
}

/// Closes a gate with `true` and opens it again with `false`.
type Set = fn(&mut House, bool);

fn mode_off(house: &mut House, closed: bool) {
    let mode = if closed { Mode::Off } else { Mode::Normal };
    house.command(Command::SetMode(mode));
}

fn fault(house: &mut House, closed: bool) {
    let ctl = &mut house.h.ctl;
    let line = if closed {
        ctl.enter_fault(house.h.now, 0x06)
    } else {
        ctl.recover(house.h.now)
    };
    house.h.inject(&line);
}

fn no_heartbeat(house: &mut House, closed: bool) {
    house.h.ctl.heartbeat_supported = !closed;
    house.link_flap();
}

fn update(house: &mut House, closed: bool) {
    house.h.hold_for_update(u32::from(closed));
}

/// Permission is over, nothing starts by itself, and a new tap does start.
fn needs_a_new_tap(house: &mut House) {
    assert_ne!(house.h.access(), RfidAccess::Granted);
    house.stays_asleep(120_000);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(B), Started);
    house.starts_once(from, 1_000);
}

// ---- Start, stop, restart -----------------------------------------------------------------------

#[test]
fn scenario_start_stop_and_restart_offline() {
    let mut house = charging();
    for _ in 0..2 {
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Stopped);
        assert_eq!(house.h.count(from, "FS"), 1);
        assert_eq!(house.h.ctl.state, 0xFE);
        assert_eq!(house.closed(), [Gate::Rfid]);
        house.stays_asleep(RESTED_MS);
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Started);
        house.starts_once(from, 1_000);
    }
}

#[test]
fn free_access_ignores_taps() {
    let mut house = charging();
    house.h.set_access(false, false);
    house.run(60_000);
    let from = house.h.sent.len();
    assert_eq!(house.h.access(), RfidAccess::Free);
    assert_eq!(house.h.tap(A), Ignored);
    house.command(Command::Pause);
    house.run(RESTED_MS);
    assert_eq!(house.h.tap(A), Ignored);
    assert_eq!((house.h.status(), fe(&house, from)), (BY_USER, 0));
}

/// A slot that does not exist is no known badge.
#[test]
fn an_impossible_slot_starts_nothing() {
    let mut house = waiting();
    assert_eq!(house.h.tap(16), Ignored);
    assert_eq!(house.h.tap(255), Ignored);
    house.stays_asleep(60_000);
}

/// The off time defers the start as for a Boost, and the same badge takes it back.
#[test]
fn a_tap_in_the_off_time_starts_at_its_end_unless_taken_back() {
    for taken_back in [false, true] {
        let mut house = charging();
        assert_eq!(house.h.tap(A), Stopped);
        let stopped_ms = house.h.now;
        house.stays_asleep(5_000);
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Started);
        house.stays_asleep(5_000);
        if taken_back {
            assert_eq!(house.h.tap(A), Stopped);
            needs_a_new_tap(&mut house);
        } else {
            house.starts_once(from, MIN_OFF_MS);
            assert!(house.first_wake(from).unwrap() >= stopped_ms + MIN_OFF_MS);
        }
    }
}

/// The `$FS` of the gate is sent and its answer lost: the off time runs already.
#[test]
fn a_tap_before_the_pause_is_read_asleep_waits_too() {
    let mut house = charging();
    house.h.ctl.at_events = false;
    house.h.ctl.override_next("FS", Override::ReplyLost);
    assert_eq!(house.h.tap(A), Stopped);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.stays_asleep(MIN_OFF_MS - 1_000);
    house.starts_once(from, 10_000);
}

// ---- Which badge --------------------------------------------------------------------------------

#[test]
fn scenario_different_badges() {
    let mut house = charging();
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(B), Ignored);
    assert_eq!(house.h.tap(16), Ignored);
    house.run(60_000);
    assert!(house.is_charging());
    assert_eq!(house.h.control_frames_from(from).len(), 0);
    assert_eq!(house.h.tap(A), Stopped);
    assert_eq!(house.h.ctl.state, 0xFE);
    needs_a_new_tap(&mut house);
}

/// B may not resume the charge of A that a user paused, and A may.
#[test]
fn scenario_resume_after_someone_paused() {
    let mut house = charging();
    house.command(Command::Pause);
    house.stays_asleep(RESTED_MS);
    assert_eq!(house.h.tap(B), Ignored);
    house.stays_asleep(10_000);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
}

/// The badge of a paused charge cannot restart it now: the pause and the permission both stay.
#[test]
fn a_refused_restart_changes_nothing() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(RESTED_MS);
    house.h.hold_for_update(1);
    house.run(1_000);
    let (before, from) = (house.h.ch.state(house.h.now), house.h.sent.len());
    assert_eq!(house.h.tap(A), Ignored);
    assert_eq!(house.h.ch.state(house.h.now), before);
    assert_eq!(house.h.sent.len(), from);
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.h.hold_for_update(0);
    house.stays_asleep(60_000);
    assert_eq!(house.h.status(), BY_USER);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
}

#[test]
fn scenario_after_plug_in_during_a_user_pause() {
    let mut house = waiting();
    house.h.set_access(false, false);
    house.run(60_000);
    house.command(Command::Pause);
    house.h.set_access(true, false);
    house.run(60_000);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
}

/// The user pauses a car that already sleeps, and the front button, still the controller's, wakes it
/// before Nova reads that sleep again. Nova cannot tell which came first: it keeps the pause and
/// stops the car at once. The driver sees a paused car, and the tap starts it.
#[test]
fn scenario_tap_after_a_wake_that_nova_undid() {
    let mut ctl = car();
    ctl.button = FrontButton::Kept;
    let mut house = needing(ctl, Mode::Normal, DAY, at(0, 12, 0));
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
    assert_eq!(house.h.tap(A), Stopped);
    house.run(5_000);
    // Deferred by the off time.
    assert_eq!(house.h.tap(A), Started);
    house.h.advance(1);
    house.command(Command::Pause);
    let line = house.h.ctl.wake_by_itself(house.h.now);
    house.h.inject(&line);
    house.h.advance(1_000);
    let stopped_ms = house.h.now;
    assert_eq!((house.h.ctl.state, house.h.status()), (0xFE, BY_USER));
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, MIN_OFF_MS);
    assert!(house.first_wake(from).unwrap() + 1_000 >= stopped_ms + MIN_OFF_MS);
    assert_eq!(house.h.tap(A), Stopped);
    needs_a_new_tap(&mut house);
}

/// The car wakes by itself in a pause and the report is lost: for Nova it still sleeps, and the tap
/// is a start. The relay stays as it is, and the next tap stops the charge.
#[test]
fn scenario_tap_after_a_wake_that_nova_has_not_read() {
    let mut ctl = car();
    ctl.button = FrontButton::Kept;
    let mut house = needing(ctl, Mode::Normal, DAY, at(0, 12, 0));
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
    house.command(Command::Pause);
    house.run(RESTED_MS);
    let _lost = house.h.ctl.wake_by_itself(house.h.now);
    let changes = house.h.ctl.transitions.len();
    assert_eq!(house.h.status(), BY_USER);
    assert_eq!(house.h.tap(A), Started);
    house.run(60_000);
    assert!(house.is_charging());
    assert_eq!(house.h.access(), RfidAccess::Granted);
    assert_eq!(house.h.ctl.transitions.len(), changes);
    assert_eq!(house.h.tap(A), Stopped);
    needs_a_new_tap(&mut house);
}

#[test]
fn scenario_pause_and_resume_in_the_app() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(RESTED_MS);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 1_000);
    // The permission is still the one of A.
    assert_eq!(house.h.tap(B), Ignored);
    assert_eq!(house.h.tap(A), Stopped);
}

#[test]
fn a_removed_badge_ends_its_own_charge_only() {
    let mut house = charging();
    house.h.remove_badge(B);
    house.run(10_000);
    assert!(house.is_charging());
    house.h.remove_badge(A);
    assert_eq!(house.h.ctl.state, 0xFE);
    assert_eq!(house.closed(), [Gate::Rfid]);
    // The same slot holds another badge now: it inherits nothing.
    house.stays_asleep(RESTED_MS);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, 1_000);
}

/// Removed at each moment of the wake: no wake that is not sent yet leaves, and what was sent is
/// answered by a pause.
#[test]
fn a_badge_removed_during_the_wake() {
    let (mut before, mut after) = (0, 0);
    for exchanges in 0..6 {
        for in_flight in [false, true] {
            let mut house = waiting();
            let from = house.h.sent.len();
            assert_eq!(house.h.tap_unsent(A, house.h.now), Started);
            for _ in 0..exchanges {
                house.h.step();
            }
            let late = in_flight.then(|| house.h.send_one()).flatten();
            let woken = fe(&house, from);
            let now = house.h.now;
            house.h.remove_badge(A);
            for chunk in late.into_iter().flatten() {
                house.h.receive(&chunk);
            }
            house.h.pump();
            house.run(10_000);
            assert_eq!(fe(&house, from), woken, "{exchanges} {in_flight} {now}");
            if woken == 0 {
                before += 1;
            } else {
                after += 1;
                let wake = house.h.index_of(from, "FE").unwrap();
                assert!(house.h.index_of(wake, "FS").is_some());
            }
            assert_eq!(house.h.ctl.state, 0xFE);
            needs_a_new_tap(&mut house);
        }
    }
    assert!(before > 1 && after > 1, "{before} {after}");
}

#[test]
fn a_change_of_remote_start_ends_no_charge_by_badge() {
    let mut house = charging();
    let from = house.h.sent.len();
    for remote_start in [true, false] {
        house.h.set_access(true, remote_start);
        house.run(60_000);
        assert!(house.is_charging(), "{remote_start}");
    }
    house.h.flip_remote_start();
    house.run(60_000);
    assert!(house.is_charging());
    assert_eq!((house.h.count(from, "FS"), fe(&house, from)), (0, 0));
    assert_eq!(house.h.tap(B), Ignored);
    assert_eq!(house.h.tap(A), Stopped);
}

/// Off then on: the state of the flags is the same at both turns.
#[test]
fn flags_changed_and_changed_back_between_two_turns_end_the_permission() {
    type Flip = fn(&mut ChargerHarness);
    let cases: [(fn() -> House, Flip); 3] = [
        (charging, ChargerHarness::flip_required),
        (charging_remotely, ChargerHarness::flip_required),
        (charging_remotely, ChargerHarness::flip_remote_start),
    ];
    for (charging, flip) in cases {
        let mut house = charging();
        flip(&mut house.h);
        assert_eq!(house.h.ctl.state, 0xFE);
        needs_a_new_tap(&mut house);
    }
}

// ---- A stop is never refused --------------------------------------------------------------------

/// Returns the age of the tap to make.
type Prepare = fn(&mut House) -> u64;

#[test]
fn scenario_stop_during_a_link_cut() {
    let mut house = charging();
    cut_the_link(&mut house);
    assert_eq!(house.h.tap(A), Stopped);
    assert_eq!(house.h.access(), RfidAccess::Waiting);
    assert_eq!(house.h.ctl.state, 0x03);
    let from = house.h.sent.len();
    mend_the_link(&mut house);
    house.run(1_000);
    let run: Vec<_> = house.h.sent[from..]
        .iter()
        .map(|s| s.body.as_str())
        .filter(|b| matches!(*b, "FS" | "FE" | "SB"))
        .collect();
    assert_eq!(run.first(), Some(&"FS"), "{run:?}");
    assert_eq!(house.h.ctl.state, 0xFE);
    house.stays_asleep(120_000);
    assert_eq!(fe(&house, from), 0);
}

#[test]
fn a_stop_with_a_stale_state_a_reset_latch_or_a_late_tap() {
    let cases: [(&str, Prepare); 3] = [
        ("stale", |house| {
            let_the_state_get_old(house);
            0
        }),
        ("latch", |house| {
            house.h.hold_local_resume(true);
            0
        }),
        ("late", |_| 1_001),
    ];
    for (name, prepare) in cases {
        let mut house = charging();
        let age_ms = prepare(&mut house);
        let from = house.h.sent.len();
        assert_eq!(house.h.tap_at(A, house.h.now - age_ms), Stopped, "{name}");
        house.h.ctl.clear_overrides();
        house.run(10_000);
        assert_eq!(house.h.ctl.state, 0xFE, "{name}");
        house.stays_asleep(120_000);
        assert_eq!(fe(&house, from), 0, "{name}");
    }
}

/// The same conditions start nothing, and leave nothing for later.
#[test]
fn no_start_without_a_fresh_controller_and_a_fresh_tap() {
    let cases: [(&str, Prepare); 5] = [
        ("cut", |house| {
            cut_the_link(house);
            0
        }),
        ("stale", |house| {
            let_the_state_get_old(house);
            0
        }),
        ("latch", |house| {
            house.h.hold_local_resume(true);
            0
        }),
        ("late", |_| 1_001),
        ("reader", |house| {
            house.h.badges.reader = false;
            house.run(10_001);
            0
        }),
    ];
    for (name, prepare) in cases {
        let mut house = waiting();
        let age_ms = prepare(&mut house);
        assert_eq!(house.h.tap_at(A, house.h.now - age_ms), Ignored, "{name}");
        house.h.ctl.clear_overrides();
        house.h.ctl.mute = false;
        house.h.hold_local_resume(false);
        house.h.badges.reader = true;
        house.run(10_000);
        assert_eq!(house.h.health(), Health::Up);
        needs_a_new_tap(&mut house);
    }
}

/// Nova paused, and the relay may still be closed: the driver sees a charge and stops it.
#[test]
fn scenario_tap_before_the_pause_is_answered() {
    let mut house = charging();
    house.h.ctl.override_next("FS", Override::Mute);
    house.command(Command::Pause);
    assert_eq!(house.h.ctl.state, 0x03);
    assert_eq!(house.h.tap(A), Stopped);
    house.run(10_000);
    house.stays_asleep(120_000);
    assert_eq!(house.closed(), [Gate::Rfid]);
}

#[test]
fn a_tap_before_the_pause_of_a_limit_is_answered_keeps_the_limit() {
    let mut house = charging();
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    for _ in 0..3 {
        house.h.ctl.override_next("FS", Override::Mute);
    }
    house.until_it(600_000, |house| {
        house.closed().contains(&Gate::SessionLimit)
    });
    assert_eq!(house.h.ctl.state, 0x03);
    assert_eq!(house.h.tap(A), Stopped);
    house.run(20_000);
    house.stays_asleep(60_000);
    let limit = house.h.ch.session_limit().expect("the limit");
    assert!(limit.limit.reached);
    // The next start ends it.
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.h.ch.session_limit(), None);
    house.starts_once(from, 1_000);
}

/// Paused again before Nova reads what its `$FE` did: the last state read is still asleep, and the
/// driver hears the relay close.
#[test]
fn a_tap_before_the_outcome_of_a_wake_is_read_is_a_stop() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(RESTED_MS);
    house.h.ctl.at_events = false;
    house.h.ctl.override_next("FE", Override::ReplyLost);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.h.advance(300);
    house.command(Command::Pause);
    assert_eq!((fe(&house, from), house.h.ctl.state), (1, 0x03));
    assert_eq!(house.h.ch.link().snapshot().state.unwrap().value, 0xFE);
    assert_eq!(house.h.tap(A), Stopped);
    house.run(10_000);
    assert_eq!(house.h.ctl.state, 0xFE);
    house.stays_asleep(120_000);
    needs_a_new_tap(&mut house);
}

#[test]
fn a_reached_limit_restarts_with_one_tap_and_an_unfinished_one_stays() {
    let mut house = charging();
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    house.until_it(600_000, |house| house.h.ctl.state == 0xFE);
    house.stays_asleep(RESTED_MS);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(B), Ignored);
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.h.ch.session_limit(), None);
    house.starts_once(from, 1_000);

    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(50_000)));
    assert_eq!(house.h.tap(A), Stopped);
    house.run(RESTED_MS);
    assert_eq!(house.h.tap(A), Started);
    let limit = house.h.ch.session_limit().expect("the limit");
    assert!(!limit.limit.reached);
}

#[test]
fn scenario_badge_stop_before_the_limit() {
    let mut house = charging();
    house.command(Command::SetSessionLimit(LimitValue::DurationS(7_200)));
    house.run(3_600_000);
    assert_eq!(house.h.tap(A), Stopped);
    house.run(RESTED_MS);
    let counted = house.h.ch.session_limit().expect("the limit").used;
    assert!((3_600..=3_602).contains(&counted), "{counted}");
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    let limit = house.h.ch.session_limit().expect("the limit");
    assert_eq!(
        (limit.limit.value, limit.used),
        (LimitValue::DurationS(7_200), counted)
    );
    house.starts_once(from, 1_000);
    let used = house.h.ch.session_limit().expect("the limit").used;
    assert!((counted + 55..=counted + 61).contains(&used), "{used}");
}

#[test]
fn scenario_stop_while_a_protection_holds() {
    let protections: [(Gate, Set); 4] = [
        (Gate::ControllerFault, fault),
        (Gate::BelowMinimum, |house, closed| {
            if closed {
                shed(house);
            }
            house.sun(if closed { HEAVY } else { DAY });
        }),
        (Gate::FirmwareUpdate, update),
        (Gate::HeartbeatUnavailable, no_heartbeat),
    ];
    for (gate, set) in protections {
        let mut house = charging();
        set(&mut house, true);
        house.run(60_000);
        assert_eq!(house.closed(), [gate]);
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Stopped, "{gate:?}");
        set(&mut house, false);
        house.run(10_000);
        house.stays_asleep(300_000);
        assert_eq!((house.closed(), fe(&house, from)), (vec![Gate::Rfid], 0));
    }
}

#[test]
fn a_stop_ends_a_boost() {
    let mut house = before_the_slot();
    house.run(RESTED_MS);
    let from = house.h.sent.len();
    house.command(Command::Boost { duration_s: None });
    house.starts_once(from, 1_000);
    assert_eq!(house.h.tap(A), Stopped);
    assert_eq!((house.h.ch.boost(), house.h.ctl.state), (None, 0xFE));
    house.stays_asleep((at(0, 23, 0) - house.h.unix_now_s().unwrap()) * 1_000);
}

// ---- The modes ----------------------------------------------------------------------------------

#[test]
fn scenario_start_when_the_selected_mode_permits() {
    let mut house = before_the_slot();
    assert_eq!(house.h.ch.boost(), None);
    assert_eq!(house.h.ch.settings().mode, Mode::Scheduled);
    house.stays_asleep((at(0, 21, 59) - house.h.unix_now_s().unwrap()) * 1_000);
    let from = house.h.sent.len();
    house.starts_once(from, 120_000);

    let mut house = needing(car(), Mode::Solar, NIGHT, at(0, 12, 0));
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.h.ch.boost(), None);
    house.stays_asleep(600_000);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, 600_000);
    assert_eq!(house.h.ch.settings().mode, Mode::Solar);
}

#[test]
fn scenario_badge_and_schedule() {
    let mut house = needing(car(), Mode::Scheduled, NIGHT, at(0, 18, 50));
    let requested = |house: &House| house.h.ch.state(house.h.now).requested;
    assert_eq!(house.closed(), [Gate::Schedule, Gate::Rfid]);
    assert_eq!(requested(&house), ControllerTarget::Pause);
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.closed(), [Gate::Schedule]);
    assert_eq!(requested(&house), ControllerTarget::Pause);
}

#[test]
fn scenario_cancel_a_scheduled_start() {
    let mut house = before_the_slot();
    house.run(600_000);
    assert_eq!(house.h.tap(A), Stopped);
    house.stays_asleep((at(0, 23, 0) - house.h.unix_now_s().unwrap()) * 1_000);
    assert_eq!(house.closed(), [Gate::Rfid]);
}

/// The dwell is for Nova's own restarts: a tap waits for nothing.
#[test]
fn a_tap_does_not_wait_for_the_dwell() {
    let mut house = waiting();
    let from = house.h.sent.len();
    let now = house.h.now;
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.first_wake(from), Some(now));
}

#[test]
fn mode_off_keeps_a_permission_and_gives_none() {
    let mut house = charging();
    house.command(Command::SetMode(Mode::Off));
    house.stays_asleep(RESTED_MS);
    assert_eq!(house.h.access(), RfidAccess::Granted);
    assert_eq!(house.h.tap(A), Stopped);
    assert_eq!(house.h.tap(A), Ignored);
    house.command(Command::SetMode(Mode::Normal));
    needs_a_new_tap(&mut house);
}

// ---- The other gates ----------------------------------------------------------------------------

/// Every gate that is no wait: a badge start changes nothing, and is not remembered.
#[test]
fn a_badge_start_is_refused_by_every_other_gate() {
    let gates: [(Gate, Set); 6] = [
        (Gate::ModeOff, mode_off),
        (Gate::ControllerFault, fault),
        (Gate::HeartbeatUnavailable, no_heartbeat),
        (Gate::UnsupportedController, |house, closed| {
            house.h.ctl.absent = if closed { vec!["GS"] } else { Vec::new() };
            let boot = house.h.ctl.boot(house.h.now, false);
            house.h.inject(&boot);
        }),
        (Gate::InstallerConfigInvalid, |house, closed| {
            house.gate(closed)
        }),
        (Gate::FirmwareUpdate, update),
    ];
    let waits = [
        Gate::Rfid,
        Gate::SessionLimit,
        Gate::Schedule,
        Gate::BelowMinimum,
    ];
    for gate in Gate::ALL {
        let set = gates.iter().find(|(g, _)| *g == gate).map(|(_, set)| set);
        assert_ne!(set.is_some(), waits.contains(&gate), "{gate:?}");
        let Some(set) = set else { continue };
        let mut house = waiting();
        set(&mut house, true);
        house.run(20_000);
        assert!(house.closed().contains(&gate), "{:?}", house.closed());
        let (before, from) = (house.h.ch.state(house.h.now), house.h.sent.len());
        assert_eq!(house.h.tap(A), Ignored, "{gate:?}");
        assert_eq!(house.h.ch.state(house.h.now), before, "{gate:?}");
        assert_eq!(house.h.sent.len(), from, "{gate:?}");
        set(&mut house, false);
        house.run(60_000);
        assert_eq!(house.closed(), [Gate::Rfid], "{gate:?}");
        assert_eq!(fe(&house, from), 0, "{gate:?}");
        needs_a_new_tap(&mut house);
    }
}

/// Someone else disabled the controller (0xFF): no gate, and no start. With a permission the tap
/// ends it.
#[test]
fn a_disabled_controller_starts_nothing() {
    for granted in [false, true] {
        let mut house = if granted { charging() } else { waiting() };
        house.h.ctl.state = 0xFF;
        house.run(10_000);
        assert_eq!(house.h.status(), ChargeStatus::Disabled);
        let from = house.h.sent.len();
        let effect = if granted { Stopped } else { Ignored };
        assert_eq!(house.h.tap(A), effect);
        assert_eq!(house.h.tap(A), Ignored);
        house.run(60_000);
        house.h.ctl.state = 0xFE;
        house.run(60_000);
        assert_eq!((house.closed(), fe(&house, from)), (vec![Gate::Rfid], 0));
        needs_a_new_tap(&mut house);
    }
}

/// [`charging`] until its limit, then asleep past the minimum off time, and its permission ended.
fn at_its_limit() -> House {
    let mut house = charging();
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    house.until_it(600_000, |house| house.h.ctl.state == 0xFE);
    house.run(RESTED_MS);
    house.h.flip_required();
    house.run(1_000);
    assert_eq!(house.closed(), [Gate::SessionLimit, Gate::Rfid]);
    house
}

fn limit_is_reached(house: &House) -> bool {
    house.h.ch.session_limit().is_some_and(|v| v.limit.reached)
}

#[test]
fn scenario_refused_local_start() {
    let cases: [(&str, Set); 3] = [
        ("off", mode_off),
        ("reset", |house, closed| {
            house.h.hold_local_resume(closed);
        }),
        ("fault", fault),
    ];
    for (name, set) in cases {
        let mut house = at_its_limit();
        set(&mut house, true);
        house.run(1_000);
        let (before, from) = (house.h.ch.state(house.h.now), house.h.sent.len());
        assert_eq!(house.h.tap(A), Ignored, "{name}");
        assert_eq!(house.h.ch.state(house.h.now), before, "{name}");
        assert!(limit_is_reached(&house), "{name}");
        house.run(1_000);
        set(&mut house, false);
        house.run(60_000);
        assert_eq!(fe(&house, from), 0, "{name}");
        needs_a_new_tap(&mut house);
    }
}

fn shedding_waits() -> House {
    let mut house = waiting();
    shed(&mut house);
    house.sun(HEAVY);
    house.run(30_000);
    assert_eq!(house.closed(), [Gate::BelowMinimum, Gate::Rfid]);
    house
}

/// The driver has gone when the oven stops.
#[test]
fn a_badge_start_under_load_shedding_is_kept() {
    let mut house = shedding_waits();
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    house.stays_asleep(600_000);
    house.sun(DAY);
    house.starts_once(from, 300_000);
    assert_eq!(fe(&house, from), 1);
}

/// The start ends an external stop, although a cancelled start would give it back.
#[test]
fn a_badge_start_under_load_shedding_ends_an_external_stop() {
    let mut house = charging();
    house.stop_by_itself();
    house.run(RESTED_MS);
    shed(&mut house);
    house.sun(HEAVY);
    house.run(30_000);
    assert_eq!(house.h.status(), EXTERNAL);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.stays_asleep(600_000);
    let reopened_ms = house.h.now;
    house.sun(DAY);
    house.starts_once(from, 300_000);
    assert_eq!(fe(&house, from), 1);
    // The dwell of Nova's own pause.
    assert!(house.first_wake(from).unwrap() >= reopened_ms + 30_000);
}

/// The power is short in the 30 s that defer the start.
#[test]
fn a_deferred_badge_start_outlives_load_shedding() {
    for external in [false, true] {
        let mut house = charging();
        shed(&mut house);
        if external {
            house.stop_by_itself();
        } else {
            assert_eq!(house.h.tap(A), Stopped);
        }
        house.run(5_000);
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Started, "{external}");
        house.run(5_000);
        house.sun(HEAVY);
        house.run(1_000);
        assert_eq!(house.closed(), [Gate::BelowMinimum]);
        house.stays_asleep(120_000);
        house.sun(DAY);
        house.starts_once(from, 300_000);
        assert_eq!(fe(&house, from), 1, "{external}");
    }
}

/// The `$FE` of the tap got no answer when the oven starts: one more wake once it stops, and the
/// driver has gone.
#[test]
fn an_unanswered_badge_start_outlives_load_shedding() {
    let mut house = waiting();
    shed(&mut house);
    house.h.ctl.override_next("FE", Override::Mute);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    assert_eq!(fe(&house, from), 1);
    house.refuse_currents();
    house.sun(HEAVY);
    house.run(20_000);
    house.h.ctl.clear_overrides();
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    assert_eq!(house.h.ctl.state, 0xFE);
    let from = house.h.sent.len();
    house.stays_asleep(300_000);
    house.sun(DAY);
    house.starts_once(from, 300_000);
    assert_eq!(fe(&house, from), 1);
}

/// An update or a link cut in the 30 s that defer the start cancels it: the external stop is back,
/// the permission stays, and the same badge starts.
#[test]
fn a_cancelled_badge_start_gives_the_external_stop_back() {
    for cut in [false, true] {
        let mut house = charging();
        house.stop_by_itself();
        house.run(4_000);
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Started);
        house.run(1_000);
        if cut {
            house.link_flap();
        } else {
            house.h.hold_for_update(1);
            house.run(1_000);
            house.h.hold_for_update(0);
        }
        house.run(120_000);
        assert_eq!(fe(&house, from), 0, "{cut}");
        assert_eq!(house.h.status(), EXTERNAL, "{cut}");
        assert_eq!(house.h.access(), RfidAccess::Granted, "{cut}");
        let from = house.h.sent.len();
        assert_eq!(house.h.tap(A), Started, "{cut}");
        house.starts_once(from, 1_000);
    }
}

// ---- The time of a permission -------------------------------------------------------------------

#[test]
fn scenario_before_plug_in() {
    let mut house = needing(car(), Mode::Scheduled, NIGHT, at(0, 18, 50));
    plug(&mut house, false);
    house.run(20_000);
    assert_eq!(house.h.tap(A), Started);
    house.run(59_000);
    plug(&mut house, true);
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.stays_asleep((at(0, 21, 59) - house.h.unix_now_s().unwrap()) * 1_000);
    let from = house.h.sent.len();
    house.starts_once(from, 120_000);
}

/// The age decides before the car seen in the same call.
#[test]
fn scenario_too_late() {
    for (age_ms, kept) in [(59_999, true), (60_000, false)] {
        for stamped_later_ms in [0, 7] {
            let mut house = empty();
            let tapped_ms = house.h.now + stamped_later_ms;
            assert_eq!(house.h.tap_at(A, tapped_ms), Started);
            house.run(59_000);
            let left_ms = tapped_ms + age_ms - house.h.now;
            house.h.jump(left_ms);
            plug(&mut house, true);
            let access = house.h.access();
            assert_eq!(access == RfidAccess::Granted, kept, "{age_ms}: {access:?}");
            house.run(120_000);
            assert_eq!(house.is_charging(), kept, "{age_ms}");
        }
    }
}

#[test]
fn a_start_needs_a_tap_of_1000_ms_at_most() {
    for (age_ms, effect) in [(1_000, Started), (1_001, Ignored)] {
        let mut house = waiting();
        assert_eq!(house.h.tap_at(A, house.h.now - age_ms), effect);
    }
}

#[test]
fn a_permission_with_no_car_expires_by_itself() {
    let mut house = empty();
    let tapped_ms = house.h.now;
    assert_eq!(house.h.tap(A), Started);
    house.h.advance(59_999);
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.h.advance(1);
    assert_eq!(house.h.now, tapped_ms + 60_000);
    assert_eq!(house.closed(), [Gate::Rfid]);
    house.run(10_000);
    plug(&mut house, true);
    house.run(10_000);
    needs_a_new_tap(&mut house);
}

/// Before plug-in the same badge takes its start back.
#[test]
fn a_second_tap_before_plug_in_is_a_stop() {
    let mut house = empty();
    assert_eq!(house.h.tap(A), Started);
    house.run(5_000);
    assert_eq!(house.h.tap(A), Stopped);
    plug(&mut house, true);
    house.run(10_000);
    needs_a_new_tap(&mut house);
}

// ---- The end of a connection --------------------------------------------------------------------

#[test]
fn scenario_two_vehicles() {
    let mut house = before_the_slot();
    house.run(60_000);
    plug(&mut house, false);
    house.run(20_000);
    assert_eq!(house.h.badges.left, 1);
    plug(&mut house, true);
    house.stays_asleep((at(0, 23, 0) - house.h.unix_now_s().unwrap()) * 1_000);
    assert_eq!(house.closed(), [Gate::Rfid]);
}

/// The next driver is faster than the second reading that tells the first car left.
#[test]
fn a_tap_between_the_two_readings_of_an_absence_is_for_the_next_car() {
    let mut house = waiting();
    plug(&mut house, false);
    assert_eq!(presence(&house), Some(true));
    assert_eq!(house.h.tap(A), Started);
    let tapped_ms = house.h.now;
    house.until_it(20_000, |house| presence(house) == Some(false));
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.h.advance(tapped_ms + 60_000 - house.h.now);
    assert_eq!(house.h.access(), RfidAccess::Waiting);
}

/// The same with the badge that already holds the permission of the car that leaves, in a pause.
#[test]
fn a_restart_between_the_two_readings_of_an_absence_is_for_the_next_car() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(RESTED_MS);
    plug(&mut house, false);
    assert_eq!(presence(&house), Some(true));
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.until_it(20_000, |house| presence(house) == Some(false));
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.run(20_000);
    plug(&mut house, true);
    house.starts_once(from, 1_000);
    assert!(house.is_charging());
}

/// With the permission of the car that leaves, the same tap is a stop.
#[test]
fn a_tap_between_the_two_readings_by_the_badge_of_that_car_is_a_stop() {
    let mut house = before_the_slot();
    house.run(60_000);
    plug(&mut house, false);
    assert_eq!(presence(&house), Some(true));
    assert_eq!(house.h.tap(B), Ignored);
    assert_eq!(house.h.tap(A), Stopped);
}

#[test]
fn scenario_short_link_cut() {
    let mut house = charging();
    let from = house.h.sent.len();
    house.link_flap();
    house.run(60_000);
    assert!(house.is_charging());
    assert_eq!((house.h.count(from, "FS"), fe(&house, from)), (0, 0));
    assert_eq!(house.h.access(), RfidAccess::Granted);
}

#[test]
fn scenario_unplugged_during_a_link_cut() {
    let mut house = charging();
    cut_the_link(&mut house);
    house.h.ctl.awake_state = 0x01;
    let _lost = house.h.ctl.wake_by_itself(house.h.now);
    house.run(10_000);
    mend_the_link(&mut house);
    house.run(20_000);
    assert_eq!(house.closed(), [Gate::Rfid]);
    plug(&mut house, true);
    house.run(10_000);
    needs_a_new_tap(&mut house);
}

#[test]
fn scenario_controller_restarted() {
    for heard in [true, false] {
        let mut house = charging();
        let boot = house.h.ctl.boot(house.h.now, false);
        if heard {
            house.h.inject(&boot);
        } else {
            house.h.inject(&without_boot_notice(&boot));
            house.run(20_000);
        }
        assert_eq!(house.closed(), [Gate::Rfid], "{heard}");
        house.run(60_000);
        needs_a_new_tap(&mut house);
    }
    // Restarted in a link cut.
    let mut house = charging();
    cut_the_link(&mut house);
    let _lost = house.h.ctl.boot(house.h.now, false);
    house.run(10_000);
    mend_the_link(&mut house);
    house.run(60_000);
    needs_a_new_tap(&mut house);
}

#[test]
fn scenario_update_or_power_cut() {
    for handed_over in [false, true] {
        let mut house = charging();
        let settings = house.h.ch.settings();
        house.command(Command::Pause);
        house.run(RESTED_MS);
        let from = house.h.sent.len();
        if handed_over {
            house.h.restart_nova_handover(settings, house.h.now);
        } else {
            house.h.restart_nova(settings);
        }
        let state = house.h.ch.state(house.h.now);
        assert_eq!(state.requested, ControllerTarget::Pause);
        assert!(state.closed.contains(Gate::Rfid));
        house.run(120_000);
        assert_eq!(house.wakes(from), 0);
        assert_eq!(house.closed(), [Gate::Rfid]);
        needs_a_new_tap(&mut house);
    }
}

/// Nova starts beside a running charge: it pauses it first, and a tap waits for the off time.
#[test]
fn scenario_controller_already_charging() {
    let mut house = charging();
    let from = house.h.sent.len();
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
    house.until_it(10_000, |house| house.h.ctl.state == 0xFE);
    let paused_ms = house.h.now;
    let frames = house.h.control_frames_from(from);
    assert!(!frames.contains(&"FE"), "{frames:?}");
    house.run(5_000);
    let from = house.h.sent.len();
    assert_eq!(house.h.tap(A), Started);
    house.starts_once(from, MIN_OFF_MS);
    // `until_it` reads the sleep up to 500 ms late.
    assert!(house.first_wake(from).unwrap() + 500 >= paused_ms + MIN_OFF_MS);
}

#[test]
fn a_failed_update_gives_no_permission_and_takes_none() {
    let mut house = charging();
    house.h.hold_for_update(1);
    house.run(RESTED_MS);
    assert_eq!(house.closed(), [Gate::FirmwareUpdate]);
    let from = house.h.sent.len();
    house.h.hold_for_update(0);
    house.starts_once(from, 60_000);

    let mut house = waiting();
    house.h.hold_for_update(1);
    house.run(RESTED_MS);
    house.h.hold_for_update(0);
    needs_a_new_tap(&mut house);
}

/// Not even the installer: nothing is accepted before the record is read, or when it cannot be.
#[test]
fn an_unreadable_record_keeps_the_access_closed() {
    let mut house = charging();
    house.h.set_policy(RfidPolicy::default());
    house.run(RESTED_MS);
    assert_eq!(house.h.access(), RfidAccess::SettingsError);
    assert_eq!(house.closed(), [Gate::Rfid]);
    assert_eq!(house.h.tap(A), Ignored);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(rfid_gate())));
    house.stays_asleep(60_000);
    house.h.set_access(false, false);
    let from = house.h.sent.len();
    house.starts_once(from, 60_000);
}

// ---- The reader ---------------------------------------------------------------------------------

#[test]
fn scenario_reader_lost_during_a_charge() {
    let mut house = charging();
    house.h.badges.reader = false;
    house.run(120_000);
    assert!(house.is_charging());
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.plug(false);
    house.run(20_000);
    assert_eq!(house.h.access(), RfidAccess::ReaderError);
    plug(&mut house, true);
    house.run(20_000);
    assert_eq!(house.h.tap(B), Ignored);
    house.h.badges.reader = true;
    house.run(1_000);
    assert_eq!(house.h.access(), RfidAccess::Waiting);
    needs_a_new_tap(&mut house);
}

#[test]
fn scenario_reader_lost_before_the_slot() {
    let mut house = before_the_slot();
    house.h.badges.reader = false;
    house.stays_asleep((at(0, 21, 59) - house.h.unix_now_s().unwrap()) * 1_000);
    let from = house.h.sent.len();
    house.starts_once(from, 120_000);
}

#[test]
fn the_reader_fails_after_10_s_of_silence() {
    let mut house = waiting();
    house.h.hand_over_grid();
    house.h.badges.reader = false;
    house.h.advance(10_000);
    assert_eq!(house.h.access(), RfidAccess::Waiting);
    house.h.advance(1);
    assert_eq!(house.h.access(), RfidAccess::ReaderError);
}

// ---- Remote start -------------------------------------------------------------------------------

fn rfid_gate() -> Gates {
    let mut gates = Gates::NONE;
    gates.insert(Gate::Rfid);
    gates
}

/// [`waiting`], where a remote Resume may stand for a badge.
fn remote() -> House {
    let mut house = waiting();
    house.h.set_access(true, true);
    house.run(1_000);
    house
}

/// Charging for a minute by a remote Resume.
fn charging_remotely() -> House {
    let mut house = remote();
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 1_000);
    house
}

fn is_refused(house: &mut House, cmd: Command) {
    let (before, from) = (house.h.ch.state(house.h.now), house.h.sent.len());
    let refused = house.h.command(cmd);
    assert!(refused.is_err(), "{cmd:?}: {refused:?}");
    assert_eq!(house.h.ch.state(house.h.now), before, "{cmd:?}");
    assert_eq!(house.h.sent.len(), from, "{cmd:?}");
}

#[test]
fn scenario_default_policy() {
    let mut house = waiting();
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(rfid_gate())));
    needs_a_new_tap(&mut house);
}

#[test]
fn scenario_network_permission() {
    let mut house = remote();
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 1_000);
    assert_eq!(
        (house.h.badges.remote, house.h.access()),
        (1, RfidAccess::Granted)
    );
    house.plug(false);
    house.run(20_000);
    plug(&mut house, true);
    house.run(10_000);
    needs_a_new_tap(&mut house);
}

/// Any known badge stops it, and one that resumes it takes it over.
#[test]
fn scenario_stop_a_remote_charge_locally() {
    let mut house = remote();
    house.command(Command::Resume);
    house.run(60_000);
    assert_eq!(house.h.tap(B), Stopped);
    needs_a_new_tap(&mut house);

    let mut house = remote();
    house.command(Command::Resume);
    house.run(60_000);
    house.command(Command::Pause);
    house.run(RESTED_MS);
    assert_eq!(house.h.tap(B), Started);
    house.run(60_000);
    assert_eq!(house.h.tap(A), Ignored);
    assert_eq!(house.h.tap(B), Stopped);
}

#[test]
fn scenario_no_advance_remote_grant() {
    type Case = (&'static str, Option<Gate>, fn(&mut House));
    let cases: [Case; 6] = [
        ("absent", None, |house| {
            plug(house, false);
            house.run(20_000);
        }),
        ("stale", Some(Gate::ControllerFault), let_the_state_get_old),
        ("cut", Some(Gate::HeartbeatUnavailable), cut_the_link),
        // The delay timer keeps the lock, and the flag tells of a car: only the lock refuses.
        ("locked", None, |house| {
            house.h.ctl.delay_timer_window = true;
            house.h.ctl.extra_vflags = 0x0100;
            house.reboot();
            house.run(RESTED_MS);
            assert!(house.h.ctl.boot_locked);
        }),
        ("reader", None, |house| {
            house.h.badges.reader = false;
            house.run(10_001);
        }),
        ("reset", None, |house| {
            house.h.hold_local_resume(true);
        }),
    ];
    for (name, other, prepare) in cases {
        let mut house = remote();
        prepare(&mut house);
        // RFID refuses by itself: with a provisional permission it would not be in the answer.
        let mut closed = rfid_gate();
        if let Some(gate) = other {
            closed.insert(gate);
        }
        let refused = house.h.command(Command::Resume);
        assert_eq!(refused, Err(Rejected::GateClosed(closed)), "{name}");
        is_refused(&mut house, Command::Resume);
        assert_ne!(house.h.access(), RfidAccess::Granted, "{name}");
        house.h.ctl.clear_overrides();
        house.h.ctl.mute = false;
        house.h.ctl.delay_timer_window = false;
        house.h.ctl.extra_vflags = 0;
        house.h.hold_local_resume(false);
        house.h.badges.reader = true;
        plug(&mut house, true);
        house.run(20_000);
        needs_a_new_tap(&mut house);
    }
}

#[test]
fn scenario_option_withdrawn() {
    let mut house = remote();
    house.command(Command::Resume);
    house.run(60_000);
    house.h.set_access(true, false);
    assert_eq!(house.h.ctl.state, 0xFE);
    needs_a_new_tap(&mut house);
}

/// The oven runs: a badge is accepted, and a user can try again.
#[test]
fn a_remote_start_is_refused_under_load_shedding() {
    let mut house = shedding_waits();
    house.h.set_access(true, true);
    is_refused(&mut house, Command::Resume);
    assert_eq!(house.h.tap(A), Started);
}

/// Nothing had to resume, and the permission is given all the same.
#[test]
fn a_remote_start_in_a_wait_gives_the_permission_too() {
    let mut house = needing(car(), Mode::Scheduled, NIGHT, at(0, 18, 50));
    house.h.set_access(true, true);
    house.command(Command::Resume);
    assert_eq!(house.closed(), [Gate::Schedule]);
    house.stays_asleep((at(0, 21, 59) - house.h.unix_now_s().unwrap()) * 1_000);
    let from = house.h.sent.len();
    house.starts_once(from, 120_000);
}

#[test]
fn scenario_remote_resume_at_night() {
    let mut house = needing(car(), Mode::Solar, DAY, at(0, 12, 0));
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    assert_eq!(house.h.tap(A), Started);
    house.until_it(3_600_000, limit_is_reached);
    house.sun(NIGHT);
    house.run(RESTED_MS);
    house.h.set_access(true, true);
    house.h.flip_required();
    house.run(1_000);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    assert_eq!(house.h.ch.session_limit(), None);
    assert_eq!(house.h.access(), RfidAccess::Granted);
    house.stays_asleep(600_000);
    assert!(house.h.waits_for_sun());
    house.sun(DAY);
    house.starts_once(from, 600_000);
}

#[test]
fn scenario_remote_resume_refused() {
    // In Off.
    let mut house = at_its_limit();
    house.h.set_access(true, true);
    house.command(Command::SetMode(Mode::Off));
    house.run(RESTED_MS);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::ModeOff));
    assert!(limit_is_reached(&house));
    assert_eq!(house.h.access(), RfidAccess::Waiting);
    // In the minimum off time.
    let mut house = charging();
    house.h.set_access(true, true);
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    house.until_it(600_000, |house| house.h.ctl.state == 0xFE);
    house.h.flip_required();
    let from = house.h.sent.len();
    let refused = house.h.command(Command::Resume);
    assert!(
        matches!(refused, Err(Rejected::TooSoon { .. })),
        "{refused:?}"
    );
    assert!(limit_is_reached(&house));
    assert_eq!(house.h.access(), RfidAccess::Waiting);
    house.stays_asleep(120_000);
    assert_eq!(fe(&house, from), 0);
}

/// The first check passes, then the evaluation of the same call reads the oven: the limit stays, with
/// free access too.
#[test]
fn a_remote_start_refused_by_the_second_check_changes_nothing() {
    for (required, access) in [(true, RfidAccess::Waiting), (false, RfidAccess::Free)] {
        let mut house = at_its_limit();
        house.h.set_access(required, required);
        house.run(1_000);
        shed(&mut house);
        house.sun = HEAVY;
        house.reading();
        house.h.hand_over_grid();
        let from = house.h.sent.len();
        let refused = house.h.command(Command::Resume);
        let Err(Rejected::GateClosed(closed)) = refused else {
            panic!("{refused:?}");
        };
        assert!(closed.contains(Gate::BelowMinimum), "{closed:?}");
        assert!(limit_is_reached(&house));
        assert_eq!(house.h.access(), access);
        house.sun(DAY);
        house.stays_asleep(300_000);
        assert_eq!(fe(&house, from), 0);
    }
}

/// Ordinary refusals of a remote Resume stay, also before the pause of the gate is read.
#[test]
fn a_remote_start_in_the_off_time_is_too_soon() {
    for read in [true, false] {
        let mut house = charging();
        house.h.set_access(true, true);
        if !read {
            house.h.ctl.override_next("FS", Override::Mute);
        }
        assert_eq!(house.h.tap(A), Stopped);
        assert_eq!(house.h.ctl.state == 0xFE, read);
        let refused = house.h.command(Command::Resume);
        assert!(
            matches!(refused, Err(Rejected::TooSoon { .. })),
            "{read}: {refused:?}"
        );
        assert_eq!(house.h.access(), RfidAccess::Waiting);
        house.run(10_000);
        house.stays_asleep(60_000);
    }
}

#[test]
fn scenario_local_attempt() {
    // A slot that opens, the button, a Boost, and a car that comes.
    let mut house = needing(car(), Mode::Scheduled, NIGHT, at(0, 18, 50));
    house.h.set_access(true, true);
    let from = house.h.sent.len();
    is_refused(&mut house, Command::Boost { duration_s: None });
    press(&mut house);
    plug(&mut house, false);
    house.run(20_000);
    plug(&mut house, true);
    house.run((at(0, 23, 0) - house.h.unix_now_s().unwrap()) * 1_000);
    assert_eq!((house.wakes(from), house.h.badges.remote), (0, 0));
    // The mode, from another one and from Off.
    house.command(Command::SetMode(Mode::Normal));
    house.run(60_000);
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.command(Command::SetMode(Mode::Normal));
    house.run(60_000);
    let action = press(&mut house);
    assert_ne!(action, ButtonAction::Resumed);
    house.run(60_000);
    assert_eq!((house.wakes(from), house.h.badges.remote), (0, 0));
    assert_eq!(house.h.access(), RfidAccess::Waiting);
}

// ---- The console --------------------------------------------------------------------------------

#[test]
fn the_console_wakes_nothing_without_a_permission() {
    let mut house = waiting();
    let refused = house.h.console("$FE").expect_err("a wake");
    assert_eq!(refused.result, ConsoleResult::Refused(ConsoleRefused::Rfid));
    let reads = house.h.console("$GS").expect("a read");
    assert!(house.h.console_outcome(reads).is_some());
    house.stays_asleep(60_000);
    assert_eq!(house.h.console_bodies(), ["GS"]);
}

/// Accepted with a permission that is gone when the link would send it.
#[test]
fn a_console_wake_is_judged_again_before_it_leaves() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(RESTED_MS);
    // A frame is on its way: the console waits for its answer.
    while house.h.ch.poll_transmit(house.h.now).is_none() {
        house.h.now += 1;
        house.h.ch.handle_tick(house.h.now);
    }
    let id = house.h.console("$FE").expect("accepted");
    assert!(house.h.console_outcome(id).is_none());
    house.h.remove_badge(A);
    house.run(5_000);
    let outcome = house.h.console_outcome(id).expect("ended");
    assert_eq!(outcome.result, ConsoleResult::Refused(ConsoleRefused::Rfid));
    assert!(house.h.console_bodies().is_empty());
    assert_eq!(house.h.ctl.state, 0xFE);
}

/// The events and the state name no badge: a start by badge looks like any other.
#[test]
fn a_tap_leaves_no_button_event() {
    let mut house = waiting();
    let from = house.h.events.len();
    assert_eq!(house.h.tap(A), Started);
    house.run(10_000);
    let button = |e: &evse_core::charger::Event| matches!(e.kind, EventKind::Button { .. });
    assert!(!house.h.events[from..].iter().any(button));
}
