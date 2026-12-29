//! Change `m2-ota-not-while-charging`, group 1: the firmware update hold
//! (`Charger::hold_for_update`), the hand-over hint (`Charger::with_start_hint`),
//! `charge_in_progress` and the debug console during the hold. One test per scenario of the
//! spec deltas `charge-control` and `debug-console` (design D1, D2, D4, D5; invariants I1,
//! I4, I5, I7). L1.
//!
//! Oracles: the frames Nova writes, the fake controller's state and the charger's public
//! state, never its latches.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, normal, ChargerHarness, BY_USER};
use evse_core::charger::{
    charge_in_progress, ButtonAction, ChargeStatus, Command, EventKind, Mode, PauseCause, Rejected,
    UpdateHold, UserSettings, HANDOVER_MAX_MS, HOLD_MAX_MS, MIN_OFF_MS,
};
use evse_core::constraints::{ControllerTarget, Gate};
use link_support::{line, Cause, FakeController};
use rapi::link::{ConsoleRefused, ConsoleRequest, ConsoleResult, Health, CONSOLE_SEND_WINDOW_MS};
use rapi::ConsoleCommand;

/// Default dwell of every gate before Nova resumes its own pause (D5 of `m1-charge-control`).
const DWELL_MS: u64 = 30_000;

/// A vehicle connected in state B, not charging, `$AT` events on.
fn vehicle_in_b() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0x02;
    ctl.awake_state = 0x02;
    ctl.elapsed_s = 0;
    ctl.at_events = true;
    ctl
}

/// Settled past Nova's start window, the button owned.
fn settled(ctl: FakeController) -> ChargerHarness {
    let mut h = ChargerHarness::started(ctl, 32_000);
    h.advance(60_000);
    assert!(h.ch.state(h.now).button_owned);
    h
}

fn wakes(h: &ChargerHarness, from: usize) -> usize {
    h.wakes_from(from).count()
}

/// The hold raised on a vehicle in B: Nova's `$FS` sleeps the controller. Returns the time
/// the hold was raised.
fn held_in_b(upload: u32) -> (ChargerHarness, u64) {
    let mut h = settled(vehicle_in_b());
    let t0 = h.now;
    assert!(!h.hold_for_update(upload));
    assert_eq!(h.ctl.state, 0xFE);
    (h, t0)
}

fn closed(h: &ChargerHarness, gate: Gate) -> bool {
    h.ch.state(h.now).closed.contains(gate)
}

fn console_request(h: &ChargerHarness, id: u32, command: ConsoleCommand) -> ConsoleRequest {
    ConsoleRequest {
        id,
        command,
        send_by_ms: h.now + CONSOLE_SEND_WINDOW_MS,
    }
}

// ---- 1.2: the hold and its bound (I4) -------------------------------------------------

#[test]
fn scenario_hold_during_a_connected_vehicle() {
    let mut h = settled(vehicle_in_b());
    assert_eq!(h.status(), ChargeStatus::Connected);
    let from = h.sent.len();
    let t0 = h.now;
    assert!(!h.hold_for_update(7));
    assert_eq!(
        h.control_frames_from(from).first(),
        Some(&"FS"),
        "{:?}",
        h.bodies_from(from)
    );
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    let state = h.ch.state(h.now);
    assert!(state.closed.contains(Gate::FirmwareUpdate));
    assert_eq!(state.requested, ControllerTarget::Pause);
    assert_eq!(
        state.update_hold,
        Some(UpdateHold {
            upload: 7,
            since_ms: t0
        })
    );
    // Nova's own `$FS`, accepted, then a sleeping reading: the pause proof of D7.
    assert!(state.pause_confirmed_at_ms.is_some_and(|at| at >= t0));
}

#[test]
fn scenario_hold_that_outlives_its_bound() {
    let (mut h, t0) = held_in_b(1);
    let from = h.sent.len();
    let mut reported = Vec::new();
    // Core 1 gives the number before every input call; here once a second.
    while h.now < t0 + HOLD_MAX_MS + 60_000 {
        h.advance(1000);
        if h.hold_for_update(1) {
            reported.push(h.now);
        }
        let in_bound = h.now < t0 + HOLD_MAX_MS;
        assert_eq!(closed(&h, Gate::FirmwareUpdate), in_bound, "at {}", h.now);
        assert_eq!(h.ch.state(h.now).update_hold.is_some(), in_bound);
    }
    assert_eq!(reported, vec![t0 + HOLD_MAX_MS], "warning reported once");
    // The pause then ends by the resume rules: after the dwell from the gate's opening.
    let fe = h.index_of(from, "FE").expect("Nova resumes its own pause");
    assert!(h.sent[fe].at_ms >= t0 + HOLD_MAX_MS + DWELL_MS);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.ctl.state, 0x02);
}

#[test]
fn scenario_new_upload_number() {
    let (mut h, t0) = held_in_b(1);
    h.advance(10_000);
    h.hold_for_update(0);
    assert!(!closed(&h, Gate::FirmwareUpdate));
    assert_eq!(h.ch.state(h.now).update_hold, None);
    h.advance(1000);
    let t1 = h.now;
    h.hold_for_update(2);
    assert!(closed(&h, Gate::FirmwareUpdate));
    assert_eq!(
        h.ch.state(h.now).update_hold,
        Some(UpdateHold {
            upload: 2,
            since_ms: t1
        })
    );
    // The same number given again after a 0 keeps its first time: the bound never restarts.
    h.advance(1000);
    h.hold_for_update(0);
    h.hold_for_update(2);
    assert_eq!(h.ch.state(h.now).update_hold.map(|u| u.since_ms), Some(t1));
    h.advance(t1 + HOLD_MAX_MS - 1 - h.now);
    assert!(
        closed(&h, Gate::FirmwareUpdate),
        "closed until the new bound"
    );
    h.advance(1);
    assert!(!closed(&h, Gate::FirmwareUpdate), "open at {}", h.now);
    assert!(t1 + HOLD_MAX_MS > t0 + HOLD_MAX_MS);
}

// ---- 1.3: release through the resume rules (I5) --------------------------------------

#[test]
fn scenario_hold_released() {
    let (mut h, t0) = held_in_b(1);
    let from = h.sent.len();
    h.advance(10_000);
    h.hold_for_update(0);
    assert_eq!(h.status(), by_nova(PauseCause::Gate), "the dwell runs");
    h.advance(t0 + 40_000 - 1 - h.now);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
    h.advance(60_000);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
    let fe = h.index_of(from, "FE").unwrap();
    assert!(h.sent[fe].at_ms >= t0 + 40_000);
    assert_eq!(h.ctl.state, 0x02);
}

#[test]
fn scenario_resume_refused_during_the_hold() {
    let (mut h, _) = held_in_b(1);
    h.advance(MIN_OFF_MS * 3);
    let from = h.sent.len();
    let Err(Rejected::GateClosed(gates)) = h.command(Command::Resume) else {
        panic!("resume accepted during the hold");
    };
    assert!(gates.contains(Gate::FirmwareUpdate));
    assert_eq!(Gate::FirmwareUpdate.reason(), "firmware update");
    assert!(h.control_frames_from(from).is_empty());
    h.advance(60_000);
    assert_eq!(wakes(&h, from), 0);
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_short_press_during_the_hold() {
    let (mut h, _) = held_in_b(1);
    h.advance(MIN_OFF_MS * 3);
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    assert_eq!(an, line("AN 0"), "the button is Nova's");
    h.inject(&an);
    assert!(h.control_frames_from(from).is_empty());
    let refused: Vec<_> = h.events[events..]
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Button {
                action: ButtonAction::ResumeRefused(gates),
                ..
            } => Some(gates),
            _ => None,
        })
        .collect();
    assert_eq!(refused.len(), 1, "{:?}", &h.events[events..]);
    assert!(refused[0].contains(Gate::FirmwareUpdate));
    h.advance(60_000);
    assert_eq!(wakes(&h, from), 0);
}

#[test]
fn scenario_user_pause_kept_across_the_hold() {
    let mut h = settled(vehicle_in_b());
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&bytes);
    assert_eq!(h.status(), BY_USER);
    let from = h.sent.len();
    h.hold_for_update(1);
    h.advance(10_000);
    h.hold_for_update(0);
    h.advance(120_000);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
    assert_eq!(h.status(), BY_USER);
}

/// I5: a user pause and mode Off made before or during the hold survive its release.
#[test]
fn user_pause_and_mode_off_survive_the_release() {
    for (cmd, cause) in [
        (Command::Pause, PauseCause::UserPause),
        (Command::SetMode(Mode::Off), PauseCause::ModeOff),
    ] {
        for during in [false, true] {
            let mut h = settled(vehicle_in_b());
            if !during {
                h.command(cmd).unwrap();
            }
            let from = h.sent.len();
            h.hold_for_update(1);
            h.advance(5000);
            if during {
                h.command(cmd).unwrap();
            }
            h.advance(5000);
            h.hold_for_update(0);
            h.advance(120_000);
            assert_eq!(wakes(&h, from), 0, "{cmd:?} during {during}");
            assert_eq!(h.status(), by_nova(cause), "{cmd:?} during {during}");
            assert_eq!(h.ctl.state, 0xFE);
        }
    }
}

// ---- 1.5: the hand-over hint (I7) -------------------------------------------------------

/// The update held a vehicle in B asleep, then the switch restart: a new run, with or
/// without the hint created at the restart.
fn restarted_after_a_held_update(settings: UserSettings, hint: bool) -> ChargerHarness {
    let (mut h, _) = held_in_b(1);
    h.advance(45_000);
    if hint {
        let now = h.now;
        h.restart_nova_handover(settings, now);
    } else {
        h.restart_nova(settings);
    }
    h
}

#[test]
fn scenario_sleeping_controller_after_an_update_hand_over() {
    let mut h = restarted_after_a_held_update(normal(32_000), true);
    let (start, from) = (h.nova_start_ms, h.sent.len());
    assert_eq!(h.health(), Health::Up);
    assert!(
        matches!(
            h.status(),
            ChargeStatus::Paused {
                by: evse_core::charger::PausedBy::Nova(_)
            }
        ),
        "{:?}",
        h.status()
    );
    assert_eq!(
        h.ch.state(h.now).vehicle_connected,
        Some(false),
        "fake keeps no flag"
    );
    // Every gate is open from the new run's start: the dwell runs from there.
    assert!(h.ch.state(h.now).closed.is_empty());
    h.advance(MIN_OFF_MS - 1);
    assert_eq!(wakes(&h, from), 0, "not within the minimum off time");
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
    let fe = h.index_of(from, "FE").unwrap();
    assert!(h.sent[fe].at_ms >= start + MIN_OFF_MS);
    assert!(
        h.sent[fe].at_ms >= start + DWELL_MS,
        "dwell after every gate opened"
    );
    assert_eq!(h.ctl.state, 0x02, "back to the vehicle's state");
}

/// The pause taken over from the update is Nova's own: it waits the dwell after every gate
/// reopened, not only the minimum off time.
#[test]
fn hand_over_pause_waits_the_dwell_after_a_gate_reopens() {
    let mut h = restarted_after_a_held_update(normal(32_000), true);
    let from = h.sent.len();
    h.set_installer_max(0);
    assert!(h
        .ch
        .state(h.now)
        .closed
        .contains(Gate::InstallerConfigInvalid));
    h.advance(MIN_OFF_MS + 10_000);
    assert_eq!(wakes(&h, from), 0, "a gate is closed");
    h.set_installer_max(32_000);
    let reopened = h.now;
    assert!(h.ch.state(h.now).closed.is_empty());
    h.advance(DWELL_MS - 1);
    assert_eq!(wakes(&h, from), 0, "within the dwell");
    h.advance(60_000);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
    let fe = h.index_of(from, "FE").unwrap();
    assert!(h.sent[fe].at_ms >= reopened + DWELL_MS);
}

#[test]
fn scenario_sleeping_controller_without_a_hand_over() {
    let mut h = restarted_after_a_held_update(normal(32_000), false);
    let from = h.sent.len();
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_hand_over_with_mode_off_restored() {
    let off = UserSettings {
        mode: Mode::Off,
        ..normal(32_000)
    };
    let mut h = restarted_after_a_held_update(off, true);
    let from = h.sent.len();
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

#[test]
fn scenario_controller_awake_at_the_first_reading() {
    let mut h = settled(vehicle_in_b());
    let now = h.now;
    h.restart_nova_handover(normal(32_000), now);
    assert_eq!(h.status(), ChargeStatus::Connected);
    h.advance(5000);
    let from = h.sent.len();
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&bytes);
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0);
}

#[test]
fn scenario_controller_reboot_before_the_first_reading() {
    let (mut h, _) = held_in_b(1);
    h.advance(45_000);
    h.ctl.mute = true;
    let now = h.now;
    h.restart_nova_handover(normal(32_000), now);
    h.advance(200);
    assert!(h.ch.link().snapshot().state.is_none(), "no reading yet");
    // The controller reboots and its delay timer sleeps it: its `$AB` reaches Nova first.
    // No `$AT` after it, so the first reading is the resync's `$GS`, with the link up: only
    // the reboot discards the hint.
    h.ctl.at_events = false;
    h.ctl.mute = false;
    let ab = h.ctl.reboot(h.now, 0xFE);
    h.inject(&ab);
    h.advance_until(30_000, |h| h.health() == Health::Up);
    let from = h.sent.len();
    assert!(h.has_event(EventKind::ControllerRebooted { lost_notice: false }));
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
}

#[test]
fn scenario_first_sleeping_report_while_the_link_is_down() {
    let (mut h, _) = held_in_b(1);
    h.advance(45_000);
    h.ctl.mute = true;
    let now = h.now;
    h.restart_nova_handover(normal(32_000), now);
    h.advance_until(HANDOVER_MAX_MS / 2, |h| h.health() == Health::Down);
    assert!(h.now - h.nova_start_ms < HANDOVER_MAX_MS);
    assert!(h.ch.link().snapshot().state.is_none(), "no reading yet");
    // An unsolicited `$AT FE` before the resync (the vehicle unplugged while asleep).
    h.ctl.mute = false;
    let at = h.ctl.at_line();
    h.receive(&at);
    assert_eq!(h.health(), Health::Down, "received while the link is down");
    h.advance_until(30_000, |h| h.health() == Health::Up);
    let from = h.sent.len();
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
}

/// I7 "received with the link up": an unsolicited `$AT FE` that arrives while the link
/// still resyncs is a change the controller made by itself, not the update's sleep.
#[test]
fn first_sleeping_report_during_the_resync_is_an_unexplained_stop() {
    let (mut h, _) = held_in_b(1);
    h.advance(45_000);
    h.ctl.mute = true;
    let now = h.now;
    h.restart_nova_handover(normal(32_000), now);
    h.advance(100);
    assert_eq!(h.health(), Health::Syncing);
    h.ctl.mute = false;
    let at = h.ctl.at_line();
    h.receive(&at);
    assert_eq!(h.health(), Health::Syncing, "received during the resync");
    h.advance_until(30_000, |h| h.health() == Health::Up);
    let from = h.sent.len();
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
}

#[test]
fn scenario_hand_over_hint_expires() {
    let (mut h, _) = held_in_b(1);
    h.advance(45_000);
    h.ctl.mute = true;
    let now = h.now;
    h.restart_nova_handover(normal(32_000), now);
    h.advance(20_000);
    assert!(h.ch.link().snapshot().state.is_none(), "no reading yet");
    h.ctl.mute = false;
    h.advance_until(30_000, |h| h.health() == Health::Up);
    let from = h.sent.len();
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
}

/// The hint counts only within `HANDOVER_MAX_MS` of the creation time given with it, not of
/// the first input call: a charger created 15 s before its first reading gets no hand-over.
#[test]
fn hand_over_hint_bound_runs_from_the_creation_time() {
    for (created_before_ms, handed_over) in
        [(HANDOVER_MAX_MS - 100, true), (HANDOVER_MAX_MS, false)]
    {
        let (mut h, _) = held_in_b(1);
        h.advance(45_000);
        let created = h.now - created_before_ms;
        h.restart_nova_handover(normal(32_000), created);
        let reading = h.ch.link().snapshot().state.expect("first reading");
        assert!(reading.observed_at_ms - created >= created_before_ms);
        assert_eq!(h.status() != BY_USER, handed_over, "{created_before_ms}");
    }
}

// ---- 1.6: charge in progress (D1) --------------------------------------------------------

#[test]
fn charge_in_progress_only_for_a_fresh_charging_reading() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 32_000);
    let state = h.ch.state(h.now);
    assert_eq!(state.status, ChargeStatus::Charging);
    let now = h.now;
    assert!(charge_in_progress(&state, now, now, 1000));
    assert!(charge_in_progress(&state, now, now + 1000, 1000));
    assert!(!charge_in_progress(&state, now, now + 1001, 1000), "stale");
    assert!(
        charge_in_progress(&state, now + 5, now, 1000),
        "read just after"
    );

    // Sleeping, with the charging flag 0x0040 frozen from C (A20).
    h.inject(&line("AT fe 03 32 0140"));
    let vflags = h.ch.link().snapshot().vflags.map(|o| o.value);
    assert!(
        vflags.is_some_and(|flags| flags & 0x0040 != 0),
        "{vflags:x?}"
    );
    let asleep = h.ch.state(h.now);
    assert!(matches!(asleep.status, ChargeStatus::Paused { .. }));
    assert!(!charge_in_progress(&asleep, h.now, h.now, 1000));

    // B, not charging.
    let h = settled(vehicle_in_b());
    let state = h.ch.state(h.now);
    assert_eq!(state.status, ChargeStatus::Connected);
    assert!(!charge_in_progress(&state, h.now, h.now, 1000));

    // Unknown: the link is down.
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 32_000);
    h.ctl.mute = true;
    h.advance_until(60_000, |h| h.health() == Health::Down);
    let state = h.ch.state(h.now);
    assert_eq!(state.status, ChargeStatus::Unknown);
    assert!(!charge_in_progress(&state, h.now, h.now, 1000));
}

/// A fresh 0x03 does not make a charge in progress while the link resyncs: "with the link
/// up" (D1). The status alone still reads `charging` from the reading before the reboot.
#[test]
fn charge_in_progress_needs_the_link_up() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 32_000);
    h.advance(5_000);
    let read_at = h.ch.link().snapshot().state.map(|o| o.observed_at_ms);
    let read_at = read_at.expect("a state reading");
    assert!(charge_in_progress(
        &h.ch.state(h.now),
        read_at,
        h.now,
        15_000
    ));

    h.ctl.mute = true;
    h.inject(&line("AB 00 9.0.0.core"));
    assert_eq!(h.health(), Health::Syncing);
    let state = h.ch.state(h.now);
    let snap = h.ch.link().snapshot();
    assert_eq!(snap.state.map(|o| o.value), Some(0x03));
    assert!(h.now - read_at < 15_000, "the 0x03 is still fresh");
    assert_eq!(state.status, ChargeStatus::Charging);
    assert!(!charge_in_progress(&state, read_at, h.now, 15_000));
}

// ---- 1.7: the debug console during the hold (I1) -----------------------------------------

#[test]
fn scenario_console_resume_during_an_update_hold() {
    let (mut h, _) = held_in_b(1);
    h.advance(MIN_OFF_MS * 3);
    let Err(outcome) = h.console("$FE") else {
        panic!("console `$FE` accepted during the hold");
    };
    assert_eq!(
        outcome.result,
        ConsoleResult::Refused(ConsoleRefused::FirmwareUpdate)
    );
    h.advance(10_000);
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_console_restart_and_disable_during_an_update_hold() {
    let (mut h, _) = held_in_b(1);
    h.advance(MIN_OFF_MS * 3);
    for text in ["$FR", "$FD"] {
        let Err(outcome) = h.console(text) else {
            panic!("console {text} accepted during the hold");
        };
        assert_eq!(
            outcome.result,
            ConsoleResult::Refused(ConsoleRefused::FirmwareUpdate),
            "{text}"
        );
        h.advance(2000);
    }
    assert!(h.console_sent.is_empty());
    assert!(h.ctl.restarts_requested.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_update_hold_raised_while_a_console_resume_waits() {
    let mut h = settled(vehicle_in_b());
    h.command(Command::Pause).unwrap();
    h.advance(MIN_OFF_MS + 1000);
    assert_eq!(h.ctl.state, 0xFE);
    // Accepted, not picked yet: nothing is taken from the link before the hold.
    h.ch.console_submit(h.now, console_request(&h, 41, ConsoleCommand::Enable))
        .expect("accepted at submit");
    h.hold_for_update(1);
    h.advance(5000);
    let outcome = h.console_outcome(41).expect("ended");
    assert_eq!(
        outcome.result,
        ConsoleResult::Refused(ConsoleRefused::FirmwareUpdate)
    );
    assert!(h.console_sent.is_empty());
    assert_eq!(h.ctl.state, 0xFE);
}

/// Reads, `$FS` and `$SC n V` keep their own rules during the hold.
#[test]
fn console_reads_sleep_and_volatile_current_keep_their_rules_during_the_hold() {
    let (mut h, _) = held_in_b(1);
    h.advance(MIN_OFF_MS * 3);
    for text in ["$GS", "$SC 10 V", "$FS"] {
        let id = h.console(text).unwrap_or_else(|o| panic!("{text}: {o:?}"));
        h.advance_until(5000, |h| h.console_outcome(id).is_some());
        let result = h.console_outcome(id).unwrap().result;
        assert!(matches!(result, ConsoleResult::Ok(_)), "{text}: {result:?}");
        h.advance(2000);
    }
    assert_eq!(h.console_bodies(), ["GS", "SC 10 V", "FS"]);
    assert_eq!(h.ctl.state, 0xFE);
}
