//! Scenarios of the `rapi-link` delta of change `m1-charge-control` (task group 1): the
//! next command chosen when the frame is taken (D3), the `$GS` re-read before a pause, the
//! start policy of run targets (D4) and the run-command level of the snapshot. Task 2.3:
//! one harness test per new fake-controller behaviour. Every emitted frame is also checked
//! by `link_support::Harness::check_invariants`.
mod link_support;

use link_support::{
    line, without_boot_notice, Cause, FakeController, FrontButton, Harness, Override,
};
use rapi::link::{
    CommandKind, FeatureOutcome, Health, LinkConfig, LinkEvent, RunCommand, RunOp, RunOutcome,
    Start, TargetKind,
};
use rapi::Feature;

fn run(current_a: u8, start: Start) -> TargetKind {
    TargetKind::Run { current_a, start }
}

fn unlock(current_a: u8) -> TargetKind {
    run(current_a, Start::Unlock)
}

fn hold(current_a: u8) -> TargetKind {
    run(current_a, Start::Hold)
}

fn wake(current_a: u8) -> TargetKind {
    run(current_a, Start::Wake)
}

fn index_of(h: &Harness, from: usize, body: &str) -> Option<usize> {
    h.sent[from..]
        .iter()
        .position(|s| s.body == body)
        .map(|i| i + from)
}

fn count(h: &Harness, from: usize, body: &str) -> usize {
    h.sent[from..].iter().filter(|s| s.body == body).count()
}

fn times(h: &Harness, from: usize, body: &str) -> Vec<u64> {
    h.sent[from..]
        .iter()
        .filter(|s| s.body == body)
        .map(|s| s.at_ms)
        .collect()
}

/// Jump the virtual clock without waking the link.
fn jump(h: &mut Harness, ms: u64) {
    h.now += ms;
    h.ctl.tick(h.now);
}

/// Split received bytes after every CR, one line per chunk (a leading LF, as after the
/// junk line that follows `$AB`, stays with the next line).
fn lines(bytes: &[u8]) -> Vec<Vec<u8>> {
    bytes
        .split_inclusive(|b| *b == b'\r')
        .map(<[u8]>::to_vec)
        .collect()
}

/// Advance until the next `$GS` has been answered; returns its time.
fn until_state_read(h: &mut Harness) -> u64 {
    let before = count(h, 0, "GS");
    h.advance_until(10_000, |h| count(h, 0, "GS") > before);
    h.now
}

fn run_command(h: &Harness) -> Option<RunCommand> {
    h.link.snapshot().run_command
}

/// The core stops refreshing and the controller is left alone until the last state
/// reading is `age_ms` old: no tick, so no poll and no timeout in between.
fn age_state_reading(h: &mut Harness, age_ms: u64) {
    h.core = None;
    let at = h.link.snapshot().state.expect("state read").observed_at_ms;
    assert!(at + age_ms >= h.now);
    jump(h, at + age_ms - h.now);
}

// ---------------------------------------------------------------- 1.1 lazy scheduling

#[test]
fn scenario_target_replaced_before_the_frame_is_taken() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    // GFCI fault: the core closes its fault gate, the link sends nothing into the fault.
    h.ctl.state = 0x06;
    h.inject(&line("AT 06 03 16 0000"));
    h.core = Some(TargetKind::Pause);
    h.advance(2000);
    let from = h.sent.len();
    assert_eq!(count(&h, 0, "FS"), 0);
    // Fault gone: the `$AT 03` is received, then the core recomputes before any frame.
    h.ctl.state = 0x03;
    h.receive(&line("AT 03 03 16 0040"));
    h.core = Some(unlock(16));
    h.set_target(unlock(16));
    h.advance(10_000);
    assert_eq!(count(&h, from, "FS"), 0, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0x03, "no relay cycle after the fault");
}

#[test]
fn scenario_decrease_set_between_two_frames() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    h.core = None;
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(2000, |h| h.ctl.pending_overrides() == 0);
    let gg = h.sent.last().unwrap().clone();
    assert_eq!(gg.body, "GG");
    // Long enough for other polls (`$GU`, `$GS`) to be due when the reply lands.
    jump(&mut h, 10_500);
    let from = h.sent.len();
    h.receive(&line(&format!("OK 16000 229999 :{:02X}", gg.seq)));
    assert_eq!(h.sent.len(), from, "no frame taken by the reply itself");
    h.core = Some(unlock(10));
    h.set_target(unlock(10));
    assert_eq!(
        h.bodies_from(from)[0],
        "SC 10 V",
        "{:?}",
        h.bodies_from(from)
    );
}

// ---------------------------------------------------------------- 1.2 state re-read

#[test]
fn scenario_stale_state_before_a_pause() {
    for (state, fs_expected) in [(0x06u8, false), (0x03, true)] {
        let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
        h.advance(3000);
        age_state_reading(&mut h, 12_000);
        h.ctl.state = state; // changed without `$AT` (lost)
        let from = h.sent.len();
        h.core = Some(TargetKind::Pause);
        h.set_target(TargetKind::Pause);
        assert_eq!(h.bodies_from(from)[0], "GS", "{:?}", h.bodies_from(from));
        h.advance(10_000);
        assert_eq!(count(&h, from, "FS") > 0, fs_expected, "state {state:#04x}");
        if fs_expected {
            assert!(index_of(&h, from, "GS") < index_of(&h, from, "FS"));
            assert_eq!(h.ctl.state, 0xFE);
        } else {
            assert_eq!(h.ctl.state, 0x06, "fault not cleared");
        }
    }
}

#[test]
fn scenario_recent_state_reading() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    age_state_reading(&mut h, 6500);
    let from = h.sent.len();
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    assert_eq!(h.bodies_from(from)[0], "FS", "{:?}", h.bodies_from(from));
}

#[test]
fn scenario_state_read_refused() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    age_state_reading(&mut h, 12_000);
    h.ctl.override_next("GS", Override::Nk(""));
    let from = h.sent.len();
    let t0 = h.now;
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    assert_eq!(h.bodies_from(from)[0], "GS");
    h.advance(999);
    assert_eq!(count(&h, from, "FS"), 0);
    assert_eq!(times(&h, from, "GS"), [t0], "no GS within 1000 ms");
    h.advance(1001);
    let gs = times(&h, from, "GS");
    assert!(gs.len() >= 2 && gs[1] >= t0 + 1000, "{gs:?}");
    let fs = index_of(&h, from, "FS").expect("pause after the accepted GS");
    assert!(index_of(&h, from + 1, "GS").unwrap() < fs);
}

#[test]
fn scenario_state_read_keeps_being_refused() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    age_state_reading(&mut h, 12_000);
    for _ in 0..3 {
        h.ctl.override_next("GS", Override::Nk(""));
    }
    let from = h.sent.len();
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance(5000);
    assert_eq!(count(&h, from, "GS"), 3);
    assert_eq!(count(&h, from, "FS"), 0);
    assert!(h.has_event(LinkEvent::Unsupported));
    assert_eq!(h.link.health(), Health::Unsupported);
}

/// Task 1.2: "Off during charge" keeps its 2000 ms bound when the pause lands just before
/// a `$GS` poll while a `$GG` is in flight and times out (worst case).
#[test]
fn pause_just_before_a_state_poll_meets_2000_ms() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    let read_at = until_state_read(&mut h);
    // The `$GG` sent in (3000, 4000] ms after the reading is unanswered: still in flight
    // when the pause lands at 4990 ms, 10 ms before the next `$GS` poll.
    h.advance(3000);
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(1000, |h| h.ctl.pending_overrides() == 0);
    h.advance(read_at + 4990 - h.now);
    assert_eq!(h.sent.last().unwrap().body, "GG");
    let from = h.sent.len();
    let t0 = h.now;
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance(3000);
    let fs = index_of(&h, from, "FS").expect("FS");
    assert!(h.sent[fs].at_ms <= t0 + 2000, "FS at {}", h.sent[fs].at_ms);
    assert_eq!(fs, from, "FS is the next frame: {:?}", h.bodies_from(from));
}

// ---------------------------------------------------------------- 1.3 start policy

#[test]
fn scenario_run_target_without_wake_leaves_a_sleeping_controller() {
    for target in [unlock(16), hold(16)] {
        let mut ctl = FakeController::charging_v9();
        ctl.state = 0xFE;
        let mut h = Harness::started(ctl, Some(target));
        h.advance(30_000);
        assert_eq!(count(&h, 0, "FE"), 0, "{target:?}");
        assert_eq!(h.ctl.state, 0xFE);
        assert!(h.bodies().contains(&"SC 16 V"), "current still applied");
    }
}

#[test]
fn scenario_controller_sleeps_by_itself_under_a_run_target() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    let from = h.sent.len();
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    h.advance(30_000);
    assert_eq!(count(&h, from, "FE"), 0);
    assert_eq!(count(&h, from, "FS"), 0);
    assert_eq!(h.ctl.state, 0xFE);
}

/// Regression (found by the `charge-control` scenario "User resumes after a sleep that Nova cannot explain"):
/// the controller was running when this generation's run target arrived, then slept by
/// itself; a later `Wake` target must send `$FE` ("while the controller sleeps"). Before
/// the fix the generation's `run_applied = Run` blocked it until the next resync.
#[test]
fn scenario_wake_resumes_a_controller_that_slept_by_itself() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    let at = h.ctl.sleep_by_itself(h.now, Cause::Button);
    h.inject(&at);
    h.advance(5000);
    let generation = h.link.snapshot().sync_generation;
    let from = h.sent.len();
    h.core = Some(wake(16));
    h.set_target(wake(16));
    h.advance(2000);
    assert_eq!(h.link.snapshot().sync_generation, generation);
    assert_eq!(count(&h, from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0x03);
    // A `$FE` refused by `$NK` is final: not retried while the controller still sleeps.
    let from = h.sent.len();
    h.ctl.override_next("FE", Override::Nk(""));
    let at = h.ctl.sleep_by_itself(h.now, Cause::Button);
    h.inject(&at);
    h.advance(30_000);
    assert_eq!(count(&h, from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_wake_target_resumes_a_paused_controller() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(
        run_command(&h).map(|r| (r.op, r.outcome)),
        Some((RunOp::Sleep, RunOutcome::Accepted))
    );
    let from = h.sent.len();
    h.core = Some(wake(16));
    h.set_target(wake(16));
    let sc = index_of(&h, from, "SC 16 V").expect("SC");
    let fe = index_of(&h, from, "FE").expect("FE");
    assert!(sc < fe, "{:?}", h.bodies_from(from));
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.advance(300);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_wake_waits_for_the_boot_lock_release() {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0xFE;
    ctl.boot_locked = true;
    let mut h = Harness::started(ctl, Some(wake(16)));
    h.advance(5000);
    assert!(h.link.snapshot().heartbeat_available);
    let sc = index_of(&h, 6, "SC 16 V").expect("SC");
    let sb = index_of(&h, 6, "SB").expect("SB");
    let fe = index_of(&h, 6, "FE").expect("FE");
    assert!(sc < sb && sb < fe, "{:?}", h.bodies());
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x03, false));
}

#[test]
fn scenario_disabled_controller_is_left_alone() {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0xFF;
    let mut h = Harness::started(ctl, Some(TargetKind::Pause));
    h.advance(10_000);
    h.core = Some(wake(16));
    h.advance(10_000);
    assert_eq!(count(&h, 0, "FS"), 0);
    assert_eq!(count(&h, 0, "FE"), 0);
    assert_eq!(h.ctl.state, 0xFF);
}

/// Controller rebooted (real boot order, boot lock on) while the core holds it.
fn held_after_reboot() -> (Harness, usize) {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(3000);
    h.core = Some(hold(16));
    let from = h.sent.len();
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(20_000);
    (h, from)
}

#[test]
fn scenario_held_run_target_keeps_the_lock() {
    let (h, from) = held_after_reboot();
    assert!(h.has_event(LinkEvent::Synced { generation: 2 }));
    assert_eq!(h.link.snapshot().state.unwrap().value, 0x00);
    let synced = h
        .event_index(LinkEvent::Synced { generation: 2 })
        .map(|i| h.events[i].sent_before)
        .unwrap();
    assert!(index_of(&h, synced, "SC 16 V").is_some());
    assert_eq!(count(&h, from, "SB"), 0);
    assert_eq!(count(&h, from, "FE"), 0);
    assert!(h.ctl.boot_locked);
    assert_eq!(h.ctl.state, 0x00);
}

#[test]
fn scenario_hold_lifted() {
    let (mut h, _) = held_after_reboot();
    let from = h.sent.len();
    h.core = Some(wake(16));
    h.advance(2000);
    assert_eq!(count(&h, from, "SB"), 1, "{:?}", h.bodies_from(from));
    assert!(!h.ctl.boot_locked);
    assert_eq!(h.ctl.state, 0x03);
}

// ---------------------------------------------------------------- 1.4 run command

#[test]
fn scenario_trailing_state_report_after_the_pause_is_sent() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.late_at = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(3000);
    h.core = None;
    // `$SC 10 V` changes the capacity: its trailing `$AT 03` is still on the wire when
    // `$FS` leaves.
    h.set_target_only(unlock(10));
    assert!(h.step());
    assert_eq!(h.sent.last().unwrap().body, "SC 10 V");
    h.set_target_only(TargetKind::Pause);
    let chunks = h.send_one().expect("FS");
    assert_eq!(h.sent.last().unwrap().body, "FS");
    assert!(chunks[0].starts_with(b"$AT 03"), "{chunks:?}");
    assert_eq!(
        run_command(&h).map(|r| r.outcome),
        Some(RunOutcome::Pending)
    );
    h.receive(&chunks[0]);
    let rc = run_command(&h).expect("FS recorded");
    assert_eq!(rc.outcome, RunOutcome::Pending);
    assert!(
        !rc.active_after_outcome,
        "received while pending: not counted"
    );
    for chunk in &chunks[1..] {
        h.receive(chunk);
    }
    let rc = run_command(&h).expect("FS recorded");
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Accepted));
    assert!(!rc.active_after_outcome, "the trailing $AT 03 predates FS");
    // The `$AT FE` of `$FS` arrives with the next answer (the next poll).
    h.advance(1500);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0xFE);
    let rc = run_command(&h).unwrap();
    assert_eq!(rc.outcome, RunOutcome::Accepted);
    assert!(!rc.active_after_outcome);
}

#[test]
fn scenario_state_report_before_the_reply() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.at_before_reply = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(3000);
    h.core = None;
    h.set_target_only(TargetKind::Pause);
    let chunks = h.send_one().expect("FS");
    assert_eq!(h.sent.last().unwrap().body, "FS");
    assert_eq!(chunks.len(), 2, "{chunks:?}");
    h.receive(&chunks[0]);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0xFE);
    let rc = run_command(&h).unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Pending));
    h.receive(&chunks[1]);
    assert_eq!(
        run_command(&h).map(|r| r.outcome),
        Some(RunOutcome::Accepted)
    );
}

#[test]
fn scenario_boot_state_report_clears_the_run_command() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(
        run_command(&h).map(|r| r.outcome),
        Some(RunOutcome::Accepted)
    );
    let boot = h.ctl.boot(h.now, true);
    let parts = lines(&boot);
    assert!(parts[0].starts_with(b"$AT 00") && parts[1].starts_with(b"$AT fe"));
    assert!(parts[2].starts_with(b"$AB"));
    h.receive(&parts[0]);
    assert_eq!(run_command(&h), None, "cleared at $AT 00");
    h.receive(&parts[1]);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0xFE);
    assert_eq!(run_command(&h), None, "no FS when 0xFE is observed");
    for part in &parts[2..] {
        h.receive(part);
    }
    assert_eq!(run_command(&h), None);
    h.pump();
    // The re-send after `$AB` is the first run command of the new boot.
    assert_eq!(
        run_command(&h).map(|r| r.op),
        Some(RunOp::Sleep),
        "{:?}",
        h.bodies()
    );
}

#[test]
fn scenario_controller_reboot_clears_the_run_command() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert!(run_command(&h).is_some());
    let ab = h.ctl.reboot(h.now, 0x03);
    h.receive(&ab);
    assert_eq!(run_command(&h), None);
    // Until the next `$FS`/`$FE`: here the post-`$AB` re-send of the pause target.
    let at_ab = h.sent.len();
    h.pump();
    assert_eq!(h.sent[at_ab].body, "FS");
    let rc = run_command(&h).unwrap();
    assert_eq!(rc.sent_at_ms, h.sent[at_ab].at_ms);
    // Lost reboot (no `$AB`): also cleared.
    h.advance(3000);
    assert!(run_command(&h).is_some());
    let _lost = h.ctl.reboot(h.now, 0x03);
    h.advance(1500);
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
    assert!(run_command(&h).is_none_or(|r| r.sent_at_ms > h.sent[at_ab].at_ms));
}

#[test]
fn scenario_resume_refused() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    h.ctl.override_next("FE", Override::Nk(""));
    let from = h.sent.len();
    h.core = Some(wake(16));
    h.advance(5000);
    assert_eq!(count(&h, from, "FE"), 1, "final, not retried");
    let rc = run_command(&h).unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Enable, RunOutcome::Refused));
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_pause_reply_lost() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    until_state_read(&mut h);
    h.ctl.mute = true;
    let from = h.sent.len();
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    assert_eq!(h.bodies_from(from)[..3], ["FS", "FS", "FS"]);
    let rc = run_command(&h).unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Sleep, RunOutcome::Unconfirmed));
    assert!(!rc.active_after_outcome);
    // A state received after the last failed attempt counts.
    h.ctl.mute = false;
    h.inject(&line("AT 03 03 16 0040"));
    assert!(run_command(&h).unwrap().active_after_outcome);
}

#[test]
fn active_state_after_the_reply_is_recorded() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert!(!run_command(&h).unwrap().active_after_outcome);
    // Local resume: active state after the accepted `$FS` (before the link re-pauses).
    let at = h.ctl.press_button(h.now, false);
    h.receive(&at);
    assert!(run_command(&h).unwrap().active_after_outcome);
    h.pump();
    assert_eq!(h.sent.last().unwrap().body, "FS", "re-paused");
    assert!(!run_command(&h).unwrap().active_after_outcome);
}

/// Task 6.7: a 0x00 read after the outcome (a press wakes a boot-locked controller into
/// 0x00) is not active, but it shows the controller left the sleep of the `$FS`.
#[test]
fn boot_state_after_the_reply_is_recorded_as_not_asleep() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    let rc = run_command(&h).unwrap();
    assert!(!rc.active_after_outcome && !rc.not_asleep_after_outcome);
    h.advance(6000);
    assert_eq!(h.link.snapshot().state.map(|o| o.value), Some(0xFE));
    assert!(!run_command(&h).unwrap().not_asleep_after_outcome);
    // Read by `$GS` (an `$AT 00` is a boot marker and clears the run command).
    h.ctl.state = 0x00;
    h.advance_until(6000, |h| {
        h.link.snapshot().state.map(|o| o.value) == Some(0x00)
    });
    let rc = run_command(&h).unwrap();
    assert!(!rc.active_after_outcome);
    assert!(rc.not_asleep_after_outcome);
    // Not asleep under a pause: read again after the retry spacing, then `$FS`.
    let from = h.sent.len();
    h.advance(1500);
    let bodies: Vec<&str> = h.sent[from..]
        .iter()
        .map(|s| s.body.as_str())
        .filter(|b| matches!(*b, "GS" | "FS"))
        .collect();
    assert_eq!(bodies, ["GS", "FS"]);
    assert_eq!(h.ctl.state, 0xFE);
}

/// Why `enable_spent` may keep `active_after_outcome` (design D4, task 6.7, safety review
/// item 4): a `$FE` answered while the controller sleeps under its boot lock (a reboot
/// Nova did not see) never meets a 0x00 reading of the same boot. The `$GS` that reads
/// the 0x00 also shows the lock after it was seen released, which is a detected reboot:
/// the run command is cleared before any later sleep, and the re-armed wake target releases
/// the lock first. A single `$FE` is sent.
#[test]
fn enable_answered_under_the_boot_lock_meets_no_0x00_reading_of_the_same_boot() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE);
    let voltage_mv = h.ctl.voltage_mv;
    let _unseen = h.ctl.boot(h.now, true);
    // As if Nova's voltage were the controller's default: `$GG` does not show the reboot.
    h.ctl.voltage_mv = voltage_mv;
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, true));
    let from = h.sent.len();
    h.core = Some(wake(16));
    h.set_target(wake(16));
    assert_eq!(count(&h, from, "FE"), 1);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    let rc = run_command(&h).unwrap();
    assert_eq!((rc.op, rc.outcome), (RunOp::Enable, RunOutcome::Accepted));
    until_state_read(&mut h);
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
    assert_eq!(run_command(&h), None, "{:?}", h.bodies_from(from));
    h.advance(60_000);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x03, false));
    assert_eq!(count(&h, from, "FE"), 1, "{:?}", h.bodies_from(from));
}

// ---------------------------------------------------------------- 2.3 fake controller

#[test]
fn fake_reports_state_after_the_reply() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(3000);
    h.core = None;
    h.set_target_only(TargetKind::Pause);
    let chunks = h.send_one().unwrap();
    assert_eq!(chunks.len(), 1);
    let text = String::from_utf8(chunks[0].clone()).unwrap();
    let ok = text.find("$OK").unwrap();
    let at = text.find("$AT fe").unwrap();
    assert!(ok < at, "{text:?}");
    // Nothing changed: no `$AT` after a poll.
    h.receive(&chunks[0]);
    h.set_target_only(TargetKind::Pause);
    while let Some(chunks) = h.send_one() {
        assert!(chunks.iter().all(|c| !c.starts_with(b"$AT")), "{chunks:?}");
        for c in chunks {
            h.receive(&c);
        }
        if h.sent.len() > 40 {
            break;
        }
    }
}

#[test]
fn fake_delivers_a_trailing_state_report_late() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.late_at = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(3000);
    h.core = None;
    h.set_target_only(unlock(10));
    let first = h.send_one().unwrap();
    assert!(first.iter().all(|c| !c.starts_with(b"$AT")), "{first:?}");
    for c in first {
        h.receive(&c);
    }
    jump(&mut h, 1000);
    let next = h.send_one().expect("a poll");
    assert!(next[0].starts_with(b"$AT 03 03 10"), "{next:?}");
    assert!(next[1].starts_with(b"$OK"), "{next:?}");
}

#[test]
fn fake_reports_state_before_the_reply_in_a_separate_chunk() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.at_before_reply = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(3000);
    h.core = None;
    h.set_target_only(unlock(10));
    let chunks = h.send_one().unwrap();
    assert_eq!(chunks.len(), 2);
    assert!(chunks[0].starts_with(b"$AT") && chunks[1].starts_with(b"$OK"));
}

#[test]
fn fake_boots_in_the_real_order() {
    let mut ctl = FakeController::charging_v9();
    // Asleep under the delay timer.
    let parts = lines(&ctl.boot(1000, true));
    let heads: Vec<&[u8]> = parts.iter().map(|p| &p[..6.min(p.len())]).collect();
    assert_eq!(heads[..3], [&b"$AT 00"[..], b"$AT fe", b"$AB 00"]);
    assert_eq!((ctl.state, ctl.boot_locked), (0xFE, true));
    assert_eq!(ctl.sleep_cause(), Some(Cause::DelayTimer));
    // Awake with the boot lock: state 0x00 until `$SB`.
    let parts = lines(&ctl.boot(2000, false));
    assert!(parts[0].starts_with(b"$AT 00") && parts[1].starts_with(b"$AB"));
    assert_eq!(ctl.state, 0x00);
    // Awake without the boot lock: the pilot state is reported after `$AB`.
    ctl.boot_lock_enabled = false;
    let parts = lines(&ctl.boot(3000, false));
    let last = String::from_utf8(parts.last().unwrap().clone()).unwrap();
    assert!(last.trim_start().starts_with("$AT 03"), "{parts:?}");
}

#[test]
fn fake_reboots_into_state_0x00_with_the_boot_lock() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(5000);
    // An unlock run target releases the lock; the controller then starts.
    assert!(h.bodies().contains(&"SB"));
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x03, false));
    let causes: Vec<Cause> = h.ctl.transitions.iter().map(|t| t.cause).collect();
    assert_eq!(causes, [Cause::Boot, Cause::Nova]);
}

#[test]
fn fake_reboot_during_the_wake_delay_cancels_the_wake() {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0xFE;
    let covered = "$FE :01";
    let frame = format!("{covered}^{:02X}\r", rapi::checksum(covered.as_bytes()));
    ctl.on_frame(1000, frame.as_bytes());
    assert_eq!(ctl.state, 0x00);
    // Reset within `Enable()`'s 250 ms: the boot-locked controller stays in 0x00.
    let _lost = ctl.boot(1100, false);
    ctl.tick(1350);
    ctl.tick(5000);
    assert_eq!((ctl.state, ctl.boot_locked), (0x00, true));
    assert_eq!(ctl.next_event_ms(), None);
}

/// A charging controller with this button, after `$FF B 0`, and the outcome of that request.
fn after_the_takeover(button: FrontButton) -> (Harness, FeatureOutcome) {
    let mut ctl = FakeController::charging_v9();
    ctl.button = button;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(2000);
    let from = h.sent.len();
    h.request_feature(Feature::ButtonEnable, false).unwrap();
    h.advance(2000);
    let writes = if button == FrontButton::Kept { 3 } else { 2 };
    assert_eq!(count(&h, from, "FF B 0"), writes, "{button:?}");
    let outcome = h.events.iter().find_map(|e| match e.event {
        LinkEvent::FeatureDone { outcome, .. } => Some(outcome),
        _ => None,
    });
    let outcome = outcome.expect("one outcome");
    (h, outcome)
}

#[test]
fn fake_without_a_button_refuses_the_button_feature_and_ignores_presses() {
    let (mut h, outcome) = after_the_takeover(FrontButton::Absent);
    assert_eq!(outcome, FeatureOutcome::WriteRefused);
    for long_press in [false, true] {
        assert!(h.ctl.press_button(h.now, long_press).is_empty());
        assert_eq!(h.ctl.state, 0x03);
    }
}

#[test]
fn fake_with_a_local_button_sleeps_on_a_press() {
    for (button, expected) in [
        (FrontButton::Old, FeatureOutcome::WriteRefused),
        (FrontButton::Kept, FeatureOutcome::NotFollowed),
    ] {
        let (mut h, outcome) = after_the_takeover(button);
        assert_eq!(outcome, expected, "{button:?}");
        let at = h.ctl.press_button(h.now, false);
        h.inject(&at);
        assert_eq!(h.ctl.sleep_cause(), Some(Cause::Button), "{button:?}");
    }
}

#[test]
fn fake_button_enabled_and_disabled() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(2000);
    // Enabled: local toggle, reported by `$AT`.
    let at = h.ctl.press_button(h.now, false);
    assert!(at.starts_with(b"$AT fe"));
    h.inject(&at);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Button));
    let at = h.ctl.press_button(h.now, false);
    h.inject(&at);
    assert_eq!(h.ctl.state, 0x03);
    assert!(
        h.ctl.press_button(h.now, true).is_empty(),
        "long press: menu"
    );
    // Disabled by Nova (`$FF B 0`): presses arrive as `$AN`, nothing changes locally.
    h.request_feature(Feature::ButtonEnable, false).unwrap();
    h.advance(2000);
    assert_eq!(h.ctl.ge_flags & 0x8000, 0x8000);
    for long_press in [false, true] {
        let an = h.ctl.press_button(h.now, long_press);
        h.inject(&an);
        assert!(h.has_event(LinkEvent::Button { long_press }));
    }
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn fake_sleeps_and_wakes_by_itself() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(2000);
    let at = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&at);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0xFE);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Own));
    let at = h.ctl.wake_by_itself(h.now);
    h.inject(&at);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0x03);
    assert_eq!(h.ctl.sleep_cause(), None);
}

#[test]
fn fake_fault_entry_and_recovery() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(2000);
    let at = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&at);
    assert!(
        h.has_event(LinkEvent::Fault(rapi::link::Fault::ControllerState {
            state: 0x06
        }))
    );
    let at = h.ctl.recover(h.now);
    h.inject(&at);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0x03);
    let causes: Vec<(u8, Cause)> = h.ctl.transitions.iter().map(|t| (t.to, t.cause)).collect();
    assert_eq!(causes, [(0x06, Cause::Own), (0x03, Cause::Own)]);
}

#[test]
fn fake_records_who_caused_each_sleep() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = Harness::started(ctl, Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::Nova));
    let boot = h.ctl.boot(h.now, true);
    h.inject(&boot);
    // The post-`$AB` `$FS` re-send finds it asleep already: still the delay timer's sleep.
    assert_eq!(h.ctl.sleep_cause(), Some(Cause::DelayTimer));
    let into_sleep: Vec<Cause> = h
        .ctl
        .transitions
        .iter()
        .filter(|t| t.to == 0xFE)
        .map(|t| t.cause)
        .collect();
    assert_eq!(into_sleep, [Cause::Nova, Cause::DelayTimer]);
}

/// `$FE` to a sleeping boot-locked controller: `Enable()` leaves it in 0x00 with its relay
/// open, because `Update()` does not run before `$SB` (v9 `rapi_proc.cpp` l.309); unlocked,
/// it wakes into its pilot state (task 6.7, safety review item 3).
#[test]
fn fake_enable_leaves_a_boot_locked_controller_in_0x00() {
    let mut ctl = FakeController::charging_v9();
    let _ = ctl.boot(1000, true);
    assert_eq!((ctl.state, ctl.boot_locked), (0xFE, true));
    let reply = ctl.on_frame(2000, &line("FE :01"));
    assert!(reply.starts_with(b"$OK"), "{reply:?}");
    assert_eq!((ctl.state, ctl.boot_locked), (0x00, true));
    let _ = ctl.on_frame(3000, &line("SB :02"));
    assert_eq!((ctl.state, ctl.boot_locked), (0x03, false));
    // Unlocked: `$FE` wakes it into its pilot state.
    let _ = ctl.sleep_by_itself(4000, Cause::Own);
    let _ = ctl.on_frame(5000, &line("FE :03"));
    assert_eq!(ctl.state, 0x00, "`Enable()` sets the unknown state first");
    ctl.tick(5249);
    assert_eq!(ctl.state, 0x00);
    ctl.tick(5250);
    assert_eq!(ctl.state, 0x03, "250 ms later `Update()` reads the pilot");
    let woken_by_nova: Vec<(u8, u8)> = ctl
        .transitions
        .iter()
        .filter(|t| t.cause == Cause::Nova)
        .map(|t| (t.from, t.to))
        .collect();
    assert_eq!(
        woken_by_nova,
        [(0xFE, 0x00), (0x00, 0x03), (0xFE, 0x00), (0x00, 0x03)]
    );
}

#[test]
fn config_threshold_follows_the_poll_period() {
    // The re-read threshold is `status_ms + reply_timeout_ms`, not a constant.
    let cfg = LinkConfig {
        polls: rapi::link::PollPeriods {
            status_ms: 20_000,
            ..Default::default()
        },
        ..LinkConfig::default()
    };
    let mut h = Harness::new(cfg, FakeController::charging_v9());
    h.core = Some(unlock(16));
    h.start();
    h.advance(3000);
    age_state_reading(&mut h, 12_000);
    let from = h.sent.len();
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    assert_eq!(h.bodies_from(from)[0], "FS");
}

/// Regression (found by the task 1.5 proptest): the controller reboots unseen (`$AB` lost)
/// and boots asleep with the boot lock. The trailing `$AT` of the next `$SC` shows the
/// lock again, but `$SB` was accepted earlier in this generation: `$FE` must still wait
/// (it could bypass the lock), until the resync and a new `$SB`.
#[test]
fn fe_waits_after_a_relock_seen_in_the_same_generation() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_locked = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    h.advance(1_000);
    assert!(h.bodies().contains(&"SB"));
    h.ctl.at_events = true;
    h.core = Some(TargetKind::Pause);
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE);
    let _lost = h.ctl.boot(h.now, true);
    let from = h.sent.len();
    h.core = None;
    h.set_target(wake(6));
    assert!(h.link.snapshot().vflags.unwrap().value & 0x4000 != 0);
    assert_eq!(count(&h, from, "FE"), 0, "{:?}", h.bodies_from(from));
    // The next `$GS` poll detects the lost reboot; after the resync, `$SB` then `$FE`.
    h.core = Some(wake(6));
    h.advance(10_000);
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
    let sb = index_of(&h, from, "SB").expect("SB after the resync");
    let fe = index_of(&h, from, "FE").expect("FE after SB");
    assert!(sb < fe, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0x03);
}

/// Spec "Pause only on a current state reading": a failed (timed-out) `$GS` is retried at
/// most once per 1000 ms after the failure, and no `$FS` goes out meanwhile.
#[test]
fn failed_state_read_is_retried_after_1000_ms() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.advance(3000);
    age_state_reading(&mut h, 12_000);
    h.ctl.override_next("GS", Override::Mute);
    let from = h.sent.len();
    let t0 = h.now;
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance(4000);
    let gs = times(&h, from, "GS");
    assert!(gs.len() >= 2, "{:?}", h.bodies_from(from));
    assert_eq!(gs[0], t0);
    assert!(gs[1] >= t0 + 2000 + 1000, "{gs:?}");
    let fs = index_of(&h, from, "FS").expect("pause after the retried GS");
    assert!(h.sent[fs].at_ms >= gs[1]);
}

/// State 0x00 is the boot state: a pause of the previous boot does not carry over, so a
/// wake target sends no `$FE` to it (here a reboot whose `$AB` was lost, boot lock off).
#[test]
fn no_fe_in_the_boot_state() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE);
    let boot = h.ctl.boot(h.now, false);
    // Only the `$AT 00` boot marker arrives.
    h.receive(&lines(&boot)[0]);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0x00);
    let from = h.sent.len();
    h.core = None;
    h.set_target(wake(16));
    assert_eq!(count(&h, from, "FE"), 0, "{:?}", h.bodies_from(from));
}

// ------------------------------------------- review fixes (change `m1-charge-control`)

/// Paused by `$FS`, then a wake target whose `$FE` gets `$OK` but leaves the controller
/// asleep: one `$FE` per resume decision, not one per `$GS` poll (review S2).
#[test]
fn scenario_resume_accepted_but_controller_still_asleep() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    h.ctl.override_next("FE", Override::Ok(""));
    h.core = Some(wake(16));
    h.set_target(wake(16));
    h.advance(60_000);
    assert_eq!(count(&h, from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE);
    // A new decision (a target not marked wake, then wake again) re-arms one `$FE`.
    h.core = Some(unlock(16));
    h.advance(2000);
    h.core = Some(wake(16));
    h.advance(5000);
    assert_eq!(count(&h, from, "FE"), 2, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0x03);
}

/// A `$FE` refused by `$NK` is not re-sent by the resync of a link flap (review S3: the
/// guard covers every branch of the wake path).
#[test]
fn scenario_refused_resume_not_repeated_after_a_resync() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    let from = h.sent.len();
    h.ctl.override_next("FE", Override::Nk(""));
    h.core = Some(wake(16));
    h.set_target(wake(16));
    h.advance(5000);
    assert_eq!(count(&h, from, "FE"), 1);
    let generation = h.link.snapshot().sync_generation;
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.link.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.link.health() == Health::Up);
    assert!(h.link.snapshot().sync_generation > generation);
    h.advance(30_000);
    assert_eq!(count(&h, from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(
        run_command(&h).map(|r| (r.op, r.outcome)),
        Some((RunOp::Enable, RunOutcome::Refused))
    );
}

/// Spec "Reboot during a link cut": the boot lock was seen released, the controller
/// reboots unseen while the line is cut (boot lock on, delay timer asleep), and the
/// resync `$GS` shows the lock again: a lost reboot, which clears the run command.
#[test]
fn scenario_reboot_during_a_link_cut() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert!(run_command(&h).is_some());
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.link.health() == Health::Down);
    let _lost = h.ctl.boot(h.now, true);
    h.ctl.mute = false;
    let events = h.events.len();
    h.advance_until(30_000, |h| h.link.health() == Health::Up);
    assert!(
        h.events[events..]
            .iter()
            .any(|e| e.event == LinkEvent::ControllerRebooted { lost_notice: true }),
        "{:?} {:?}",
        h.events[events..]
            .iter()
            .map(|e| e.event)
            .collect::<Vec<_>>(),
        h.bodies_from(h.sent.len() - 20)
    );
    assert!(
        run_command(&h).is_none_or(|rc| rc.sent_at_ms >= h.events[events].at_ms),
        "the run command of the previous boot is cleared: {:?} {:?}",
        run_command(&h),
        h.events[events..]
            .iter()
            .map(|e| (e.at_ms, e.event))
            .collect::<Vec<_>>()
    );

    // Without a reboot, a cut keeps the run command and reports no reboot.
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    let rc = run_command(&h);
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.link.health() == Health::Down);
    h.ctl.mute = false;
    let events = h.events.len();
    h.advance_until(30_000, |h| h.link.health() == Health::Up);
    assert!(!h.events[events..]
        .iter()
        .any(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. })));
    assert_eq!(run_command(&h).map(|r| r.op), rc.map(|r| r.op));
}

/// Regression (`charger_invariants` seed 61026e16): the boot lock was seen released,
/// Nova's `$FS` is lost on a cut line, the controller reboots unseen into its boot lock
/// and a press sleeps it. Its `$AT FE`, received while the link is down, shows the lock
/// again: the reboot ended the boot of that `$FS`, so the run command is cleared at once
/// (the core must not attribute this sleep to the lost `$FS`), and the resync reports
/// the reboot once.
#[test]
fn at_showing_the_boot_lock_again_ends_the_run_command_of_the_previous_boot() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = Harness::started(ctl, Some(unlock(16)));
    assert_eq!(h.ctl.state, 0x03);
    h.ctl.mute = true;
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance_until(20_000, |h| h.link.health() == Health::Down);
    assert_eq!(
        run_command(&h).map(|r| (r.op, r.outcome)),
        Some((RunOp::Sleep, RunOutcome::Unconfirmed))
    );
    let _lost = h.ctl.boot(h.now, false);
    h.ctl.mute = false;
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0xFE);
    h.receive(&at);
    assert_eq!(h.link.snapshot().state.map(|o| o.value), Some(0xFE));
    assert!(run_command(&h).is_none(), "{:?}", run_command(&h));
    let events = h.events.len();
    let from = h.sent.len();
    h.advance_until(30_000, |h| h.link.health() == Health::Up);
    let reboots = h.events[events..]
        .iter()
        .filter(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. }))
        .count();
    assert_eq!(reboots, 1, "{:?}", h.bodies_from(from));
    assert_eq!(count(&h, from, "SB"), 0, "{:?}", h.bodies_from(from));
}

/// Spec "Reboot during a link cut", scenario "Boot lock shown again by an `$AT`", synced
/// case (safety review of the relock rule): Nova's `$FS` was accepted, the controller
/// reboots unseen into its boot lock and its delay timer's `$AT FE` shows the lock again
/// while the link is synced. The run target would release the lock, but no `$SB` is sent
/// before the next `$GS` reports the reboot, once; the run command of the previous boot is
/// cleared at once.
#[test]
fn scenario_boot_lock_shown_again_by_an_at_while_synced() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(unlock(16)));
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(
        run_command(&h).map(|r| (r.op, r.outcome)),
        Some((RunOp::Sleep, RunOutcome::Accepted))
    );
    h.core = Some(unlock(16));
    h.set_target(unlock(16));
    h.advance(1000);
    assert_eq!(h.link.health(), Health::Up);
    let _lost = h.ctl.boot(h.now, false);
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    let (from, events) = (h.sent.len(), h.events.len());
    h.inject(&at);
    assert!(h.link.snapshot().vflags.unwrap().value & 0x4000 != 0);
    assert!(run_command(&h).is_none(), "{:?}", run_command(&h));
    h.advance_until(10_000, |h| {
        h.events[events..]
            .iter()
            .any(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. }))
    });
    let gs = index_of(&h, from, "GS").expect("the next `$GS`");
    assert_eq!(
        count(&h, from, "SB") - count(&h, gs, "SB"),
        0,
        "{:?}",
        h.bodies_from(from)
    );
    h.advance(10_000);
    let reboots: Vec<_> = h.events[events..]
        .iter()
        .filter(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. }))
        .map(|e| (e.at_ms, e.event))
        .collect();
    assert_eq!(reboots.len(), 1, "{reboots:?}");
    assert_eq!(
        reboots[0].1,
        LinkEvent::ControllerRebooted { lost_notice: true }
    );
    assert!(reboots[0].0 >= h.sent[gs].at_ms);
}

// ------------------------------------- safety review: `$SB` during the controller's POST

/// The controller reboots: `Init()` forces `$AT 00` with the boot-lock flag, runs its POST
/// for `post_ms` without reading its serial port, then sends `$AB` (dropped if
/// `notice_lost`) and runs the frames it buffered meanwhile. Returns the index in `sent`
/// and in `events` at the end of the POST.
fn reboot_with_post(h: &mut Harness, post_ms: u64, notice_lost: bool) -> (usize, usize) {
    let report = h.ctl.begin_boot(h.now);
    h.inject(&report);
    h.advance(post_ms);
    let ends = (h.sent.len(), h.events.len());
    let rest = h.ctl.finish_boot(h.now, false);
    if notice_lost {
        h.inject(&without_boot_notice(&rest));
    } else {
        h.inject(&rest);
    }
    ends
}

/// Safety review finding: Nova synced while the controller was already unlocked, so no
/// `$SB` was accepted in this generation. The controller then reboots from state A (no
/// minimum off time, start policy Unlock). A `$SB` sent after its `$AT 00` waits in its
/// serial buffer during the POST and runs in the boot-lock loop right after `$AB`, before
/// Nova's re-send and resync (`m1-rapi-link-and-constraints` D8): the controller would be
/// released at its EEPROM current. `$SB` waits for the reboot to be handled (`$AB`, or a
/// lost one detected) and for the resync, then comes after `$SC`, also when the POST
/// outlasts the failures that take the link down.
#[test]
fn scenario_no_boot_lock_release_during_the_controller_post() {
    for (post_ms, notice_lost) in [(1500, false), (1500, true), (8000, false), (8000, true)] {
        let case = format!("POST {post_ms} ms, notice lost {notice_lost}");
        let mut ctl = FakeController::idle_v9();
        ctl.at_events = true;
        // The `$AT 00` capacity (EEPROM maximum) does not exceed the target: no `$SC`
        // correction is due ahead of `$SB`.
        let mut h = Harness::started(ctl, Some(unlock(32)));
        h.advance(3000);
        assert!(!h.ctl.boot_locked);
        let from = h.sent.len();
        let (post_end, post_events) = reboot_with_post(&mut h, post_ms, notice_lost);
        let during_post = &h.bodies()[from..post_end];
        assert!(
            !during_post.contains(&"SB"),
            "{case}: SB during the POST: {during_post:?}"
        );
        h.advance(20_000);
        let rebooted = h.events[post_events..]
            .iter()
            .position(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. }))
            .unwrap_or_else(|| panic!("{case}: reboot not handled"))
            + post_events;
        let synced = h.events[rebooted..]
            .iter()
            .find(|e| matches!(e.event, LinkEvent::Synced { .. }))
            .unwrap_or_else(|| panic!("{case}: no resync"))
            .sent_before;
        let sb = index_of(&h, post_end, "SB").unwrap_or_else(|| panic!("{case}: no SB"));
        let sc = index_of(&h, synced, "SC 32 V");
        assert!(
            sb >= synced && sc.is_some_and(|sc| sc < sb),
            "{case}: {:?}",
            h.bodies_from(post_end)
        );
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x01, false), "{case}");
    }
}

/// The way out when the `$AB` of that reboot is lost and nothing else shows it: the lock
/// was never seen released (held run target) and the voltmeter build skips the `$SV`
/// check. A `$GS` answered after the `$AT 00` was answered after the POST, so after an
/// `$AB` the link did not receive: a lost reboot, after which `$SB` follows the resync.
#[test]
fn scenario_boot_notice_lost_after_a_boot_report() {
    let mut ctl = FakeController::idle_v9();
    ctl.voltmeter = true;
    ctl.boot_locked = true;
    ctl.state = 0x00;
    let mut h = Harness::started(ctl, Some(hold(32)));
    h.advance(3000);
    let (post_end, post_events) = reboot_with_post(&mut h, 1500, true);
    h.core = Some(unlock(32));
    h.advance(20_000);
    let rebooted = h
        .event_index(LinkEvent::ControllerRebooted { lost_notice: true })
        .filter(|&i| i >= post_events)
        .expect("lost reboot detected");
    let synced = h.events[rebooted..]
        .iter()
        .find(|e| matches!(e.event, LinkEvent::Synced { .. }))
        .expect("resync")
        .sent_before;
    let sb = index_of(&h, post_end, "SB").expect("SB");
    assert!(sb >= synced, "{:?}", h.bodies_from(post_end));
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x01, false));
}

/// Safety review hardening: the controller opens its serial port about 1.5 s before its
/// `$AT 00` and buffers what it receives until `$AB`. Locked controller, `$SC` answered,
/// then it browns out: the first `$SB` is lost and the controller restarts. A retry after
/// the 2000 ms reply timeout would land unseen before the `$AT 00` and run right after
/// `$AB`. After a failed `$SB` the link reads `$GS` first, which the rebooting controller
/// answers only after its `$AT 00`: `$SB` then waits for the reboot handling and resync.
#[test]
fn scenario_unanswered_boot_lock_release() {
    for notice_lost in [false, true] {
        let mut ctl = FakeController::idle_v9();
        ctl.boot_locked = true;
        ctl.state = 0x00;
        ctl.override_next("SB", Override::Mute);
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = Some(unlock(32));
        h.start();
        let first = index_of(&h, 0, "SB").expect("first SB");
        assert_eq!(h.sent.len(), first + 1, "{:?}", h.bodies());
        // Brown-out: the controller restarts and its serial port opens.
        h.ctl.power_on(h.now);
        h.advance(2500);
        let report = h.ctl.boot_report();
        h.inject(&report);
        h.advance(1500);
        let post_end = h.sent.len();
        assert_eq!(count(&h, first + 1, "SB"), 0, "{:?}", h.bodies_from(first));
        let rest = h.ctl.finish_boot(h.now, false);
        if notice_lost {
            h.inject(&without_boot_notice(&rest));
        } else {
            h.inject(&rest);
        }
        h.advance(20_000);
        let synced = h
            .events
            .iter()
            .filter(|e| matches!(e.event, LinkEvent::Synced { .. }))
            .map(|e| e.sent_before)
            .find(|&i| i > post_end)
            .expect("resync after the reboot");
        let sb = index_of(&h, first + 1, "SB").expect("SB after the resync");
        let sc = index_of(&h, synced, "SC 32 V").expect("post-sync SC");
        assert!(sb >= synced && sc < sb, "{:?}", h.bodies_from(first));
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x01, false));
    }
}

/// Follow-up review of the `$GS` before a `$SB` retry: that `$GS` is answered and resets
/// the consecutive-failure count, so a `$SB` that is never answered (bare `$NK` at once,
/// or no reply) was retried with no end. Unanswered `$SB` attempts are counted on their
/// own: after `failures_for_down` of them the link goes down, as before the `$GS` rule,
/// and probes every 5000 ms.
#[test]
fn scenario_boot_lock_release_never_answered() {
    for answer in [Override::BareNak, Override::Mute] {
        let case = format!("{answer:?}");
        let mut ctl = FakeController::idle_v9();
        ctl.boot_locked = true;
        ctl.state = 0x00;
        for _ in 0..100 {
            ctl.override_next("SB", answer.clone());
        }
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = Some(unlock(32));
        h.start();
        h.advance(30_000);
        let failures = usize::from(LinkConfig::default().failures_for_down);
        let down = h
            .events
            .iter()
            .find(|e| e.event == LinkEvent::Down)
            .unwrap_or_else(|| panic!("{case}: link not down: {:?}", h.bodies()));
        assert_eq!(
            count(&h, 0, "SB") - count(&h, down.sent_before, "SB"),
            failures,
            "{case}: {:?}",
            h.bodies()
        );
        assert!(
            h.events.iter().any(|e| matches!(
                e.event,
                LinkEvent::CommandFailed {
                    command: CommandKind::ClearBootLock,
                    ..
                }
            )),
            "{case}"
        );
        // Bounded: each down period is followed by a 5000 ms probe and one resync.
        assert!(h.sent.len() < 200, "{case}: {} frames", h.sent.len());
        assert!(h.ctl.boot_locked, "{case}");
    }
}

/// The same for `$FE`: the `$SC` answered before each one resets the consecutive-failure count
/// (safety review of `m2-session-limits` 1.13).
#[test]
fn scenario_wake_never_answered() {
    for answer in [Override::BareNak, Override::Mute] {
        let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
        h.advance(3000);
        for _ in 0..100 {
            h.ctl.override_next("FE", answer.clone());
        }
        let from = h.sent.len();
        h.core = Some(wake(16));
        h.set_target(wake(16));
        h.advance_until(30_000, |h| h.has_event(LinkEvent::Down));
        let wakes = usize::from(LinkConfig::default().failures_for_down);
        assert_eq!(count(&h, from, "FE"), wakes, "{:?}", h.bodies_from(from));
        assert!(h.events.iter().any(|e| matches!(
            e.event,
            LinkEvent::CommandFailed {
                command: CommandKind::Enable,
                ..
            }
        )));
        assert_eq!(h.ctl.state, 0xFE, "{answer:?}");
    }
}
