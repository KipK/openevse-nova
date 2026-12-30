//! Spec `charge-control` scenarios of task group 5 (change `m1-charge-control`): run-state
//! ownership (D4, D5), pause/resume and the dwell, and the minimum off time (D11, with the
//! safety re-review amendments A and B). Oracles: the fake controller's ground truth (see
//! `charger_support`). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, config, normal, ChargerHarness, BY_USER, INSTALLER_MAX_MA};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, Mode, PauseCause, Rejected,
    UserSettings, DEFAULT_RESUME_DWELL_MS, MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use link_support::{Cause, FakeController, FrontButton, Override};
use rapi::link::{Health, RunOp, RunOutcome};

/// The dwell ends this long after the `$FS` of `gate_pause_then_reopen`: the gate reopens 5 s later.
const RESUME_AT_MS: u64 = 5000 + DEFAULT_RESUME_DWELL_MS as u64;

fn at_events(mut ctl: FakeController) -> FakeController {
    ctl.at_events = true;
    ctl
}

/// Charging at 16 A with `$AT` reports, past Nova's start window.
fn charging() -> ChargerHarness {
    let mut h = ChargerHarness::started(at_events(FakeController::charging_v9()), 16_000);
    h.advance(60_000);
    h
}

/// Same with the button left local (the controller keeps it): presses act on the
/// controller.
fn charging_local_button() -> ChargerHarness {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h
}

fn local_stop(h: &mut ChargerHarness) {
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Button));
    h.inject(&at);
}

fn fe_times(h: &ChargerHarness, from: usize) -> Vec<u64> {
    h.sent[from..]
        .iter()
        .filter(|s| s.body == "FE")
        .map(|s| s.at_ms)
        .collect()
}

// ---- 5.1 attribution ---------------------------------------------------------------------

#[test]
fn scenario_local_stop_during_charge() {
    let mut h = charging_local_button();
    let from = h.sent.len();
    local_stop(&mut h);
    assert_eq!(h.status(), BY_USER);
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 0);
    let from = h.sent.len();
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    assert_eq!(h.control_frames_from(from), vec!["SC 10 V"]);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_trailing_state_report_during_a_pause() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.late_at = true;
    let mut h = ChargerHarness::started(ctl, 32_000);
    h.advance(60_000);
    // An `$SC` whose `$AT 03` (capacity changed) reaches Nova only after the next command.
    h.ch.command(h.now, Command::SetPermanentLimit { limit_ma: 16_000 })
        .unwrap();
    let from = h.sent.len();
    assert!(h.step());
    assert_eq!(h.sent[from].body, "SC 16 V");
    h.command(Command::SetMode(Mode::Off)).unwrap();
    assert_eq!(h.sent[from + 1].body, "FS");
    // Received: `$AT 03` (from the `$SC`), `$OK` of `$FS`; its `$AT FE` comes later.
    h.advance(10_000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert!(
        h.index_of(from, "FE").is_some(),
        "{:?}",
        h.control_frames_from(from)
    );
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_state_report_before_the_pause_reply() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.at_before_reply = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h.ch.command(h.now, Command::SetMode(Mode::Off)).unwrap();
    h.mode_off = true;
    let chunks = h.send_one().expect("FS");
    assert_eq!(h.sent.last().unwrap().body, "FS");
    assert_eq!(chunks.len(), 2, "$AT FE, then $OK");
    h.receive(&chunks[0]);
    let rc = h.ch.link().snapshot().run_command.unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Pending));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.receive(&chunks[1]);
    h.pump();
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

#[test]
fn scenario_controller_boots_asleep() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5000);
    let rc = h.ch.link().snapshot().run_command.unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Accepted));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    let boot = h.ctl.boot(h.now, true);
    h.inject(&boot);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::DelayTimer));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.advance(MIN_OFF_MS + 5000);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(70_000);
    assert_eq!(
        h.count(from, "FE"),
        1,
        "Off → Normal is a user resume, of an unexplained stop too"
    );
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// Counterpart of `scenario_controller_boots_asleep` with nobody touching the mode: the
/// delay timer's sleep at a reboot in mode Normal is respected, a replayed Normal included.
#[test]
fn scenario_controller_boots_asleep_in_normal_is_respected() {
    let mut h = charging();
    let boot = h.ctl.boot(h.now, true);
    h.inject(&boot);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::DelayTimer));
    assert_eq!(h.status(), BY_USER);
    h.advance(MIN_OFF_MS + 5000);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(180_000);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_held_after_a_controller_reboot() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(5000);
    assert!(h.ctl.boot_locked);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_sleeping_controller_at_nova_start() {
    let mut ctl = at_events(FakeController::charging_v9());
    let _ = ctl.sleep_by_itself(0, Cause::DelayTimer);
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(h.count(0, "FE"), 0);
    assert_eq!(h.count(0, "SB"), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_local_stop_survives_a_link_flap() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    let generation = h.ch.link().snapshot().sync_generation;
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.health() == Health::Up);
    assert!(h.ch.link().snapshot().sync_generation > generation);
    let from = h.sent.len();
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_gate_blip_does_not_undo_a_local_stop() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    let from = h.sent.len();
    let events = h.events.len();
    // The state reading goes stale (no `$GS` answered), then fresh again.
    h.ctl.mute = true;
    h.advance(4000);
    h.ctl.mute = false;
    // Keep `$GS` unanswered while other polls succeed, so the link stays up.
    for _ in 0..4 {
        h.ctl.override_next("GS", link_support::Override::Mute);
    }
    h.advance_until(30_000, |h| {
        h.ch.state(h.now).closed.contains(Gate::ControllerFault)
    });
    h.advance_until(30_000, |h| {
        !h.ch.state(h.now).closed.contains(Gate::ControllerFault)
    });
    assert!(h.events[events..].iter().any(|e| matches!(
        e.kind,
        EventKind::Gates(g) if g.contains(Gate::ControllerFault)
    )));
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_controller_reboot_keeps_a_local_stop() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(180_000);
    assert!(h.count(from, "FS") > 0);
    // The button is the controller's: it keeps its lock.
    assert_eq!(h.count(from, "SB"), 0);
    assert_eq!(h.count(from, "FE"), 0);
    assert!(h.ctl.boot_locked);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    h.advance(5000);
    assert_eq!((h.count(from, "SB"), h.count(from, "FE")), (1, 1));
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_local_wake_with_a_button_that_nova_does_not_own() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(10_000);
    let at = h.ctl.press_button(h.now, false);
    h.inject(&at);
    assert_eq!(h.status(), ChargeStatus::Charging);
    h.advance(10_000);
    let from = h.sent.len();
    local_stop(&mut h);
    assert_eq!(h.status(), BY_USER);
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
}

/// Residual risk of groups 1–2: a `$FS` kept across a link cut must not make a sleep the
/// controller entered unseen (reboot under its delay timer) look like Nova's.
#[test]
fn controller_rebooted_asleep_during_a_cut_is_an_unexplained_stop() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5000);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    // Unseen: the controller reboots and its delay timer puts it to sleep.
    let _lost = h.ctl.boot(h.now, true);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.health() == Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    // Nothing ends it while the mode is left alone.
    let from = h.sent.len();
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    // Off → Normal is an explicit resume: one `$FE`.
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(10_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// A `$FS` accepted before a cut does not explain a later sleep when the controller rebooted
/// unseen during the cut into 0x00 (boot lock), then its delay timer put it to sleep: the
/// link detects the reboot at the resync (lock shown again) and clears the run command.
#[test]
fn pause_from_before_a_cut_does_not_explain_a_later_sleep() {
    let mut h = charging();
    let from = h.sent.len();
    h.set_installer_max(0);
    assert!(h.index_of(from, "FS").is_some());
    h.set_installer_max(32_000);
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    let _lost = h.ctl.boot(h.now, false);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.health() == Health::Up);
    assert_eq!(h.ctl.state, 0x00);
    assert!(h
        .events
        .iter()
        .any(|e| e.kind == EventKind::ControllerRebooted { lost_notice: true }));
    assert_eq!(h.ch.link().snapshot().run_command, None);
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    assert_eq!(h.status(), BY_USER);
    let from = h.sent.len();
    h.advance(180_000);
    assert_eq!(h.wakes_from(from).count(), 0);
}

/// A reboot whose `$AT 00` boot marker is lost: the `$FS` sent again after `$AB` explains the sleep
/// (change `m4-unlock-every-pause`, D1), so the pause stays Nova's.
#[test]
fn reboot_without_boot_marker_keeps_novas_pause() {
    let mut h = charging();
    h.set_installer_max(0);
    h.advance(5000);
    let boot = h.ctl.boot(h.now, true);
    // Drop the `$AT 00` line.
    let text = String::from_utf8(boot).unwrap();
    let kept: String = text
        .split_inclusive('\r')
        .filter(|l| !l.starts_with("$AT 00"))
        .collect();
    h.inject(kept.as_bytes());
    h.advance(5000);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
}

// ---- 5.2 pause, resume, dwell ------------------------------------------------------------

#[test]
fn scenario_user_pause() {
    let mut h = charging();
    let from = h.sent.len();
    h.command(Command::Pause).unwrap();
    assert_eq!(h.control_frames_from(from).first(), Some(&"FS"));
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
}

#[test]
fn scenario_user_resumes_after_a_sleep_that_nova_cannot_explain() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    assert!(
        h.index_of(from, "FE").is_some(),
        "{:?} {:?} {:?}",
        h.control_frames_from(from),
        h.ch.state(h.now),
        h.target()
    );
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

#[test]
fn scenario_cancelled_resume_leaves_a_pause_of_nova() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS + 5000);
    // No `$AT` after the `$SC` reply: only polls refresh the state reading.
    h.ctl.at_events = false;
    // Let the state reading age to just under its 15000 ms maximum.
    let seen = h.ch.link().snapshot().state.unwrap().observed_at_ms;
    h.jump(seen + 14_900 - h.now);
    let from = h.sent.len();
    h.ch.command(h.now, Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.ch.command(h.now, Command::Resume).unwrap();
    h.resumes.push(h.now);
    // `$SC 10 V` is taken; its reply arrives after the reading went stale.
    let chunks = h.send_one().expect("SC");
    assert_eq!(h.sent[from].body, "SC 10 V");
    h.jump(200);
    for c in chunks {
        h.receive(&c);
    }
    assert!(h.ch.state(h.now).closed.contains(Gate::ControllerFault));
    h.pump();
    h.advance_until(10_000, |h| h.ch.state(h.now).closed.is_empty());
    let opened = h.now;
    assert_eq!(h.count(from, "FE"), 0, "{:?}", h.control_frames_from(from));
    let state = h.ch.state(opened);
    assert_eq!(state.status, by_nova(PauseCause::Gate));
    let dwell_end = opened + u64::from(DEFAULT_RESUME_DWELL_MS);
    assert!(state.resume_at_ms.is_some_and(|at| at <= dwell_end));
    h.advance(300_000);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 1, "{:?}", h.control_frames_from(from));
    assert!(Some(fe[0]) >= state.resume_at_ms);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_resume_after_off() {
    let cfg = ChargerConfig {
        resume_dwell_ms: 600_000,
        ..config()
    };
    let mut h = ChargerHarness::new(
        cfg,
        normal(16_000),
        at_events(FakeController::charging_v9()),
    );
    h.start();
    h.advance(65_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS + 1000);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert!(
        h.index_of(from, "FE").is_some(),
        "{:?}",
        h.control_frames_from(from)
    );
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
}

/// Pause with the installer gate ("installer configuration invalid") at `t0`, reopen it
/// 5000 ms later. A stale fault reading cannot cause a `$FS`: the link re-reads `$GS`
/// before a pause (D3), and the fresh reading reopens the gate.
fn gate_pause_then_reopen(h: &mut ChargerHarness) -> u64 {
    let from = h.sent.len();
    h.set_installer_max(0);
    let fs = h.index_of(from, "FS").expect("FS");
    let t0 = h.sent[fs].at_ms;
    h.advance(5000);
    h.set_installer_max(32_000);
    t0
}

#[test]
fn scenario_automatic_resume_waits_for_the_dwell() {
    let mut h = charging();
    let from = h.sent.len();
    let t0 = gate_pause_then_reopen(&mut h);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(t0 + RESUME_AT_MS));
    h.advance(t0 + RESUME_AT_MS - 1 - h.now);
    assert_eq!(h.count(from, "FE"), 0);
    h.advance(2000);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 1);
    assert!(fe[0] >= t0 + RESUME_AT_MS);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_flapping_gate() {
    let mut h = charging();
    let from = h.sent.len();
    for _ in 0..5 {
        h.set_installer_max(0);
        h.advance(5000);
        h.set_installer_max(32_000);
        h.advance(5000);
    }
    assert!(h.count(from, "FS") <= 1);
    assert_eq!(h.count(from, "FE"), 0);
}

#[test]
fn scenario_controller_reboot_during_the_dwell() {
    let mut h = charging();
    let from = h.sent.len();
    let t0 = gate_pause_then_reopen(&mut h);
    h.advance(10_000);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    assert_eq!(h.ctl.state, 0x00);
    h.advance(t0 + RESUME_AT_MS - h.now - 1);
    assert_eq!(h.count(from, "SB"), 0);
    // The reboot closed the heartbeat gate until the resync: the dwell restarted then.
    h.advance(30_000);
    let sb = h.index_of(from, "SB").unwrap_or_else(|| {
        panic!(
            "no SB: {:?} {:?} {:?} lock {}",
            h.control_frames_from(from),
            h.ch.state(h.now),
            h.target(),
            h.ctl.boot_locked
        )
    });
    assert!(h.sent[sb].at_ms >= t0 + RESUME_AT_MS);
    assert_eq!(h.ctl.state, 0x03);
}

// ---- 5.3 minimum off time ----------------------------------------------------------------

#[test]
fn scenario_resume_right_after_a_pause() {
    let mut h = charging();
    let from = h.sent.len();
    h.command(Command::Pause).unwrap();
    let fs = h.index_of(from, "FS").unwrap();
    let t0 = h.sent[fs].at_ms;
    h.advance(t0 + 10_000 - h.now);
    assert_eq!(
        h.command(Command::Resume),
        Err(Rejected::TooSoon { retry_after_s: 20 })
    );
    h.advance(15_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause), "still paused");
}

#[test]
fn scenario_normal_right_after_off() {
    let mut h = charging();
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    let t0 = h.sent[h.index_of(from, "FS").unwrap()].at_ms;
    h.advance(t0 + 10_000 - h.now);
    assert!(h.command(Command::SetMode(Mode::Normal)).is_ok());
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(t0 + MIN_OFF_MS));
    h.advance(t0 + MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "FE"), 0);
    h.advance(2000);
    let fe = fe_times(&h, from);
    assert_eq!(fe, vec![t0 + MIN_OFF_MS]);
}

#[test]
fn scenario_button_resume_too_soon() {
    let mut h = charging();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(h.ctl.state, 0xFE);
    let events = h.events.len();
    h.advance(5000);
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    h.advance(10_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert!(h.events[events..].iter().any(|e| e.kind
        == EventKind::Button {
            long_press: false,
            action: ButtonAction::ResumeRefusedTooSoon
        }));
}

#[test]
fn scenario_pause_resume_flood() {
    let mut h = charging();
    let from = h.sent.len();
    let end = h.now + 600_000;
    let mut pause = true;
    while h.now < end {
        let cmd = if pause {
            Command::Pause
        } else {
            Command::Resume
        };
        let _ = h.command(cmd);
        pause = !pause;
        h.advance(100);
    }
    let fe = h.count(from, "FE");
    assert!(fe as u64 <= 600_000 / MIN_OFF_MS, "{fe} $FE");
    assert!(fe >= 1, "resumes still happen, once per window");
}

/// D11 amendment A: a `$FS` that cannot open the relay (post-`$AB` re-send, per-generation
/// `$FS` to a sleeping controller) does not restart the minimum off time.
#[test]
fn scenario_resyncs_do_not_extend_the_minimum_off_time() {
    // Controller reboots: `$FS` re-sent after `$AB`, then on every resync.
    let mut h = charging();
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    let t0 = h.sent[h.index_of(from, "FS").unwrap()].at_ms;
    for at in [10_000, 20_000] {
        h.advance(t0 + at - h.now);
        let boot = h.ctl.boot(h.now, false);
        h.inject(&boot);
        h.advance(3000);
    }
    assert!(
        h.count(from, "FS") >= 3,
        "{:?}",
        h.control_frames_from(from)
    );
    h.advance(t0 + MIN_OFF_MS - h.now);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(5000);
    let fe = fe_times(&h, from);
    assert!(
        fe.first().is_some_and(|t| *t < t0 + MIN_OFF_MS + 5000),
        "{fe:?} {:?}",
        h.control_frames_from(from)
    );

    // Link flaps: the resync sends `$FS` to the sleeping controller each time.
    let mut h = charging();
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    let t0 = h.sent[h.index_of(from, "FS").unwrap()].at_ms;
    // Two flaps back to back from t0 + 3 s: each takes several seconds, and both must end
    // inside the minimum off time.
    h.advance(t0 + 3000 - h.now);
    for _ in 0..2 {
        h.ctl.mute = true;
        h.advance_until(20_000, |h| h.health() == Health::Down);
        h.ctl.mute = false;
        h.advance_until(20_000, |h| h.health() == Health::Up);
    }
    assert!(
        h.count(from, "FS") >= 3,
        "{:?}",
        h.control_frames_from(from)
    );
    h.advance(t0 + MIN_OFF_MS - h.now);
    // A link cut keeps Nova's pause (review B1): Normal resumes it, not deferred.
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    let fe = fe_times(&h, from);
    assert_eq!(
        fe,
        vec![t0 + MIN_OFF_MS],
        "{:?}",
        h.control_frames_from(from)
    );
}

/// D11 amendment B: the controller reboots after Nova's `$FS` and before a transition into
/// sleeping latched Nova's pause; gates reopen inside the window: the lock is kept.
#[test]
fn scenario_controller_reboot_inside_the_minimum_off_time_keeps_the_lock() {
    let mut h = charging();
    let from = h.sent.len();
    h.ch.set_installer(h.now, 0, 1);
    let _lost = h.send_one().expect("FS");
    assert_eq!(h.sent[from].body, "FS");
    let t0 = h.sent[from].at_ms;
    // The gate reopens, then the controller reboots before answering the `$FS`.
    h.ch.set_installer(h.now, 32_000, 1);
    h.jump(10);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    assert_eq!(h.ctl.state, 0x00);
    h.advance(t0 + MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "SB"), 0);
    assert!(h.ctl.boot_locked);
    h.advance(5000);
    let sb = h.index_of(from, "SB").expect("SB after the window");
    assert!(h.sent[sb].at_ms >= t0 + MIN_OFF_MS);

    // Nova restarts inside the window: the new run starts its own window.
    let mut h = charging();
    h.command(Command::Pause).unwrap();
    h.advance(1000);
    // Nova crashes; the controller reboots meanwhile (its notice is lost).
    let _lost = h.ctl.boot(h.now, false);
    let from = h.sent.len();
    let restart = h.now;
    h.restart_nova(normal(16_000));
    assert_eq!(h.ctl.state, 0x00);
    assert_eq!(h.status(), by_nova(PauseCause::MinOffTime));
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(restart + MIN_OFF_MS));
    h.advance(MIN_OFF_MS - 1);
    assert_eq!(h.count(from, "SB"), 0);
    h.advance(5000);
    let sb = h.index_of(from, "SB").unwrap_or_else(|| {
        panic!(
            "no SB: {:?} {:?} {:?} {:?}",
            h.bodies_from(from),
            h.ch.state(h.now),
            h.target(),
            h.ctl.state
        )
    });
    assert!(h.sent[sb].at_ms >= restart + MIN_OFF_MS);
}

// ---- review fixes ------------------------------------------------------------------------

/// Review B1: a link flap does not turn Nova's own pause into an unexplained stop. Mode Off,
/// then a cut until the link is down and a resync: the pause is still Nova's, and Normal
/// resumes it with `$FE`.
#[test]
fn scenario_nova_pause_survives_a_link_flap() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(3000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.health() == Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert!(
        h.index_of(from, "FE").is_some(),
        "{:?}",
        h.control_frames_from(from)
    );
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
}

/// Review B1, gate variant: Nova's gate pause still ends after the dwell when the link
/// flapped in between.
#[test]
fn nova_gate_pause_survives_a_link_flap() {
    let mut h = charging();
    let from = h.sent.len();
    let _t0 = gate_pause_then_reopen(&mut h);
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.health() == Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    assert!(h.ch.state(h.now).resume_at_ms.is_some());
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.control_frames_from(from));
    assert_eq!(h.ctl.state, 0x03);
}

/// Review S1: the power-on scenario. Nova and the controller start together (power
/// restore), the controller with its boot lock in 0x00: the minimum off time from Nova's
/// start holds the lock for 60000 ms (owner decision Q5, option A: design D11), and the
/// status says so with its end time.
#[test]
fn scenario_power_restore_with_the_boot_lock() {
    let mut ctl = at_events(FakeController::charging_v9());
    let _boot = ctl.boot(0, false);
    assert_eq!((ctl.state, ctl.boot_locked), (0x00, true));
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    h.advance(5000);
    assert_eq!(h.status(), by_nova(PauseCause::MinOffTime));
    let s = h.ch.state(h.now);
    assert_eq!((s.resume_at_ms, s.closed), (Some(MIN_OFF_MS), Gates::NONE));
    h.advance(MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(0, "SB"), 0);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    assert_eq!(h.status(), by_nova(PauseCause::MinOffTime));
    h.advance(2000);
    let sb = h.index_of(0, "SB").expect("SB once the window ends");
    assert!(h.sent[sb].at_ms >= MIN_OFF_MS);
    assert_eq!(h.status(), ChargeStatus::Charging);
    assert_eq!(h.ch.state(h.now).resume_at_ms, None);
}

/// Review S2: Nova's own pause resumed after the dwell, the controller answers `$OK` to
/// `$FE` but stays asleep. One `$FE` for the episode; the stop is then the controller's.
#[test]
fn scenario_one_resume_per_decision() {
    for reply in [Override::Ok(""), Override::Nk("")] {
        let mut h = charging();
        let from = h.sent.len();
        h.ctl.override_next("FE", reply.clone());
        let _t0 = gate_pause_then_reopen(&mut h);
        h.advance(300_000);
        assert_eq!(
            h.count(from, "FE"),
            1,
            "{reply:?}: {:?}",
            h.control_frames_from(from)
        );
        assert_eq!(h.ctl.state, 0xFE);
        assert_eq!(h.status(), BY_USER, "{reply:?}");
        // A new decision sends one more.
        let from = h.sent.len();
        h.command(Command::Resume).unwrap();
        assert_eq!(h.count(from, "FE"), 1, "{:?}", h.control_frames_from(from));
        // `Enable()` passes 0x00 for 250 ms before the awake state.
        h.jump(250);
        assert_eq!(h.ctl.state, 0x03);
    }
}

/// D11 as decided after the code review: the `$FS` re-sent after `$AB` starts the minimum
/// off time when the `$AT 00` boot marker was lost and the last known state was active.
#[test]
fn scenario_pause_resent_after_a_lost_boot_report() {
    let mut h = charging();
    // Off is accepted, but the controller reboots before `$FS` is taken.
    h.ch.command(h.now, Command::SetMode(Mode::Off)).unwrap();
    h.mode_off = true;
    let boot = h.ctl.boot(h.now, false);
    let text = String::from_utf8(boot).unwrap();
    let kept: String = text
        .split_inclusive('\r')
        .filter(|l| !l.starts_with("$AT 00"))
        .collect();
    let from = h.sent.len();
    h.receive(kept.as_bytes());
    assert!(h.step());
    assert_eq!(h.sent[from].body, "FS", "post-$AB re-send");
    let t1 = h.sent[from].at_ms;
    h.pump();
    h.advance(10_000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(
        h.command(Command::Resume),
        Err(Rejected::TooSoon {
            retry_after_s: u32::try_from((t1 + MIN_OFF_MS - h.now).div_ceil(1000)).unwrap()
        })
    );
    h.advance(t1 + MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
}

/// Regression (proptest seed of the 6.6 verification): after a local wake ended Nova's
/// pause, a user pause taken while the link is down must survive the resync. The run
/// command still shows the old `$FS` followed by an active state; only the wake itself is
/// a local resume, not every later active reading.
#[test]
fn scenario_user_pause_during_a_cut_after_a_local_wake() {
    let mut h = charging_local_button();
    h.command(Command::Pause).unwrap();
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(MIN_OFF_MS);
    let at = h.ctl.press_button(h.now, false);
    h.inject(&at);
    h.advance(2000);
    assert_eq!(
        h.status(),
        ChargeStatus::Charging,
        "local wake ends the pause"
    );
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.command(Command::Pause).unwrap();
    let from = h.sent.len();
    h.ctl.mute = false;
    h.advance(MIN_OFF_MS + 10_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    assert_eq!(h.ctl.state, 0xFE);
    assert!(h.count(from, "FS") >= 1);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
}

/// Safety review 6.6 item 4: from the `$OK` to `$FE` until the next state reading the
/// status is "resuming", not "user pause"; that reading decides.
#[test]
fn scenario_accepted_resume_reports_resuming_until_the_next_reading() {
    let mut h = charging();
    h.ctl.override_next("FE", Override::Ok(""));
    let t0 = gate_pause_then_reopen(&mut h);
    // Up to the dwell end, then frame by frame.
    h.advance(t0 + RESUME_AT_MS - 1 - h.now);
    h.jump(10);
    h.ch.handle_tick(h.now);
    let mut answered_fe = false;
    for _ in 0..50 {
        let Some(chunks) = h.send_one() else { break };
        let body = h.sent.last().unwrap().body.clone();
        for c in chunks {
            h.receive(&c);
        }
        if body == "FE" {
            answered_fe = true;
            assert_eq!(h.ctl.state, 0xFE, "accepted but still asleep");
            assert_eq!(h.status(), by_nova(PauseCause::Resuming));
        } else if answered_fe && matches!(body.as_str(), "GS" | "GE" | "GC") {
            break;
        }
    }
    assert!(answered_fe, "{:?}", h.control_frames_from(0));
    h.advance(10_000);
    assert_eq!(h.status(), BY_USER, "a later reading shows it asleep");
}

/// Safety review 6.6 item 3: a `$FS` sent while the controller was last known in state A
/// starts the minimum off time too (a vehicle may have been plugged in since).
#[test]
fn scenario_pause_from_state_a_starts_the_off_time() {
    let mut ctl = at_events(FakeController::idle_v9());
    ctl.awake_state = 0x01;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(MIN_OFF_MS);
    assert_eq!(h.ctl.state, 0x01);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    let fs = h.index_of(from, "FS").expect("FS");
    let fs_at = h.sent[fs].at_ms;
    h.advance(10_000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(fs_at + MIN_OFF_MS));
    h.advance(fs_at + MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "FE"), 0);
    h.advance(2000);
    assert_eq!(h.count(from, "FE"), 1);
}

/// Found by the 6.1 proptest with the reboot oracle (safety review 6.6 item 1): the
/// controller reboots right after Nova's `$FE` closed the relay, before its `$AT 03` was
/// read (a supply dip at the closure). The reboot starts the minimum off time all the same.
#[test]
fn scenario_reboot_right_after_a_resume_starts_the_off_time() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS + 1000);
    h.ctl.late_at = true;
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(h.count(from, "FE"), 1);
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03, "the relay closed");
    let rebooted_at = h.now;
    let _lost = h.ctl.boot(h.now, false);
    h.advance(rebooted_at + MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "SB"), 0, "{:?}", h.control_frames_from(from));
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    h.advance(5000);
    assert_eq!(h.ctl.state, 0x03);
}

/// Found by the 6.1 proptest (6.6 verification): the same with the `$SB` that releases
/// the boot lock. The controller reboots right after it closed the relay, before Nova
/// read the new state; the last state Nova knows is 0x00. The reboot starts the minimum
/// off time all the same.
#[test]
fn scenario_reboot_right_after_the_boot_lock_release_starts_the_off_time() {
    let mut ctl = at_events(FakeController::charging_v9());
    let _boot = ctl.boot(0, false);
    ctl.late_at = true;
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    // Up to the end of the window from Nova's start, then frame by frame until `$SB`.
    h.advance(MIN_OFF_MS - 1 - h.now);
    h.jump(10);
    h.ch.handle_tick(h.now);
    while h.sent.last().is_none_or(|s| s.body != "SB") {
        let chunks = h.send_one().expect("SB once the window ends");
        for c in chunks {
            h.receive(&c);
        }
    }
    assert_eq!(
        h.ctl.state, 0x03,
        "the relay closed, its `$AT 03` not read yet"
    );
    let rebooted_at = h.now;
    let from = h.sent.len();
    let _lost = h.ctl.boot(h.now, false);
    h.advance(rebooted_at + MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "SB"), 0, "{:?}", h.control_frames_from(from));
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    h.advance(5000);
    assert_eq!(h.ctl.state, 0x03);
}

/// Found by the 6.1 proptest: a user pause, then a link cut during which the controller
/// reboots with the boot lock disabled (undetectable, D5 residual risk) and wakes into C.
/// The wake first seen after the cut could be that reboot as well as a local press: it is
/// not a local resume, the user pause stays and Nova re-pauses.
#[test]
fn scenario_wake_seen_after_a_cut_keeps_the_user_pause() {
    let mut h = charging_local_button();
    h.ctl.boot_lock_enabled = false;
    h.command(Command::Pause).unwrap();
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE);
    h.ctl.mute = true;
    let _lost = h.ctl.boot(h.now, false);
    assert_eq!(h.ctl.state, 0x03, "boot lock disabled: charging again");
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.ctl.mute = false;
    let from = h.sent.len();
    h.advance(10_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    assert!(h.count(from, "FS") >= 1);
    assert_eq!(h.ctl.state, 0xFE);
}

/// Code review C8 (D5 "first reading with no known previous state"): a reboot into the
/// delay timer's sleep whose every byte is lost. The link detects the reboot (boot lock
/// shown again), so the next reading has no known previous state and no `$FS` of this boot: the
/// sleep is held under mode Off, and Off → Normal sends one `$FE`. In mode Normal it needs a
/// resume (`scenario_lost_reboot_into_sleep_in_normal_needs_a_resume`).
#[test]
fn scenario_lost_reboot_into_sleep() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(2000);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    h.ctl.mute = true;
    let _lost = h.ctl.boot(h.now, true);
    assert_eq!(h.ctl.state, 0xFE, "the delay timer sleeps at boot");
    h.advance(1000);
    h.ctl.mute = false;
    let from = h.sent.len();
    h.advance(2 * MIN_OFF_MS);
    assert!(h
        .events
        .iter()
        .any(|e| e.kind == EventKind::ControllerRebooted { lost_notice: true }));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    assert_eq!(h.wakes_from(from).count(), 0);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(2 * MIN_OFF_MS);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// C8 with the mode left in Normal: the lost reboot into the delay timer's sleep is
/// respected, a replayed Normal included; only `Resume` ends it.
#[test]
fn scenario_lost_reboot_into_sleep_in_normal_needs_a_resume() {
    let mut h = charging();
    h.ctl.mute = true;
    let _lost = h.ctl.boot(h.now, true);
    assert_eq!(h.ctl.state, 0xFE, "the delay timer sleeps at boot");
    h.advance(1000);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.status() == BY_USER);
    assert_eq!(h.status(), BY_USER, "first reading after a lost reboot");
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    let from = h.sent.len();
    h.advance(2 * MIN_OFF_MS);
    assert_eq!(h.status(), BY_USER);
    assert_eq!(h.wakes_from(from).count(), 0);
    h.command(Command::Resume).unwrap();
    h.advance(2000);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.ctl.state, 0x03);
}

/// Proptest seed of the 6.6 verification (spec "Pause ownership survives a link cut": a
/// controller still sleeping after an answered `$FE` is a stop only a new resume ends).
/// The wake's `$AT 03` is lost in a cut and the controller then sleeps by itself: Nova
/// reads 0xFE right after its `$FE` was answered: an unexplained stop. Leaving the mode alone
/// (a replayed Normal included) keeps it; a later `Resume`, or Off then Normal (Q1
/// reversed 2026-12-13), sends exactly one more `$FE`.
#[test]
fn scenario_sleep_after_an_answered_resume_needs_a_resume() {
    let mut h = charging();
    h.ctl.late_at = true;
    h.command(Command::Pause).unwrap();
    h.advance(MIN_OFF_MS + 1000);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    assert_eq!(h.count(from, "FE"), 1);
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03, "woke, its `$AT 03` deferred");
    h.ctl.mute = true;
    h.advance(1000);
    h.ctl.mute = false;
    let at = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&at);
    assert_eq!(h.status(), BY_USER);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(2 * MIN_OFF_MS);
    assert_eq!(h.status(), BY_USER, "Normal → Normal is no resume");
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(2000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(2 * MIN_OFF_MS);
    assert_eq!(h.count(from, "FE"), 1, "Off → Normal resumes it once");
    assert_eq!(h.ctl.state, 0x03);
}

/// Regression (review H follow-up): a `$FS` still pending on a cut line, sent in the same
/// millisecond right after a delivered `$FE`, explains a later sleep (D5: pending is
/// Nova's). The oracle must order frames by when they were sent, not by their time.
#[test]
fn scenario_sleep_after_lost_fs_sent_with_a_delivered_fe_in_the_same_ms() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.boot_lock_enabled = false;
    let mut h = ChargerHarness::started(ctl, 32_000);
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&bytes);
    h.advance(60_000);
    h.command(Command::Resume).unwrap();
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 3);
    let from = h.sent.len();
    h.ctl.mute = true;
    let _ = h.command(Command::SetMode(Mode::Off));
    h.advance(500);
    let _ = h.command(Command::SetMode(Mode::Normal));
    h.ctl.mute = false;
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&bytes);
    assert_eq!(h.count(from, "FS"), 1);
    // The harness oracles run on every frame sent from here on.
    h.advance(120_000);
}

// ---- pause confirmation (factory reset proof, `m1-api-v1` D3) -----------------------------

fn pause_confirmed_at(h: &ChargerHarness) -> Option<u64> {
    h.ch.state(h.now).pause_confirmed_at_ms
}

/// Takes frames, delivering their answers, until `body` is taken; its answer is returned
/// undelivered. Ticks every 100 ms for at most `max_ms`.
fn take_until(h: &mut ChargerHarness, body: &str, max_ms: u64) -> Vec<Vec<u8>> {
    let end = h.now + max_ms;
    while h.now < end {
        while let Some(chunks) = h.send_one() {
            if h.sent.last().unwrap().body == body {
                return chunks;
            }
            for c in chunks {
                h.receive(&c);
            }
        }
        h.jump(100);
        h.ch.handle_tick(h.now);
    }
    panic!(
        "no {body} within {max_ms} ms: {:?}",
        h.control_frames_from(0)
    );
}

/// Only a state reading received after the controller accepted Nova's `$FS` confirms the
/// pause: not one received before the answer (it may predate the `$FS`).
#[test]
fn a_pause_is_confirmed_only_by_a_reading_after_its_answer() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.at_before_reply = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    assert_eq!(pause_confirmed_at(&h), None, "charging");
    h.ch.command(h.now, Command::SetMode(Mode::Off)).unwrap();
    h.mode_off = true;
    let chunks = h.send_one().expect("FS");
    assert_eq!(h.sent.last().unwrap().body, "FS");
    assert_eq!(pause_confirmed_at(&h), None, "`$FS` in flight");
    h.receive(&chunks[0]);
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFE);
    assert_eq!(pause_confirmed_at(&h), None, "`$AT FE` before the answer");
    h.jump(5);
    let answered_at = h.now;
    h.receive(&chunks[1]);
    assert_eq!(
        pause_confirmed_at(&h),
        None,
        "no reading after the answer yet"
    );
    h.advance(10_000);
    let t = pause_confirmed_at(&h).expect("a `$GS` poll after the answer");
    assert!(t > answered_at);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

/// The safety review's sequence: the controller asleep under Nova's pause, a `$FE` taken and
/// not answered. The old 0xFE reading stays the latest one, so the status still says paused,
/// but nothing confirms the pause until the `$FS` that follows is answered and read back.
#[test]
fn a_wake_in_flight_voids_the_pause_confirmation() {
    let mut h = charging();
    gate_pause_then_reopen(&mut h);
    h.advance(1000);
    assert!(
        pause_confirmed_at(&h).is_some(),
        "asleep under Nova's `$FS`"
    );
    let fe_answer = take_until(&mut h, "FE", 70_000);
    assert_eq!(pause_confirmed_at(&h), None, "`$FE` in flight");
    assert_eq!(
        h.ctl.state, 0x00,
        "the controller woke: `Enable()` left 0x00, the relay closes 250 ms later"
    );
    // Off now: the last reading is still the 0xFE from before the `$FE`.
    h.ch.command(h.now, Command::SetMode(Mode::Off)).unwrap();
    h.mode_off = true;
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    assert_eq!(pause_confirmed_at(&h), None);
    for c in fe_answer {
        h.receive(&c);
    }
    assert_eq!(
        pause_confirmed_at(&h),
        None,
        "`$FE` answered: still not a pause"
    );
    let fs_answer = take_until(&mut h, "FS", 5000);
    assert_eq!(pause_confirmed_at(&h), None, "`$FS` in flight");
    for c in fs_answer {
        h.receive(&c);
    }
    let answered_at = h.now;
    h.advance(10_000);
    let t = pause_confirmed_at(&h).expect("confirmed after the `$FS`");
    assert!(t >= answered_at);
    assert_eq!(h.ctl.state, 0xFE);
}

/// A local wake after the confirmed pause voids it: the latest reading is active.
#[test]
fn a_local_wake_voids_the_pause_confirmation() {
    let mut h = charging_local_button();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(10_000);
    assert!(pause_confirmed_at(&h).is_some());
    let at = h.ctl.press_button(h.now, false);
    // Delivered without taking frames: Nova's next `$FS` would confirm a new pause.
    h.receive(&at);
    assert_ne!(h.ctl.state, 0xFE);
    assert_eq!(pause_confirmed_at(&h), None);
}

// ---- 6.7 boot-locked button presses and lost reboots -------------------------------------

/// A locally stopped controller, then a resume accepted while the line is cut (its `$FE`
/// is lost) and the link goes down; the controller reboots unseen into its boot lock.
fn resume_during_a_cut_then_lost_reboot() -> ChargerHarness {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS);
    h.ctl.mute = true;
    h.command(Command::Resume).unwrap();
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.ctl.boot_lock_enabled = true;
    let _lost = h.ctl.boot(h.now, false);
    h.ctl.mute = false;
    h
}

#[test]
fn scenario_sleep_reported_while_the_link_is_down() {
    let mut h = resume_during_a_cut_then_lost_reboot();
    // Still down: a press sleeps the locked controller, its `$AT FE` reaches Nova, and the
    // controller reboots unseen again into 0x00.
    let at = h.ctl.press_button(h.now, false);
    assert!(!at.is_empty());
    h.inject(&at);
    assert_eq!(h.health(), Health::Down);
    let _lost = h.ctl.boot(h.now, false);
    let from = h.sent.len();
    h.advance_until(20_000, |h| h.health() == Health::Up);
    h.advance(180_000);
    assert_eq!(h.count(from, "SB") + h.count(from, "FE"), 0);
    assert_eq!(h.status(), BY_USER);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    h.advance(5000);
    assert_eq!((h.count(from, "SB"), h.count(from, "FE")), (1, 1));
}

/// Counterpart: no 0xFE read during the cut, and the controller comes back awake (0x00 under its
/// boot lock). The gate that the cut closed cancelled the resume, whose lost `$FE` got no answer: the
/// pause is Nova's own (change `m4-unlock-every-pause`, D2), so the charge starts once after the dwell.
#[test]
fn resume_during_a_cut_starts_after_the_dwell() {
    let mut h = resume_during_a_cut_then_lost_reboot();
    let from = h.sent.len();
    h.advance_until(20_000, |h| h.health() == Health::Up);
    let up = h.now;
    h.advance(180_000);
    assert_eq!(h.wakes_from(from).count(), 1);
    let sb = h.sent[h.index_of(from, "SB").unwrap()].at_ms;
    assert!(sb >= up + u64::from(DEFAULT_RESUME_DWELL_MS));
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_button_sleep_after_a_seen_button_wake_under_the_boot_lock() {
    let mut h = charging_local_button();
    h.ctl.boot_lock_enabled = true;
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(10_000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    // A press wakes the locked controller into 0x00 (relay open), Nova reads it, and a
    // second press sleeps it again before Nova's re-read of the 0x00 (which would re-pause
    // it, see `a_button_wake_under_the_boot_lock_is_paused_again`).
    let _nothing_sent = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x00);
    h.advance_until(10_000, |h| {
        h.ch.link().snapshot().state.map(|o| o.value) == Some(0x00)
    });
    let at = h.ctl.press_button(h.now, false);
    h.inject(&at);
    h.advance(10_000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Button));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    let from = h.sent.len();
    h.advance(180_000);
    assert_eq!(h.count(from, "SB") + h.count(from, "FE"), 0);
    // Off → Normal is an explicit resume.
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(10_000);
    assert!(h.index_of(from, "SB").is_some());
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.ctl.state, 0x03);
}

/// A press waking a boot-locked controller into 0x00 under an Off pause is not taken as
/// asleep: Nova reads the 0x00 again after the retry spacing and pauses it again
/// (m1-debug-console decision B, the same rule as a console `$FE`).
#[test]
fn a_button_wake_under_the_boot_lock_is_paused_again() {
    let mut h = charging_local_button();
    h.ctl.boot_lock_enabled = true;
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(10_000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    let _nothing_sent = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x00);
    h.advance_until(10_000, |h| {
        h.ch.link().snapshot().state.map(|o| o.value) == Some(0x00)
    });
    let from = h.sent.len();
    h.advance(1500);
    assert_eq!(h.control_frames_from(from), ["FS"]);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

/// The accepted race of the design's failure modes (task 6.7, safety review item 2): as
/// above, but the second press is silent (its `$AT FE` repeats the last one sent) and
/// Nova's `$SB` for Normal crosses it. The `$SB` only releases the lock of a sleeping
/// controller; the next `$GS` shows the sleep after Nova's `$FS` outcome, which is an
/// unexplained stop, so no `$FE` follows.
#[test]
fn sb_crossing_a_silent_button_sleep_is_followed_by_no_fe() {
    let mut h = charging_local_button();
    h.ctl.boot_lock_enabled = true;
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(70_000);
    let _nothing_sent = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x00);
    // The press comes before Nova's re-read of the 0x00.
    h.advance_until(10_000, |h| {
        h.ch.link().snapshot().state.map(|o| o.value) == Some(0x00)
    });
    let press_ms = h.now;
    let at = h.ctl.press_button(h.now, false);
    assert!(
        at.is_empty(),
        "silent press: {:?}",
        String::from_utf8_lossy(&at)
    );
    assert_eq!(h.ctl.silent_presses.last(), Some(&press_ms));
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    let sb = h.index_of(from, "SB").expect("Normal releases the lock");
    assert_eq!(h.sent[sb].at_ms, press_ms, "the $SB crosses the press");
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(
        (h.ctl.state, h.ctl.sleep_cause()),
        (0xFE, Some(Cause::Button))
    );
    assert_eq!(h.status(), BY_USER);
}

/// The exception: Nova's `$FS` for mode Off is lost on a cut line (unconfirmed when the
/// link drops), then the controller's `$AT FE` arrives while the link is still down. It
/// reads as that `$FS` with its reply lost (D5 "Attribution"), not as an unexplained stop.
#[test]
fn scenario_own_pause_reported_while_the_link_is_down() {
    let mut h = charging();
    h.ctl.mute = true;
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance_until(20_000, |h| h.health() == Health::Down);
    let rc = h.ch.link().snapshot().run_command.unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Unconfirmed));
    h.ctl.mute = false;
    let at = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&at);
    assert_eq!(h.health(), Health::Down);
    h.advance_until(20_000, |h| h.health() == Health::Up);
    h.advance(5000);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(180_000);
    assert!(h.index_of(from, "FE").is_some());
}

/// Nova takes the sleep for the one of its own `$FS`, which it never saw settled: under mode Off
/// nothing starts either way.
#[test]
fn scenario_own_pause_lost_then_a_reboot_into_the_boot_lock() {
    let mut h = charging_local_button();
    h.ctl.mute = true;
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance_until(20_000, |h| h.health() == Health::Down);
    let _lost = h.ctl.sleep_by_itself(h.now, Cause::Own);
    let _lost = h.ctl.reboot(h.now, 0x00);
    assert!(h.ctl.boot_locked);
    let at = h.ctl.press_button(h.now, false);
    let vflags = String::from_utf8_lossy(&at);
    assert!(vflags.starts_with("$AT fe"), "{vflags}");
    let flags = vflags.split([' ', '^']).nth(4).unwrap();
    assert!(u16::from_str_radix(flags, 16).unwrap() & 0x4000 != 0);
    h.ctl.mute = false;
    h.inject(&at);
    let from = h.sent.len();
    h.advance(3 * MIN_OFF_MS);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    assert_eq!(h.wakes_from(from).count(), 0);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(3 * MIN_OFF_MS);
    assert_eq!(h.count(from, "FE"), 1, "leaving Off starts it");
    assert_eq!(h.status(), ChargeStatus::Charging);
}

// ---- `m2-stop-while-resyncing`: the cut lasts until the link is synced or a reboot is handled

/// Nova holds the controller for a closed gate, the link is down, and a press woke the
/// controller unseen.
fn local_wake_lost_on_a_cut() -> ChargerHarness {
    let mut h = charging_local_button();
    h.set_installer_max(0);
    h.advance(6_000);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    let _lost = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x03);
    h
}

/// A press stops the controller during the resync; Nova last read 0xFE.
fn local_stop_in_the_resync(h: &mut ChargerHarness) {
    assert_eq!(h.health(), Health::Syncing);
    let known = h.ch.link().snapshot().state.map(|o| o.value);
    assert_eq!(known, Some(0xFE), "the wake was not read");
    local_stop(h);
}

/// The gate opens: no wake until a resume decision.
fn held_until_a_resume(h: &mut ChargerHarness) {
    let from = h.sent.len();
    h.set_installer_max(INSTALLER_MAX_MA);
    h.advance(2 * RESUME_AT_MS + MIN_OFF_MS);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    assert_eq!((h.health(), h.status()), (Health::Up, BY_USER));
    h.command(Command::Resume).unwrap();
    h.advance(5_000);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_local_stop_during_the_resync_after_a_cut() {
    // At each step of the resync, up to the `$GS` not yet sent.
    for frames in 0..5 {
        let mut h = local_wake_lost_on_a_cut();
        assert!(h.start_resync());
        for _ in 0..frames {
            assert!(h.step());
        }
        assert_eq!(h.sent.last().unwrap().body == "GC", frames == 4);
        local_stop_in_the_resync(&mut h);
        held_until_a_resume(&mut h);
    }
}

/// The first `$NK` of a probe is not final: the link waits 1 s and asks again.
#[test]
fn local_stop_after_a_refused_probe_is_held() {
    let mut h = local_wake_lost_on_a_cut();
    h.ctl.override_next("GV", Override::Nk(""));
    assert!(h.start_resync());
    let from = h.sent.len();
    h.advance(500);
    local_stop_in_the_resync(&mut h);
    assert_eq!(h.bodies_from(from), Vec::<&str>::new(), "within the 1 s");
    held_until_a_resume(&mut h);
}

#[test]
fn local_stop_after_a_resync_that_failed_is_held() {
    let mut h = local_wake_lost_on_a_cut();
    assert!(h.start_resync());
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    assert!(h.start_resync());
    local_stop_in_the_resync(&mut h);
    held_until_a_resume(&mut h);
}

/// Only `$AB` leaves "unsupported": a stop before it is still one of the cut.
#[test]
fn local_stop_after_a_resync_that_ended_unsupported_is_held() {
    let mut h = local_wake_lost_on_a_cut();
    h.ctl.override_next("GV", Override::Nk(""));
    h.ctl.override_next("GV", Override::Nk(""));
    assert!(h.start_resync());
    h.advance_until(5_000, |h| h.health() == Health::Unsupported);
    local_stop(&mut h);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    held_until_a_resume(&mut h);
}

#[test]
fn scenario_reboot_handled_during_the_resync_after_a_cut() {
    for boot_lock in [false, true] {
        let mut h = charging();
        h.command(Command::SetMode(Mode::Off)).unwrap();
        h.advance(5_000);
        h.ctl.mute = true;
        h.advance_until(20_000, |h| h.health() == Health::Down);
        assert!(h.start_resync());
        let from = h.sent.len();
        h.ctl.boot_lock_enabled = boot_lock;
        let boot = h.ctl.boot(h.now, false);
        h.inject(&boot);
        assert_eq!(h.sent[from].body, "FS", "sent again");
        h.advance(10_000);
        assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
        assert_eq!(h.health(), Health::Up);
        assert_eq!(h.status(), by_nova(PauseCause::ModeOff), "{boot_lock}");
    }
}

/// `$AB` with its `$AT 00` lost: the state before the sleep is not known, but the `$FS` sent again
/// explains it, as without a cut (change `m4-unlock-every-pause`, D1).
#[test]
fn reboot_without_its_boot_report_during_the_resync_after_a_cut() {
    let mut h = charging();
    h.set_installer_max(0);
    h.advance(5_000);
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    assert!(h.start_resync());
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert_eq!(h.sent[from].body, "FS", "sent again");
    h.advance(10_000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    assert_eq!(
        (h.health(), h.status()),
        (Health::Up, by_nova(PauseCause::Gate))
    );
}

#[test]
fn scenario_own_pause_reported_during_the_resync_after_a_cut() {
    let mut h = charging();
    h.ctl.mute = true;
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance_until(20_000, |h| h.health() == Health::Down);
    assert!(h.start_resync());
    let at = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.receive(&at);
    assert_eq!(h.health(), Health::Syncing);
    h.advance(5_000);
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(180_000);
    assert!(h.index_of(from, "FE").is_some());
}

/// A first 0xFE read while down does not end the cut. Nova's own late `$AT FE` comes first, then
/// the controller reboots unseen into its boot lock and a press sleeps it during the resync. The
/// next press wakes it with nothing on the wire, so the `$GS` shows no sleep: only that `$AT FE`
/// tells the stop.
#[test]
fn local_stop_in_the_resync_after_another_sleep_read_while_down() {
    let mut h = charging_local_button();
    h.ctl.mute = true;
    h.set_installer_max(0);
    h.advance_until(20_000, |h| h.health() == Health::Down);
    let rc = h.ch.link().snapshot().run_command.unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Unconfirmed));
    h.ctl.mute = false;
    let own = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.receive(&own);
    assert_eq!(h.health(), Health::Down);
    h.ctl.boot_lock_enabled = true;
    let _lost = h.ctl.boot(h.now, false);
    assert!(h.start_resync());
    let at = h.ctl.press_button(h.now, false);
    h.receive(&at);
    assert_eq!(h.health(), Health::Syncing);
    assert!(h.ctl.press_button(h.now, false).is_empty());
    assert_eq!(h.ctl.state, 0x00);
    held_until_a_resume(&mut h);
}

/// `Charger::request_energy_read` checks the timers of the link and observes nothing: a line that
/// comes before the next `poll_transmit` brings the link going down and the `$AB` of a reboot
/// together. The reboot is the later one: the `$FS` sent again is Nova's pause.
#[test]
fn reboot_notice_observed_with_the_link_going_down_ends_the_cut() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5_000);
    h.ctl.mute = true;
    let from = h.sent.len();
    h.advance_until(20_000, |h| h.sent.len() == from + 3);
    h.jump(2_500);
    assert_eq!(h.health(), Health::Up);
    assert!(h.ch.request_energy_read(h.now).is_err());
    assert_eq!(h.health(), Health::Down);
    h.ctl.mute = false;
    h.ctl.boot_lock_enabled = false;
    let boot = h.ctl.boot(h.now, false);
    // The `$AT 00` is lost, and an `$AT 03` follows the `$AB`.
    let ab = boot.windows(4).position(|w| w == b"$AB ").unwrap();
    h.inject(&boot[ab..]);
    h.advance(10_000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

#[test]
fn scenario_link_flap_over_a_pause_of_nova() {
    let mut h = charging();
    h.set_installer_max(0);
    h.advance(6_000);
    for _ in 0..2 {
        h.ctl.mute = true;
        h.advance_until(20_000, |h| h.health() == Health::Down);
        h.ctl.mute = false;
        h.advance_until(20_000, |h| h.health() == Health::Up);
        assert_eq!(h.status(), by_nova(PauseCause::Gate));
    }
    let from = h.sent.len();
    h.set_installer_max(INSTALLER_MAX_MA);
    h.advance(RESUME_AT_MS + MIN_OFF_MS);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.ctl.state, 0x03);
}

// ---- Off → Normal ends an unexplained stop (owner decision 2026-12-13) --------------------

/// The controller already sleeps when Nova starts with mode Normal persisted (another
/// unit's Off, or an ESP-only reboot over a sleeping controller): an unexplained stop.
fn nova_starts_over_a_sleeping_controller(mode: Mode) -> ChargerHarness {
    let mut ctl = at_events(FakeController::charging_v9());
    let _before_nova = ctl.sleep_by_itself(0, Cause::Own);
    let settings = UserSettings {
        mode,
        ..normal(16_000)
    };
    let mut h = ChargerHarness::new(config(), settings, ctl);
    h.start();
    h.advance(5000);
    let cause = match mode {
        Mode::Off => PauseCause::ModeOff,
        _ => PauseCause::UserPause,
    };
    assert_eq!(h.status(), by_nova(cause), "first reading 0xFE at start");
    h
}

/// Bench report 2026-12-13 (L3, 4 MB board): Normal alone never resumed, nor did Off then
/// Normal; only `Resume` did.
#[test]
fn scenario_normal_after_off_with_the_controller_found_asleep() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    let from = h.sent.len();
    // Nobody touches the mode: respected, a replayed Normal included.
    h.advance(MIN_OFF_MS);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(MIN_OFF_MS);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    assert_eq!(h.status(), BY_USER);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS + 10_000);
    assert_eq!(h.count(from, "FE"), 0);
    let normal_at = h.now;
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(MIN_OFF_MS);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 1, "exactly one $FE: {fe:?}");
    assert!(fe[0] - normal_at <= 2000, "not deferred: {fe:?}");
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// Same, with Normal inside the minimum off time (here Nova's start window): accepted, the
/// resume deferred to the end of the window, then exactly one `$FE`.
#[test]
fn normal_after_off_resumes_after_the_min_off_time() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(10_000);
    assert!(h.command(Command::SetMode(Mode::Normal)).is_ok());
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(MIN_OFF_MS));
    h.advance(MIN_OFF_MS - 1 - h.now);
    assert_eq!(h.count(from, "FE"), 0);
    h.advance(MIN_OFF_MS);
    assert_eq!(fe_times(&h, from), vec![MIN_OFF_MS]);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// Mode Off persisted at Nova's start over a sleeping controller: the unexplained stop
/// latches while the mode is already Off, and Normal then resumes it.
#[test]
fn normal_after_a_persisted_off_resumes_once() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Off);
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(10_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// A gate closed at the moment of Normal (stale state, link silent): the pause ends, and the charge
/// starts by the rules of Nova's own pause, after the dwell.
#[test]
fn scenario_normal_after_off_with_a_closed_gate() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    h.ctl.mute = true;
    h.advance_until(30_000, |h| {
        !h.ch.state(h.now).closed.iter().all(|g| g == Gate::ModeOff)
    });
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert!(!h.ch.state(h.now).closed.is_empty(), "a gate is closed");
    h.ctl.mute = false;
    h.advance_until(30_000, |h| h.ch.state(h.now).closed.is_empty());
    let opened = h.now;
    assert_eq!(h.count(from, "FE"), 0);
    h.advance(3 * MIN_OFF_MS);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 1, "{fe:?}");
    // The gate opened in the last 10 ms.
    assert!(fe[0] + 10 >= opened + u64::from(DEFAULT_RESUME_DWELL_MS));
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// A fault at the moment of Normal closes a gate: no resume during it. The choice has ended the pause,
/// so a reboot out of the fault is followed by the usual start.
#[test]
fn scenario_normal_after_off_during_a_fault_resumes_nothing() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    let fault = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&fault);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert!(h.ch.state(h.now).closed.contains(Gate::ControllerFault));
    h.advance(60_000);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    let rebooted_at = h.now;
    h.advance(3 * MIN_OFF_MS);
    let woke = h.wakes_from(from).next().map(|s| s.at_ms);
    assert!(
        woke.is_some_and(|at| at >= rebooted_at + MIN_OFF_MS),
        "{woke:?}"
    );
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// A disabled controller (0xFF) at the moment of Normal: `Resume` would be refused, so Off → Normal
/// resumes nothing either while it lasts. A reboot ends it, and the usual start follows.
#[test]
fn scenario_normal_after_off_on_a_disabled_controller_resumes_nothing() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS);
    let from = h.sent.len();
    h.ctl.state = 0xFF;
    let at = h.ctl.at_line();
    h.inject(&at);
    assert_eq!(h.status(), ChargeStatus::Disabled);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(60_000);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    let rebooted_at = h.now;
    h.advance(3 * MIN_OFF_MS);
    let woke = h.wakes_from(from).next().map(|s| s.at_ms);
    assert!(
        woke.is_some_and(|at| at >= rebooted_at + MIN_OFF_MS),
        "{woke:?}"
    );
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// Off → Normal inside the minimum off time, its resume deferred: the line goes silent and a gate
/// closes before the `$FE`.
#[test]
fn scenario_deferred_resume_cancelled_by_a_gate() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(MIN_OFF_MS));
    h.ctl.mute = true;
    h.advance_until(MIN_OFF_MS, |h| !h.ch.state(h.now).closed.is_empty());
    assert!(h.now < MIN_OFF_MS, "the gate closes during the deferral");
    h.ctl.mute = false;
    h.advance_until(30_000, |h| h.ch.state(h.now).closed.is_empty());
    let opened = h.now;
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    h.advance(3 * MIN_OFF_MS);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 1, "{fe:?}");
    // The gate opened in the last 10 ms.
    assert!(fe[0] + 10 >= opened + u64::from(DEFAULT_RESUME_DWELL_MS));
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// A pause replaces a deferred Off → Normal resume: only a new decision starts the charge.
#[test]
fn pause_over_a_deferred_resume_wins() {
    let mut h = nova_starts_over_a_sleeping_controller(Mode::Normal);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(MIN_OFF_MS));
    h.command(Command::Pause).unwrap();
    h.advance(3 * MIN_OFF_MS);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
    assert_eq!(h.status(), BY_USER);
    h.command(Command::Resume).unwrap();
    h.advance(5000);
    assert_eq!(h.count(from, "FE"), 1);
}

// ---- a resume cancelled without a final answer -------------------------------------------

/// How the `$FE` of a resume ends without a final answer before a gate closes.
#[derive(Clone, Copy, Debug)]
enum UnansweredFe {
    /// Still in flight when the gate closes.
    InFlight,
    /// Timed out, and the gate closes before the link sends it again.
    TimedOut,
    /// Answered with a bare `$NK` (unconfirmed), then the gate closes.
    BareNak,
}

/// An unexplained stop, then a `Resume` (recorded in the harness like `ChargerHarness::command`
/// does), and frames taken until Nova's `$FE`, whose controller answer is returned unsent.
fn resume_unexplained_stop_until_fe(h: &mut ChargerHarness) -> (usize, Vec<Vec<u8>>) {
    let from = h.sent.len();
    h.ch.command(h.now, Command::Resume).unwrap();
    h.resumes.push(h.now);
    loop {
        let chunks = h.send_one().expect("a frame before $FE");
        if h.sent.last().is_some_and(|s| s.body == "FE") {
            return (from, chunks);
        }
        for c in chunks {
            h.receive(&c);
        }
    }
}

/// The gate "installer configuration invalid" closes (installer maximum 0) or reopens.
fn installer_gate(h: &mut ChargerHarness, closed: bool) {
    h.set_installer_max(if closed { 0 } else { INSTALLER_MAX_MA });
    assert_eq!(
        h.ch.state(h.now)
            .closed
            .contains(Gate::InstallerConfigInvalid),
        closed
    );
}

/// The user resumes an unexplained stop, its `$FE` gets no final answer, and a gate closes before the
/// link sends it again, the controller still asleep: the pause is Nova's own, and one `$FE` follows the
/// dwell once the gate reopens.
#[test]
fn scenario_gate_closed_after_an_unanswered_fe() {
    for case in [
        UnansweredFe::InFlight,
        UnansweredFe::TimedOut,
        UnansweredFe::BareNak,
    ] {
        let mut h = charging_local_button();
        local_stop(&mut h);
        h.advance(MIN_OFF_MS + 5000);
        assert_eq!(h.status(), BY_USER);
        h.ctl.override_next(
            "FE",
            match case {
                UnansweredFe::BareNak => Override::BareNak,
                _ => Override::Mute,
            },
        );
        let (from, chunks) = resume_unexplained_stop_until_fe(&mut h);
        match case {
            UnansweredFe::InFlight => {}
            UnansweredFe::TimedOut => {
                h.jump(u64::from(rapi::link::DEFAULT_REPLY_TIMEOUT_MS) + 1);
                h.ch.handle_tick(h.now);
            }
            UnansweredFe::BareNak => {
                for c in chunks {
                    h.receive(&c);
                }
            }
        }
        let rc = h.ch.link().snapshot().run_command.expect("$FE");
        assert_eq!(rc.op, RunOp::Enable, "{case:?}");
        assert_ne!(rc.outcome, RunOutcome::Accepted, "{case:?}");
        assert_ne!(rc.outcome, RunOutcome::Refused, "{case:?}");
        installer_gate(&mut h, true);
        let gate = by_nova(PauseCause::Gate);
        assert_eq!(h.status(), gate, "{case:?}: at the cancel");
        for _ in 0..100 {
            h.advance(100);
            assert_eq!(h.status(), gate, "{case:?} at {}", h.now);
        }
        assert_eq!(h.count(from, "FE"), 1, "{case:?}");
        assert_eq!(h.ctl.state, 0xFE, "{case:?}");
        installer_gate(&mut h, false);
        let opened = h.now;
        h.advance(DEFAULT_RESUME_DWELL_MS as u64 + 120_000);
        let fe = fe_times(&h, from);
        assert_eq!(fe.len(), 2, "{case:?}: {:?}", h.control_frames_from(from));
        assert!(fe[1] >= opened + u64::from(DEFAULT_RESUME_DWELL_MS));
        assert_eq!(h.status(), ChargeStatus::Charging, "{case:?}");
    }
}

/// Same, but the lost `$FE` did wake the controller (reply lost): the next reading shows it
/// active, which ends the stop, so the gate's `$FS` is Nova's pause, resumed after the
/// dwell.
#[test]
fn scenario_lost_fe_that_did_wake_the_controller() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS + 5000);
    h.ctl.override_next("FE", Override::ReplyLost);
    // The answer (and any trailing `$AT`) is lost with the reply.
    let (from, _lost) = resume_unexplained_stop_until_fe(&mut h);
    installer_gate(&mut h, true);
    // `Enable()` reaches 0x03 after 250 ms: its `$AT 03` is the next reading.
    h.jump(300);
    assert_eq!(h.ctl.state, 0x03);
    assert_ne!(h.status(), BY_USER, "an active reading ends the stop");
    h.advance(10_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    installer_gate(&mut h, false);
    h.advance(DEFAULT_RESUME_DWELL_MS as u64 + 10_000);
    assert_eq!(
        h.count(from, "FE"),
        2,
        "resumed after the dwell: {:?}",
        h.control_frames_from(from)
    );
    assert_eq!(h.status(), ChargeStatus::Charging);
}

// ---- change `m2-pause-across-restart`, D7: a wake whose relay closure was not seen ----------
//
// The `$AT fe` of the pause or of the sleep is lost too in these tests: its relay flag would
// start the off time by itself (last section), whatever the watch on the wake does.

/// Nova's `$FE` is answered at t = 60000 ms and the next reading, at 60100 ms, is `Enable()`'s
/// 0x00; the relay closes at 60250 ms and its `$AT 03` is lost. Returned at t = 64900 ms,
/// before the next `$GS`: Nova's last reading is still that 0x00.
fn wake_with_an_unseen_closure() -> ChargerHarness {
    let ctl = at_events(FakeController::charging_v9());
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    // Nova starts at 100 ms, so that a `$GS` (every 5000 ms) falls in the 0x00 phase.
    h.now = 100;
    h.nova_start_ms = h.now;
    h.start();
    h.advance(29_000 - h.now);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(60_000 - h.now);
    h.ctl.drop_next_at = true;
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(fe_times(&h, from), vec![60_000]);
    let rc = h.ch.link().snapshot().run_command.expect("the `$FE`");
    assert_eq!(
        (rc.op, rc.outcome),
        (RunOp::Enable, RunOutcome::Accepted),
        "answered"
    );
    h.advance(64_900 - h.now);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    assert_eq!(h.ctl.state, 0x03, "the relay closed");
    let read = h.ch.link().snapshot().state.expect("a reading");
    assert_eq!((read.value, read.observed_at_ms), (0x00, 60_100));
    h
}

/// The `$FS` opens a relay Nova never saw closed: the off time starts at that `$FS`, not at
/// the 0x00 reading 4900 ms before it.
#[test]
fn scenario_pause_after_a_wake_whose_relay_closure_was_not_seen() {
    let mut h = wake_with_an_unseen_closure();
    let from = h.sent.len();
    h.ctl.drop_next_at = true;
    h.set_installer_max(0);
    assert!(!h.ctl.drop_next_at, "the `$AT fe` was lost");
    let fs = h.index_of(from, "FS").expect("FS");
    assert_eq!(h.sent[fs].at_ms, 64_900);
    assert!(
        !h.bodies_from(from)[..fs - from].contains(&"GS"),
        "no reading between the closure and the `$FS`"
    );
    assert_eq!(h.ctl.state, 0xFE);
    h.set_installer_max(32_000);
    // A user who insists (the harness also checks every `$FE` against the time the fake's relay
    // opened).
    assert_no_wake_for_one_off_time(&mut h, 64_900, "$FS");
    // The dwell ends at the same time: Nova resumed by itself.
    assert_eq!(fe_times(&h, from), vec![94_900]);
    assert_eq!(h.count(from, "SB"), 0);
}

/// The controller slept by itself: the relay may have closed and opened since the 0x00
/// reading, so the off time starts at the 0xFE reading.
#[test]
fn scenario_sleep_after_a_wake_whose_relay_closure_was_not_seen() {
    let mut h = wake_with_an_unseen_closure();
    let _slept_at = own_sleep_read_by_a_poll(&mut h, Cause::DelayTimer);
    assert_eq!((h.now, h.status()), (65_100, BY_USER));
    h.advance(70_000 - h.now);
    // 25.1 s left. Counted from the 0x00 reading it would be 20.1 s: refused too, so the
    // time left is what tells them apart.
    assert_eq!(
        h.command(Command::Resume),
        Err(Rejected::TooSoon { retry_after_s: 26 })
    );
    h.advance(95_099 - h.now);
    assert_eq!(
        h.command(Command::Resume),
        Err(Rejected::TooSoon { retry_after_s: 1 })
    );
    h.advance(1);
    h.command(Command::Resume).unwrap();
    assert_eq!(h.ctl.state, 0x00, "waking");
}

/// The same after the `$SB` that releases the boot lock. The fake closes the relay within the
/// `$SB`; a real controller does it in its main loop, after a 0x00 reading here.
#[test]
fn scenario_pause_after_a_boot_lock_release_whose_relay_closure_was_not_seen() {
    let mut ctl = at_events(FakeController::charging_v9());
    let _boot = ctl.boot(0, false);
    ctl.override_next("SB", Override::Ok("0"));
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    // The lock is gone when the controller answers: a reading that still showed it would be
    // a reboot.
    h.advance(MIN_OFF_MS - 1);
    h.ctl.boot_locked = false;
    h.advance_until(1000, |h| h.count(0, "SB") == 1);
    let sb = h.now;
    h.advance_until(6000, |h| {
        let read = h.ch.link().snapshot().state;
        read.is_some_and(|o| o.value == 0x00 && o.observed_at_ms > sb)
    });
    let read_at = h.now;
    h.ctl.state = 0x03; // The relay closes, its `$AT 03` lost.
    h.ctl.drop_next_at = true;
    h.advance(4000);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    let from = h.sent.len();
    let fs_at = gate_blip_unreported(&mut h);
    assert!(fs_at >= read_at + 4000);
    assert_no_wake_for_one_off_time(&mut h, fs_at, "$FS");
    h.advance(5000);
    assert_eq!(fe_times(&h, from).len(), 1, "resumed after it");
}

/// The last reading is 0xFE, but a press woke the controller into 0x00 under its boot lock, its
/// report lost. Nova's `$SB` then closes the relay; its answer and the `$AT 03` are lost, and a
/// gate closes before the `$FE`: that `$FS` opens the relay.
#[test]
fn pause_after_a_boot_lock_release_of_a_controller_last_read_asleep() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(61_000);
    // Its `$AT 00` is lost: read, it would start the off time.
    let notice = h.ctl.reboot(h.now, 0xFE);
    h.receive(&notice);
    // Up to the resync, before the `$FS` of the pause: with it accepted, the link would read again
    // before another one.
    while h.health() != Health::Up {
        assert!(h.step());
    }
    let _lost = h.ctl.press_button(h.now, false);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    h.ctl.drop_next_at = true;
    h.ctl.override_next("SB", Override::ReplyLost);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    assert_eq!(h.ctl.state, 0x03, "the relay closed");
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFE);
    h.ctl.drop_next_at = true;
    h.set_installer_max(0);
    h.advance_until(3000, |h| h.index_of(from, "FS").is_some());
    assert!(!h.ctl.drop_next_at, "the `$AT fe` was lost");
    let frames = h.bodies_from(from);
    assert_eq!(
        frames[..4],
        ["SY", "SC 16 V", "SB", "FS"],
        "no reading between"
    );
    let fs_at = h.sent[from + 3].at_ms;
    h.set_installer_max(32_000);
    assert_no_wake_for_one_off_time(&mut h, fs_at, "$FS");
}

/// P10: the `$SB` is answered, the lock is released and the controller stays in 0x00. Only the
/// first 0x00 reading starts the off time, so Nova's hold ends 30 s later for good.
#[test]
fn scenario_controller_that_stays_in_state_0x00_after_the_boot_lock_release() {
    let mut ctl = at_events(FakeController::charging_v9());
    let _boot = ctl.boot(0, false);
    ctl.override_next("SB", Override::Ok("0"));
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    // The lock is gone when the controller answers: a reading that still showed it would be
    // a reboot.
    h.advance(MIN_OFF_MS - 1);
    h.ctl.boot_locked = false;
    h.advance_until(1000, |h| h.count(0, "SB") == 1);
    let sb = h.now;
    h.advance(6000);
    let resume_at = h.ch.state(h.now).resume_at_ms.expect("held once");
    assert!(resume_at <= sb + 5000 + MIN_OFF_MS, "{resume_at}");
    while h.now < resume_at {
        assert_eq!(h.ch.state(h.now).resume_at_ms, Some(resume_at));
        h.advance((resume_at - h.now).min(1000));
    }
    for _ in 0..60 {
        assert_eq!(h.ch.state(h.now).resume_at_ms, None, "at {}", h.now);
        h.advance(1000);
    }
    assert_eq!(h.ctl.state, 0x00);
    assert_eq!(h.count(0, "FS"), 0);
}

/// Hole (a) of D7: no `$GS` falls in the 0x00 phase, the `$AT 03` is lost and the controller
/// sleeps by itself. Nova reads 0xFE after 0xFE, but the relay closed and opened. With the
/// `$FE` accepted, or its first answer lost.
#[test]
fn scenario_asleep_before_and_after_a_wake() {
    for reply_lost in [false, true] {
        let mut h = ChargerHarness::started(at_events(FakeController::charging_v9()), 16_000);
        h.advance(29_000 - h.now);
        h.command(Command::SetMode(Mode::Off)).unwrap();
        h.advance(60_500 - h.now);
        if reply_lost {
            h.ctl.override_next("FE", Override::ReplyLost);
        }
        h.ctl.drop_next_at = true;
        let from = h.sent.len();
        h.command(Command::SetMode(Mode::Normal)).unwrap();
        assert_eq!(fe_times(&h, from), vec![60_500]);
        h.advance(64_900 - h.now);
        assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
        assert_eq!(h.ctl.state, 0x03, "the relay closed");
        assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFE);
        let slept_at = own_sleep_read_by_a_poll(&mut h, Cause::DelayTimer);
        assert_eq!((h.now, h.status()), (65_000, BY_USER));
        let from = h.sent.len();
        let what = format!("reply lost: {reply_lost}");
        assert_no_wake_for_one_off_time(&mut h, slept_at, &what);
        assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
        h.advance(95_000 - h.now);
        h.command(Command::Resume).unwrap();
        assert_eq!(fe_times(&h, from), vec![95_000]);
    }
}

/// Several 0x00 readings do not end the watch on a wake; a reading of 0x01 does (0x03 too, but
/// the 0x00 read after it would start the off time by the ordinary rule).
#[test]
fn scenario_only_an_outcome_ends_the_watch_on_a_wake() {
    for seen in [false, true] {
        let mut h = wake_with_an_unseen_closure();
        // The controller is slow to leave 0x00: two more polls read it.
        h.ctl.state = 0x00;
        h.advance(70_200 - h.now);
        assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0x00);
        let awake = if seen { 0x01 } else { 0x03 };
        h.ctl.state = awake;
        h.ctl.drop_next_at = !seen;
        h.advance(4000);
        let read = h.ch.link().snapshot().state.unwrap().value;
        assert_eq!(read, if seen { 0x01 } else { 0x00 });
        if seen {
            h.ctl.state = 0x00;
            h.advance_until(6000, |h| {
                h.ch.link().snapshot().state.unwrap().value == 0x00
            });
        }
        let from = h.sent.len();
        let fs = gate_blip_unreported(&mut h);
        let too_soon = h.command(Command::Resume);
        if seen {
            // Still the window of the first 0x00 reading.
            let left_s = (60_100 + MIN_OFF_MS - h.now).div_ceil(1000) as u32;
            assert!(left_s < 30);
            assert_eq!(
                too_soon,
                Err(Rejected::TooSoon {
                    retry_after_s: left_s
                })
            );
        } else {
            assert_eq!(too_soon, Err(Rejected::TooSoon { retry_after_s: 30 }));
            h.advance(fs + MIN_OFF_MS - 1 - h.now);
            assert_eq!(h.count(from, "FE"), 0);
        }
    }
}

/// Review of D7, hole (b): after the unseen closure a fault opens the relay, the controller
/// recovers through 0x00 and closes it again unseen. The fault reading did not show the
/// outcome of that second closure.
#[test]
fn scenario_pause_after_an_unseen_closure_and_a_fault() {
    let mut h = wake_with_an_unseen_closure();
    let at = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&at);
    assert_eq!(h.status(), ChargeStatus::Fault { state: 0x06 });
    h.ctl.state = 0x00;
    h.advance(70_200 - h.now);
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0x00);
    h.ctl.state = 0x03; // The relay closes, its `$AT 03` lost.
    h.ctl.drop_next_at = true;
    h.advance(3000);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    let fs_at = gate_blip_unreported(&mut h);
    assert_no_wake_for_one_off_time(&mut h, fs_at, "$FS");
}

/// The cost of hole (a)'s rule: a `$FE` the controller answers but ignores cannot be told from
/// a wake that ended unseen, so the next resume waits for one off time. It is never blocked:
/// each off time needs a new `$FE`, and the first one that works charges. A refused `$FE`
/// costs nothing.
#[test]
fn ignored_wakes_delay_each_resume_by_one_off_time_only() {
    for (reply, delay_ms) in [(Override::Ok(""), MIN_OFF_MS), (Override::Nk(""), 0)] {
        const IGNORED: usize = 4;
        let mut h = charging_local_button();
        local_stop(&mut h);
        h.advance(MIN_OFF_MS);
        for _ in 0..IGNORED {
            h.ctl.override_next("FE", reply.clone());
        }
        let from = h.sent.len();
        for attempt in 1..=IGNORED {
            h.command(Command::Resume).unwrap();
            assert_eq!(h.count(from, "FE"), attempt);
            h.advance(5000);
            assert_eq!(h.status(), BY_USER, "still asleep");
            if delay_ms > 0 {
                assert!(matches!(
                    h.command(Command::Resume),
                    Err(Rejected::TooSoon { .. })
                ));
            }
            h.advance(delay_ms);
        }
        h.command(Command::Resume).unwrap();
        h.advance(1000);
        assert_eq!(h.count(from, "FE"), IGNORED + 1);
        assert_eq!(h.status(), ChargeStatus::Charging, "{reply:?}");
    }
}

/// The same for a `$FE` lost on the line: Nova keeps the resume and sends it again by itself.
#[test]
fn lost_wake_is_sent_again() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS);
    h.ctl.override_next("FE", Override::Mute);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    h.advance(60_000);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 2);
    assert!(fe[1] - fe[0] <= 5000, "no off time in between: {fe:?}");
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// A fault during a charge opens the relay; the controller ends the fault by itself, through
/// 0x00, and closes the relay again with no command of Nova's, its `$AT 03` lost.
/// `zero_read`: a `$GS` reads that 0x00; otherwise Nova's last reading is the fault.
fn fault_then_an_unseen_closure(zero_read: bool) -> ChargerHarness {
    let mut h = charging();
    h.advance(200);
    let at = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&at);
    assert_eq!(h.status(), ChargeStatus::Fault { state: 0x06 });
    if zero_read {
        h.ctl.state = 0x00;
        h.advance_until(6000, |h| {
            h.ch.link().snapshot().state.unwrap().value == 0x00
        });
    }
    h.ctl.state = 0x03;
    h.ctl.drop_next_at = true;
    h.advance(3000);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    let read = h.ch.link().snapshot().state.unwrap().value;
    assert_eq!(read, if zero_read { 0x00 } else { 0x06 });
    h
}

fn assert_no_wake_for_one_off_time(h: &mut ChargerHarness, opened_at: u64, what: &str) {
    let from = h.sent.len();
    while h.now < opened_at + MIN_OFF_MS {
        assert!(
            matches!(h.command(Command::Resume), Err(Rejected::TooSoon { .. })),
            "{what}: resume accepted at {}, relay opened at {opened_at}",
            h.now
        );
        h.advance(100);
    }
    assert!(fe_times(h, from)
        .iter()
        .all(|t| *t >= opened_at + MIN_OFF_MS));
}

/// Pause for a closed gate, reopened at once, the `$AT fe` lost; the time of its `$FS`.
fn gate_blip_unreported(h: &mut ChargerHarness) -> u64 {
    h.ctl.drop_next_at = true;
    let fs_at = gate_blip(h);
    assert!(!h.ctl.drop_next_at, "the `$AT fe` was lost");
    assert_eq!(h.ctl.state, 0xFE);
    fs_at
}

/// The controller sleeps by itself, its `$AT fe` lost, and the next `$GS` reads it with the
/// relay open already; the time of the sleep.
fn own_sleep_read_by_a_poll(h: &mut ChargerHarness, cause: Cause) -> u64 {
    let _lost = h.ctl.sleep_by_itself(h.now, cause);
    let slept_at = h.now;
    h.advance_until(6000, |h| {
        let read = h.ch.link().snapshot().state.unwrap();
        read.value == 0xFE && read.observed_at_ms > slept_at
    });
    slept_at
}

#[test]
fn scenario_pause_after_a_fault_whose_end_was_not_seen() {
    let mut h = fault_then_an_unseen_closure(true);
    let fs_at = gate_blip_unreported(&mut h);
    assert_no_wake_for_one_off_time(&mut h, fs_at, "0x00 read");
}

/// Last reading the fault itself. The link sends no `$FS` of Nova's on it (`untouchable`):
/// here the `$SC` before the `$FS` brings back a 0x03, and the ordinary rule applies. The console
/// refuses its `$FS` too. But the controller can sleep by itself.
#[test]
fn scenario_relay_opened_with_a_fault_as_the_last_reading() {
    let mut h = fault_then_an_unseen_closure(false);
    let from = h.sent.len();
    h.set_installer_max(0);
    assert_eq!(h.control_frames_from(from), vec!["SC 6 V", "FS"]);
    let opened_at = h.now;
    h.set_installer_max(32_000);
    assert_no_wake_for_one_off_time(&mut h, opened_at, "Nova's $FS");
    for zero_read in [false, true] {
        let mut h = fault_then_an_unseen_closure(zero_read);
        let opened_at = own_sleep_read_by_a_poll(&mut h, Cause::DelayTimer);
        assert_no_wake_for_one_off_time(&mut h, opened_at, "own sleep");
    }
    let mut h = fault_then_an_unseen_closure(false);
    assert!(h.console("$FS").is_err(), "refused on a fault");
}

/// A controller that stays in 0x00 after a fault is not held: its readings start no off time.
#[test]
fn controller_that_stays_in_state_0x00_after_a_fault_is_not_held() {
    let mut h = charging();
    let at = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&at);
    h.ctl.state = 0x00;
    let from = h.sent.len();
    for _ in 0..90 {
        h.advance(1000);
        assert_eq!(h.ch.state(h.now).resume_at_ms, None, "at {}", h.now);
    }
    assert_eq!(h.count(from, "FS"), 0);
}

/// A press or the delay timer wakes a sleeping controller at t = 99900 ms, with no command of
/// Nova's: `Enable()` passes through 0x00, which a `$GS` reads at 100000 ms, and closes the
/// relay at 100150 ms, its `$AT 03` lost. Returned at 100900 ms, before the link reads the 0x00 again
/// to pause it.
fn local_wake_with_an_unseen_closure(cause: Cause) -> ChargerHarness {
    let mut h = charging_local_button();
    h.advance(3000);
    local_stop(&mut h);
    h.advance(99_900 - h.now);
    assert!(h.ctl.wake_locally(h.now, cause));
    h.ctl.drop_next_at = true;
    h.advance(1000);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    assert_eq!(h.ctl.state, 0x03, "the relay closed");
    let read = h.ch.link().snapshot().state.unwrap();
    assert_eq!((read.value, read.observed_at_ms), (0x00, 100_000));
    h
}

#[test]
fn scenario_pause_after_a_local_wake_whose_relay_closure_was_not_seen() {
    for cause in [Cause::Button, Cause::DelayTimer] {
        let mut h = local_wake_with_an_unseen_closure(cause);
        let fs_at = gate_blip_unreported(&mut h);
        assert_no_wake_for_one_off_time(&mut h, fs_at, "$FS");
    }
}

#[test]
fn scenario_sleep_after_a_local_wake_whose_relay_closure_was_not_seen() {
    for cause in [Cause::Button, Cause::DelayTimer] {
        let mut h = local_wake_with_an_unseen_closure(cause);
        let opened_at = own_sleep_read_by_a_poll(&mut h, cause);
        assert_no_wake_for_one_off_time(&mut h, opened_at, "own sleep");
    }
}

/// Nothing of the wake is read, the gate's `$FS` is lost, and the controller then sleeps by
/// itself: the `$FS` did not end the watch, so that 0xFE reading starts the off time.
#[test]
fn scenario_sleep_after_a_wake_and_a_lost_pause() {
    let mut h = ChargerHarness::started(at_events(FakeController::charging_v9()), 16_000);
    h.advance(29_000 - h.now);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(60_500 - h.now);
    h.ctl.drop_next_at = true;
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(1500);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    let from = h.sent.len();
    h.ctl.mute = true;
    h.set_installer_max(0);
    assert_eq!(h.count(from, "FS"), 1);
    h.advance(1000);
    h.ctl.mute = false;
    assert_eq!(h.ctl.state, 0x03, "the `$FS` was lost");
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFE);
    // Read by an `$AT` that shows the relay open: a poll would come after the re-sent `$FS`,
    // which starts the off time too.
    let _lost = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    let opened_at = h.now;
    h.advance(1);
    let at = h.ctl.at_line();
    assert!(
        String::from_utf8_lossy(&at).contains(" 0000^"),
        "relay open"
    );
    h.inject(&at);
    assert_eq!(h.count(from, "FS"), 1);
    h.set_installer_max(32_000);
    assert_no_wake_for_one_off_time(&mut h, opened_at, "own sleep");
}

// ---- the relay flag of a sleep (vflag 0x0040) --------------------------------------------

/// The controller sleeps by itself, and is woken at t = 100100 ms, just after a `$GS`, by the
/// button or the delay timer. Nothing of it is read: at 103100 ms, the relay closed, Nova's last
/// reading is still 0xFE (or 0xFF, from `asleep`).
fn silent_local_wake(cause: Cause, button_local: bool, asleep: u8) -> ChargerHarness {
    let mut h = if button_local {
        charging_local_button()
    } else {
        charging()
    };
    h.advance(3000);
    let at = h.ctl.sleep_by_itself(h.now, cause);
    h.inject(&at);
    h.ctl.state = asleep;
    h.advance(100_100 - h.now);
    assert!(h.ctl.wake_locally(h.now, cause));
    h.ctl.drop_next_at = true;
    h.advance(3000);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    assert_eq!(h.ctl.state, 0x03, "the relay closed");
    h
}

const LOCAL_WAKES: [(Cause, bool); 3] = [
    (Cause::Button, true),
    (Cause::DelayTimer, true),
    (Cause::DelayTimer, false),
];

/// Pause for a closed gate, reopened at once; the time of its `$FS`.
fn gate_blip(h: &mut ChargerHarness) -> u64 {
    let from = h.sent.len();
    h.set_installer_max(0);
    // At once, or once the `$FS` in flight has got no answer.
    h.advance_until(2500, |h| h.index_of(from, "FS").is_some());
    let fs_at = h.sent[h.index_of(from, "FS").expect("FS")].at_ms;
    h.set_installer_max(32_000);
    fs_at
}

/// The controller sleeps by itself, Nova's `$FS` for it is lost, and it is woken 100 ms later by the
/// button or the delay timer with no report read: the relay is closed, the last reading 0xFE.
fn silent_wake_before_novas_pause(cause: Cause, button_local: bool) -> ChargerHarness {
    let mut h = if button_local {
        charging_local_button()
    } else {
        charging()
    };
    h.ctl.override_next("FS", Override::Mute);
    let at = h.ctl.sleep_by_itself(h.now, cause);
    h.inject(&at);
    h.advance(100);
    assert!(h.ctl.wake_locally(h.now, cause));
    h.ctl.drop_next_at = true;
    h.advance(500);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    assert_eq!(h.ctl.state, 0x03, "the relay closed");
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFE);
    h
}

#[test]
fn scenario_pause_after_a_wake_of_which_nothing_was_read() {
    for (cause, button_local) in LOCAL_WAKES {
        let mut h = silent_wake_before_novas_pause(cause, button_local);
        let fs_at = gate_blip(&mut h);
        assert_no_wake_for_one_off_time(&mut h, fs_at, "gate");

        let mut h = silent_wake_before_novas_pause(cause, button_local);
        let from = h.sent.len();
        h.command(Command::Pause).unwrap();
        h.advance_until(2500, |h| h.index_of(from, "FS").is_some());
        let fs_at = h.sent[h.index_of(from, "FS").expect("FS")].at_ms;
        assert_no_wake_for_one_off_time(&mut h, fs_at, "user pause");
    }
}

#[test]
fn scenario_sleep_after_a_wake_of_which_nothing_was_read() {
    for (cause, button_local) in LOCAL_WAKES {
        let mut h = silent_local_wake(cause, button_local, 0xFE);
        let at = h.ctl.sleep_by_itself(h.now, cause);
        h.inject(&at);
        let opened_at = h.now;
        assert_no_wake_for_one_off_time(&mut h, opened_at, "own sleep");
    }
}

/// The `$AT fe` is lost too, but a `$GS` falls while the vehicle still draws.
#[test]
fn sleep_after_a_silent_wake_shown_by_a_poll_only() {
    let mut h = silent_local_wake(Cause::Button, true, 0xFE);
    h.advance(104_000 - h.now);
    h.ctl.sleep_relay_ms = 3000;
    let _lost = h.ctl.sleep_by_itself(h.now, Cause::Button);
    let opened_at = h.now;
    h.advance(2000);
    assert_no_wake_for_one_off_time(&mut h, opened_at, "polled");
}

#[test]
fn sleep_after_a_charge_that_started_unseen_from_state_a() {
    let mut ctl = at_events(FakeController::idle_v9());
    ctl.awake_state = 0x01;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(100_100 - h.now);
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0x01);
    // Plugged in, then the relay closes: both reports lost.
    h.ctl.awake_state = 0x03;
    h.ctl.state = 0x03;
    h.ctl.drop_next_at = true;
    h.advance(3000);
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0x01);
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    let opened_at = h.now;
    assert_no_wake_for_one_off_time(&mut h, opened_at, "from state A");
}

#[test]
fn pause_after_a_silent_wake_from_disabled() {
    let mut h = silent_local_wake(Cause::Button, true, 0xFF);
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0xFF);
    let from = h.sent.len();
    h.advance(105_200 - h.now);
    // `$GS` at 105000 read 0x03, during a pause: the ordinary rule. Now with a 0x00 read.
    let fs_at = h.sent[h.index_of(from, "FS").expect("FS")].at_ms;
    assert_no_wake_for_one_off_time(&mut h, fs_at, "0x03 read");

    let mut h = charging_local_button();
    h.advance(3000);
    h.ctl.state = 0xFF;
    h.advance(99_900 - h.now);
    assert!(h.ctl.wake_locally(h.now, Cause::Button));
    h.ctl.drop_next_at = true;
    h.advance(3000);
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0x00);
    let fs_at = gate_blip(&mut h);
    assert_no_wake_for_one_off_time(&mut h, fs_at, "0x00 read");
}

#[test]
fn pause_after_a_fault_whose_every_report_was_lost() {
    let mut h = charging();
    h.advance(200);
    let _lost = h.ctl.enter_fault(h.now, 0x06);
    h.ctl.state = 0x00; // The fault came and went: only its end is read.
    h.advance_until(6000, |h| {
        h.ch.link().snapshot().state.unwrap().value == 0x00
    });
    h.ctl.state = 0x03;
    h.ctl.drop_next_at = true;
    h.advance(3000);
    assert!(!h.ctl.drop_next_at, "the `$AT 03` was lost");
    assert_eq!(h.ch.link().snapshot().state.unwrap().value, 0x00);
    let fs_at = gate_blip(&mut h);
    assert_no_wake_for_one_off_time(&mut h, fs_at, "0x00 read");
}

/// Nova pauses a charge at the returned time, while the vehicle draws: its last reading shows
/// 0xFE with the relay closed.
fn pause_shown_with_the_relay_closed(h: &mut ChargerHarness) -> u64 {
    h.ctl.sleep_relay_ms = 3000;
    let from = h.sent.len();
    h.command(Command::Pause).unwrap();
    let fs_at = h.sent[h.index_of(from, "FS").expect("FS")].at_ms;
    let snap = h.ch.link().snapshot();
    assert_eq!(snap.state.unwrap().value, 0xFE);
    assert_eq!(snap.vflags.unwrap().value & 0x0040, 0x0040);
    fs_at
}

/// The link drops right after a pause, and a local wake and a new stop fall in the cut: the
/// first line read after it shows the relay closed, like the last one before it, but it is
/// another charge that stopped.
#[test]
fn scenario_sleep_with_the_relay_closed_after_a_link_cut() {
    for cause in [Cause::Button, Cause::DelayTimer] {
        let mut h = charging_local_button();
        let _fs_at = pause_shown_with_the_relay_closed(&mut h);
        h.ctl.mute = true;
        h.advance(20_000);
        assert_eq!(h.health(), Health::Down);
        assert!(h.ctl.wake_locally(h.now, cause));
        h.advance(9000);
        assert_eq!(h.ctl.state, 0x03, "the relay closed");
        h.ctl.mute = false;
        let at = h.ctl.sleep_by_itself(h.now, cause);
        h.inject(&at);
        let opened_at = h.now;
        h.advance_until(6000, |h| h.health() == Health::Up);
        assert_no_wake_for_one_off_time(&mut h, opened_at, "after a cut");
    }
}

/// The same with a controller reboot instead of the cut: its `$AB` is read, the answers after
/// it are lost, and the new boot charges and sleeps within the poll period.
#[test]
fn sleep_with_the_relay_closed_after_a_controller_reboot() {
    let mut h = charging_local_button();
    h.ctl.boot_lock_enabled = false;
    let _fs_at = pause_shown_with_the_relay_closed(&mut h);
    h.advance(1000);
    let ab = h.ctl.reboot(h.now, 0x03);
    h.ctl.mute = true;
    h.inject(&ab);
    h.advance(3000);
    assert_ne!(h.health(), Health::Down);
    h.ctl.mute = false;
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    let opened_at = h.now;
    h.advance_until(6000, |h| h.health() == Health::Up);
    assert_no_wake_for_one_off_time(&mut h, opened_at, "after a reboot");
}

/// The vehicle draws for 3 s after the `$FS`: polls in that time may move the start of the off
/// time, by those 3 s at most. The same if the controller never clears the flag.
#[test]
fn scenario_relay_flag_that_stays_set() {
    for sleep_relay_ms in [3000, u64::MAX] {
        for phase_ms in [0, 2100, 3000, 4900] {
            let mut h = charging();
            h.ctl.sleep_relay_ms = sleep_relay_ms;
            h.advance(phase_ms);
            let from = h.sent.len();
            h.command(Command::Pause).unwrap();
            let fs_at = h.sent[h.index_of(from, "FS").expect("FS")].at_ms;
            while h.command(Command::Resume).is_err() {
                h.advance(100);
                assert!(
                    h.now <= fs_at + 3000 + MIN_OFF_MS,
                    "still refused at {}, `$FS` at {fs_at}, flag for {sleep_relay_ms} ms",
                    h.now
                );
            }
            assert!(h.now >= fs_at + MIN_OFF_MS);
        }
    }
}

/// Spec `rapi-link`, "Unseen reset without a boot lock" (change `m2-session-limits`, design D4c):
/// nothing but its state tells of the reset. The `$GC` of the minimum off time would tell the
/// current: refused here. The frame check judges the caps at the `$FE`.
#[test]
fn scenario_unseen_reset_without_a_boot_lock() {
    let mut ctl = FakeController::charging_v9();
    (ctl.voltmeter, ctl.boot_lock_enabled) = (true, false);
    let mut h = ChargerHarness::started(ctl, 6_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(MIN_OFF_MS);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 6));
    let _lost = h.ctl.boot(h.now, false);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 32));
    for _ in 0..2 {
        h.ctl.override_next("GC", Override::Nk(""));
    }
    h.advance_until(6_000, |h| h.ctl.state == 0xFE);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    // The off time starts at the reading of the sleep, up to 5 s later.
    h.advance_until(MIN_OFF_MS + 6_000, |h| h.count(from, "FE") == 1);
    assert_eq!(h.control_frames_from(from), ["SC 6 V", "FE"]);
    h.advance(1_000);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 6));
}

/// Found by `charger_voltage_differential`: a service level change (automatic L1/L2, LCD menu) puts
/// the current back at the controller's maximum, without a reset and without a word to Nova. After a
/// pause the charge resumed at 32 A for 6 A allowed (design D4c).
#[test]
fn regression_service_level_change_during_a_pause_resumes_at_the_limit() {
    let mut h = ChargerHarness::started(at_events(FakeController::charging_v9()), 6_000);
    h.advance(60_000);
    h.command(Command::Pause).unwrap();
    h.advance(MIN_OFF_MS);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 6));
    h.ctl.change_service_level();
    assert_eq!(h.ctl.capacity_a, 32);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    assert_eq!(h.control_frames_from(from), ["SC 6 V", "FE"]);
    h.jump(250);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 6));
}

// ---- a wake that nobody asked for ends no user pause ------------------------------------------

/// Paused by the user, the button left with the controller and the boot lock off: nothing but the
/// readings tells a reboot. `$AB` is handled, Nova's `$FS` sent again and its `$AT FE` read, all
/// before the end of the resync. `cut`: that resync is the one after a link cut.
fn paused_again_in_a_resync(cut: bool) -> ChargerHarness {
    let mut h = charging_local_button();
    h.ctl.boot_lock_enabled = false;
    h.command(Command::Pause).unwrap();
    h.advance(5_000);
    if cut {
        h.ctl.mute = true;
        h.advance_until(20_000, |h| h.health() == Health::Down);
        assert!(h.start_resync());
    }
    let from = h.sent.len();
    let boot = h.ctl.boot(h.now, false);
    h.receive(&boot);
    while h.ctl.state != 0xFE {
        assert!(h.step());
    }
    assert_eq!(h.count(from, "FS"), 1, "sent again");
    assert_eq!(h.health(), Health::Syncing);
    let read = h.ch.link().snapshot().state.map(|o| o.value);
    assert_eq!(read, Some(0xFE), "its $AT");
    h
}

/// A second reboot in the same resync, all its bytes lost: only the `$GS` that ends the resync shows
/// the controller awake. It may be that reboot, so it is no press.
#[test]
fn unseen_reboot_after_a_pause_read_in_a_resync_ends_no_user_pause() {
    for cut in [false, true] {
        let mut h = paused_again_in_a_resync(cut);
        let from = h.sent.len();
        let _lost = h.ctl.boot(h.now, false);
        assert_eq!(h.ctl.state, 0x03);
        h.advance(5_000);
        assert_eq!(h.health(), Health::Up);
        assert_eq!((cut, h.status()), (cut, BY_USER));
        assert_eq!(h.ctl.state, 0xFE);
        assert!(h.count(from, "FS") >= 1);
        // With the link up again, a press ends the pause as before.
        let at = h.ctl.press_button(h.now, false);
        h.inject(&at);
        assert_eq!(h.status(), ChargeStatus::Charging);
    }
}
