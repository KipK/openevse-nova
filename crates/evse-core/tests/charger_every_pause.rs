//! A sleep that Nova cannot explain is a user pause, a resume is final, and the boot lock is released
//! in every pause (change `m4-unlock-every-pause`): the scenarios of `charge-control` that are new.
//! Those that existed before are in the files of their subject. Every frame also meets the oracles
//! of `charger_support` (I1, I2). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::by_nova;
use charger_support::house::House;
use charger_support::week::*;
use evse_core::charger::{
    ChargeStatus, Command, Mode, PauseCause, DEFAULT_RESUME_DWELL_MS, MIN_OFF_MS,
};
use evse_core::constraints::Gate;
use link_support::{Cause, FrontButton, Override};
use rapi::link::{Health, RunOp, RunOutcome};

const BY_OFF: ChargeStatus = by_nova(PauseCause::ModeOff);
const DWELL_MS: u64 = DEFAULT_RESUME_DWELL_MS as u64;
/// From a start of Nova to the release: the minimum off time, then the readings of a resync.
const UNLOCK_MS: u64 = MIN_OFF_MS + 15_000;

/// Mode Normal, charging for minutes, with current for everyone.
fn charging_with(button: FrontButton) -> House {
    let mut ctl = car();
    ctl.button = button;
    let mut house = House::with_schedule(ctl, Mode::Normal, night(), DAY, Some(at(0, 12, 0)));
    shed(&mut house);
    house.run(120_000);
    assert!(house.is_charging());
    house
}

fn charging() -> House {
    charging_with(FrontButton::Obeys)
}

/// Nova alone restarts, with the settings that it stored.
fn restart_nova(house: &mut House) {
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
}

/// A wait of Nova's for the load shedding, for a minute.
fn shed_with(button: FrontButton) -> House {
    let mut house = charging_with(button);
    house.sun(HEAVY);
    house.run(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    house
}

/// The power is back for the car: one start, after the dwell.
fn starts_after_the_dwell(house: &mut House) {
    let from = house.h.sent.len();
    house.sun(DAY);
    house.until_it(60_000, |house| house.closed().is_empty());
    let open = house.h.now;
    // `until_it` looks every 100 ms.
    house.starts_once(from, DWELL_MS + 5_000);
    assert!(house.first_wake(from).unwrap() + 100 >= open + DWELL_MS);
}

/// `$FS`, then one `$SB` that wakes nothing, once the minimum off time of this start has passed.
fn is_released_after_a_start(house: &mut House, status: ChargeStatus) {
    let (from, started) = (house.h.sent.len(), house.h.now);
    let unlocks = house.h.unlocks.len();
    assert!(house.h.ctl.boot_locked);
    restart_nova(house);
    house.stays_asleep(UNLOCK_MS);
    assert_eq!(house.h.status(), status);
    assert_eq!(house.h.unlocks.len(), unlocks + 1);
    let frames = house.h.control_frames_from(from);
    assert_eq!(
        frames.iter().filter(|f| **f == "SB").count(),
        1,
        "{frames:?}"
    );
    assert!(!frames.contains(&"FE"));
    let sb = house.h.index_of(from, "SB").unwrap();
    assert!(house.h.index_of(from, "FS").unwrap() < sb);
    assert!(house.h.sent[sb].at_ms >= started + MIN_OFF_MS);
    assert!(!house.h.ctl.boot_locked);
}

// ---- The boot lock does not outlast a pause ------------------------------------------------------

#[test]
fn scenario_controller_then_nova_restarted() {
    for there in [true, false] {
        let mut house = charging();
        house.command(Command::SetMode(Mode::Off));
        house.run(10_000);
        house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
        house.reboot();
        house.run(5_000);
        is_released_after_a_start(&mut house, BY_OFF);
        let state = house.h.ch.state(house.h.now);
        assert_eq!(state.vehicle_connected, Some(there));
        // Off stays Off, and its end starts the charge.
        house.stays_asleep(600_000);
        house.h.ctl.awake_state = 0x03;
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Normal));
        house.starts_once(from, 5_000);
        assert_eq!(house.h.count(from, "SB"), 0);
    }
}

#[test]
fn scenario_user_pause_then_both_restarted() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(10_000);
    house.reboot();
    house.run(5_000);
    is_released_after_a_start(&mut house, BY_USER);
    house.stays_asleep(600_000);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 5_000);
    assert_eq!(house.h.count(from, "SB"), 0);
}

// ---- A sleep that Nova cannot explain is a user pause --------------------------------------------

/// The controller wakes from its own sleep, by its delay timer for instance: no press can have done it.
#[test]
fn scenario_wake_without_a_button() {
    for button in [FrontButton::Obeys, FrontButton::Absent] {
        let mut house = charging_with(button);
        house.stop_by_itself();
        house.run(60_000);
        for _ in 0..3 {
            let from = house.h.sent.len();
            let awake = house.h.ctl.wake_by_itself(house.h.now);
            let woken = house.h.now;
            house.h.inject(&awake);
            house.run(1_000);
            let fs = house.h.index_of(from, "FS").expect("no $FS");
            assert!(house.h.sent[fs].at_ms <= woken + 1_000);
            house.stays_asleep(120_000);
            assert_eq!(house.h.status(), BY_USER, "{button:?}");
        }
        let from = house.h.sent.len();
        house.command(Command::Resume);
        house.starts_once(from, 5_000);
    }
}

#[test]
fn scenario_nova_restarted_in_off_then_normal_behind_a_closed_gate() {
    let mut house = charging();
    house.command(Command::SetMode(Mode::Off));
    house.run(10_000);
    restart_nova(&mut house);
    house.run(60_000);
    house.sun(HEAVY);
    house.run(20_000);
    house.command(Command::SetMode(Mode::Normal));
    house.stays_asleep(120_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    starts_after_the_dwell(&mut house);
}

/// D1, case 1: `$AT 00` is lost, so no state is known before the sleep of the `$FS` sent again.
#[test]
fn scenario_controller_reboot_with_its_first_notice_lost() {
    for button in [FrontButton::Obeys, FrontButton::Absent, FrontButton::Kept] {
        let mut house = shed_with(button);
        let from = house.h.sent.len();
        let boot = house.h.ctl.boot(house.h.now, false);
        let ab = boot.windows(4).position(|w| w == b"$AB ").unwrap();
        house.h.inject(&boot[ab..]);
        house.stays_asleep(60_000);
        assert!(house.h.count(from, "FS") > 0);
        assert_eq!(house.h.status(), WAITS, "{button:?}");
        starts_after_the_dwell(&mut house);
    }
}

/// Spec `charge-control`, "Vehicle not seen under the boot lock" (change `m5-plug-visible`): a car that
/// waits is never reported gone while its controller cannot read the pilot.
#[test]
fn scenario_vehicle_not_seen_under_the_boot_lock() {
    let mut house = shed_with(FrontButton::Kept);
    let boot = house.h.ctl.boot(house.h.now, false);
    let ab = boot.windows(4).position(|w| w == b"$AB ").unwrap();
    house.h.inject(&boot[ab..]);
    house.stays_asleep(60_000);
    house.sun(DAY);
    let waited_locked = std::cell::Cell::new(false);
    house.until_it(120_000, |house| {
        assert_ne!(house.h.status(), ChargeStatus::Disconnected);
        if house.h.ctl.boot_locked && house.closed().is_empty() {
            waited_locked.set(true);
        }
        house.is_charging()
    });
    assert!(waited_locked.get(), "every gate open under the lock");
}

/// The line is silent until the mode is chosen. Leaving Off is a decision made before the sleep was
/// known: it does not end it.
#[test]
fn scenario_normal_chosen_before_the_first_reading() {
    let mut house = charging();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.h.ctl.mute = true;
    restart_nova(&mut house);
    house.run(1_000);
    assert_eq!(house.h.ch.link().snapshot().state, None);
    house.command(Command::SetMode(Mode::Normal));
    house.h.ctl.mute = false;
    house.stays_asleep(600_000);
    assert_eq!((house.h.status(), house.closed()), (BY_USER, vec![]));
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 5_000);
}

#[test]
fn scenario_nova_restarted_during_a_charge_pause_of_the_user() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(60_000);
    restart_nova(&mut house);
    house.stays_asleep(600_000);
    assert_eq!((house.h.status(), house.closed()), (BY_USER, vec![]));
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 5_000);
}

/// D1, case 3. A press could have woken and stopped the controller in the cut: then it is a user pause.
#[test]
fn scenario_vehicle_plugged_in_during_a_cut() {
    for (button, held) in [
        (FrontButton::Obeys, false),
        (FrontButton::Absent, false),
        (FrontButton::Kept, true),
    ] {
        let mut house = shed_with(button);
        house.h.ctl.mute = true;
        house.until_it(30_000, |house| house.h.health() == Health::Down);
        let plugged_in = house.h.ctl.at_line();
        house.h.receive(&plugged_in);
        let read = house.h.ch.link().snapshot().state.unwrap();
        assert_eq!((read.value, read.observed_at_ms), (0xFE, house.h.now));
        assert_eq!(house.h.health(), Health::Down);
        house.h.ctl.mute = false;
        house.stays_asleep(60_000);
        assert_eq!(house.h.health(), Health::Up);
        if held {
            assert_eq!(house.h.status(), BY_USER);
            house.sun(DAY);
            house.stays_asleep(300_000);
        } else {
            assert_eq!(house.h.status(), WAITS, "{button:?}");
            starts_after_the_dwell(&mut house);
        }
    }
}

/// The failure mode "Resume in the same turn": the sleep read after the resume wins.
#[test]
fn a_sleep_read_after_a_resume_needs_a_new_one() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(60_000);
    // `$SC` first, with no answer yet.
    house.h.ctl.override_next("SC", Override::Mute);
    house.command(Command::SetPermanentLimit { limit_ma: 10_000 });
    house.command(Command::Resume);
    let from = house.h.sent.len();
    let awake = house.h.ctl.wake_by_itself(house.h.now);
    let asleep = house.h.ctl.sleep_by_itself(house.h.now, Cause::Own);
    house.h.ch.handle_bytes(house.h.now, &awake);
    house.h.inject(&asleep);
    house.stays_asleep(300_000);
    assert_eq!((house.h.count(from, "FE"), house.h.status()), (0, BY_USER));
}

// ---- A cancelled resume becomes Nova's own pause -------------------------------------------------

/// D1, case 2, whatever the final answer: the controller stays asleep, and the later `$FS` explains it.
#[test]
fn scenario_gate_closed_right_after_an_accepted_fe() {
    for answer in [Override::Ok(""), Override::Nk("")] {
        let mut house = charging();
        house.command(Command::Pause);
        house.run(60_000);
        house.h.ctl.at_events = false;
        house.h.ctl.override_next("FE", answer.clone());
        let from = house.h.sent.len();
        house.h.ch.command(house.h.now, Command::Resume).unwrap();
        house.h.resumes.push(house.h.now);
        while house.h.count(from, "FE") == 0 {
            for chunk in house.h.send_one().expect("a frame before $FE") {
                house.h.receive(&chunk);
            }
        }
        let rc = house.h.ch.link().snapshot().run_command.expect("$FE");
        assert_eq!(rc.op, RunOp::Enable);
        assert!(matches!(
            rc.outcome,
            RunOutcome::Accepted | RunOutcome::Refused
        ));
        house.gate(true);
        house.stays_asleep(60_000);
        assert!(house.h.count(from, "FS") > 0);
        assert_eq!(house.h.status(), WAITS, "{answer:?}");
        let from = house.h.sent.len();
        house.gate(false);
        house.stays_asleep(DWELL_MS - 1_000);
        house.starts_once(from, 5_000);
    }
}

/// Whether the `$FE` woke the controller or not, the pause wins, and only a new resume starts the charge.
#[test]
fn scenario_pause_after_an_unanswered_fe() {
    for lost in [Override::Mute, Override::ReplyLost] {
        let mut house = charging();
        house.command(Command::Pause);
        house.run(60_000);
        house.h.ctl.at_events = false;
        house.h.ctl.override_next("FE", lost.clone());
        let from = house.h.sent.len();
        house.command(Command::Resume);
        assert_eq!(house.h.count(from, "FE"), 1);
        house.run(1_000);
        let woken = house.h.ctl.state == 0x03;
        house.command(Command::Pause);
        house.run(10_000);
        assert_eq!(house.h.count(from, "FS") > 0, woken, "{lost:?}");
        house.run(300_000);
        assert_eq!((house.h.ctl.state, house.h.status()), (0xFE, BY_USER));
        assert_eq!(house.h.count(from, "FE"), 1, "{lost:?}");
        house.command(Command::Resume);
        house.run(5_000);
        assert_eq!(house.h.count(from, "FE"), 2, "{lost:?}");
        assert!(house.is_charging());
    }
}

// ---- Choosing Solar or Scheduled ends a user pause -----------------------------------------------

#[test]
fn scenario_scheduled_after_a_nova_restart() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(60_000);
    restart_nova(&mut house);
    house.h.set_wall_clock(at(0, 19, 0));
    house.run(60_000);
    assert_eq!(house.h.status(), BY_USER);
    house.command(Command::SetMode(Mode::Scheduled));
    house.stays_asleep(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    next_slot_starts(&mut house);
}
