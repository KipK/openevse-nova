//! Spec `charge-control` scenarios of task group 5 (change `m1-charge-control`): run-state
//! ownership (D4, D5), pause/resume and the dwell, and the minimum off time (D11, with the
//! safety re-review amendments A and B). Oracles: the fake controller's ground truth (see
//! `charger_support`). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, config, normal, ChargerHarness, EXTERNAL};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, Mode, PauseCause, Rejected,
    MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use link_support::{Cause, FakeController, Override};
use rapi::link::{Health, RunOp, RunOutcome};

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

/// Same with the button left local (`$FF B` not compiled in): presses act on the
/// controller.
fn charging_local_button() -> ChargerHarness {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.btn_menu = false;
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
    assert_eq!(h.status(), EXTERNAL);
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 0);
    let from = h.sent.len();
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    assert_eq!(h.control_frames_from(from), vec!["SC 10 V"]);
    assert_eq!(h.status(), EXTERNAL);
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
    assert_eq!(h.status(), EXTERNAL);
    h.advance(MIN_OFF_MS + 5000);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(70_000);
    assert_eq!(
        h.count(from, "FE"),
        0,
        "Normal resumes Nova's pause only (Q1)"
    );
    assert_eq!(h.status(), EXTERNAL);
}

#[test]
fn scenario_held_after_a_controller_reboot() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(5000);
    assert_eq!(h.ctl.state, 0x00);
    assert_eq!(h.status(), EXTERNAL);
}

#[test]
fn scenario_sleeping_controller_at_nova_start() {
    let mut ctl = at_events(FakeController::charging_v9());
    let _ = ctl.sleep_by_itself(0, Cause::DelayTimer);
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    assert_eq!(h.status(), EXTERNAL);
    h.advance(180_000);
    assert_eq!(h.count(0, "FE"), 0);
    assert_eq!(h.count(0, "SB"), 0);
    assert_eq!(h.status(), EXTERNAL);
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
    assert_eq!(h.status(), EXTERNAL);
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
    assert_eq!(h.status(), EXTERNAL);
}

#[test]
fn scenario_controller_reboot_keeps_a_local_stop() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    let from = h.sent.len();
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(180_000);
    assert_eq!(h.count(from, "SB"), 0);
    assert_eq!(h.count(from, "FE"), 0);
    assert!(h.ctl.boot_locked);
    let from = h.sent.len();
    h.command(Command::Resume).unwrap();
    assert!(h.index_of(from, "SB").is_some());
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_local_resume_ends_the_stop() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(10_000);
    let at = h.ctl.press_button(h.now, false);
    h.inject(&at);
    assert_eq!(h.status(), ChargeStatus::Charging);
    h.advance(10_000);
    let from = h.sent.len();
    local_stop(&mut h);
    assert_eq!(h.status(), EXTERNAL);
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
}

/// Residual risk of groups 1–2: a `$FS` kept across a link cut must not make a sleep the
/// controller entered unseen (reboot under its delay timer) look like Nova's.
#[test]
fn controller_rebooted_asleep_during_a_cut_is_an_external_stop() {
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
    assert_eq!(h.status(), EXTERNAL);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.advance(180_000);
    assert_eq!(h.count(from, "FE"), 0);
    // An explicit resume ends it.
    h.command(Command::Resume).unwrap();
    assert!(h.index_of(from, "FE").is_some());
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
    assert_eq!(h.status(), EXTERNAL);
    let from = h.sent.len();
    h.advance(180_000);
    assert_eq!(h.count(from, "FE") + h.count(from, "SB"), 0);
}

/// A reboot whose `$AT 00` boot marker is lost: the sleeping state found after it is not
/// attributed to the `$FS` re-sent after `$AB`.
#[test]
fn reboot_without_boot_marker_is_an_external_stop() {
    let mut h = charging();
    h.command(Command::SetMode(Mode::Off)).unwrap();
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
    assert_eq!(h.status(), EXTERNAL);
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
fn scenario_user_resumes_an_external_stop() {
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
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

#[test]
fn scenario_resume_cancelled_by_a_closing_gate() {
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
    h.advance(300_000);
    assert_eq!(h.count(from, "FE"), 0, "{:?}", h.control_frames_from(from));
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), EXTERNAL, "only a resume ends it");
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
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(t0 + 65_000));
    h.advance(t0 + 65_000 - 1 - h.now);
    assert_eq!(h.count(from, "FE"), 0);
    h.advance(2000);
    let fe = fe_times(&h, from);
    assert_eq!(fe.len(), 1);
    assert!(fe[0] >= t0 + 65_000);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_flapping_gate() {
    let mut h = charging();
    let from = h.sent.len();
    let start = h.now;
    for _ in 0..5 {
        h.set_installer_max(0);
        h.advance(5000);
        h.set_installer_max(32_000);
        h.advance(5000);
    }
    h.advance(start + 60_000 - h.now);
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
    h.advance(t0 + 65_000 - h.now - 1);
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
    assert!(h.sent[sb].at_ms >= t0 + 65_000);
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
        Err(Rejected::TooSoon { retry_after_s: 50 })
    );
    h.advance(40_000);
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
    assert!(fe <= 10, "{fe} $FE");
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
    for at in [20_000, 40_000] {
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
    for at in [15_000, 40_000] {
        h.advance(t0 + at - h.now);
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
    h.ch.set_installer_max(h.now, 0);
    let _lost = h.send_one().expect("FS");
    assert_eq!(h.sent[from].body, "FS");
    let t0 = h.sent[from].at_ms;
    // The gate reopens, then the controller reboots before answering the `$FS`.
    h.ch.set_installer_max(h.now, 32_000);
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

/// Review B1: a link flap does not turn Nova's own pause into an external stop. Mode Off,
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

/// Review S1: a resumed external stop whose resume a closing gate cancelled sleeps with
/// nothing of Nova's holding it: "paused externally" (a `Resume` ends it), not "paused by
/// Nova (gate)".
#[test]
fn scenario_cancelled_resume_leaves_an_external_stop() {
    let mut h = charging_local_button();
    local_stop(&mut h);
    h.advance(MIN_OFF_MS + 5000);
    h.ctl.at_events = false;
    let seen = h.ch.link().snapshot().state.unwrap().observed_at_ms;
    h.jump(seen + 14_900 - h.now);
    h.ch.command(h.now, Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.ch.command(h.now, Command::Resume).unwrap();
    h.resumes.push(h.now);
    let chunks = h.send_one().expect("SC");
    h.jump(200);
    for c in chunks {
        h.receive(&c);
    }
    h.pump();
    h.advance(120_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), EXTERNAL);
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
        assert_eq!(h.status(), EXTERNAL, "{reply:?}");
        // A new decision sends one more.
        let from = h.sent.len();
        h.command(Command::Resume).unwrap();
        assert_eq!(h.count(from, "FE"), 1, "{:?}", h.control_frames_from(from));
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
    h.advance(30_000);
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
