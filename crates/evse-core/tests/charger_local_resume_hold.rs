//! `Charger::hold_local_resume` (change `m1-firmware-integration`, task 3.2, design D4,
//! spec `firmware-runtime`): while core 0 holds the factory reset latch, a front-button
//! press cannot wake the controller that the reset's mode Off is about to pause. L1.
//!
//! Oracles: the frames Nova sends and the fake controller's state, never the core's
//! latches.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, ChargerHarness, BY_USER};
use evse_core::charger::{
    ButtonAction, ChargeStatus, Command, EventKind, Mode, PauseCause, TapEffect, MIN_OFF_MS,
};
use evse_core::constraints::Gate;
use link_support::{Cause, FakeController};
use proptest::prelude::*;

fn at_events(mut ctl: FakeController) -> FakeController {
    ctl.at_events = true;
    ctl
}

/// Charging, past Nova's start window, the button owned by Nova.
fn charging() -> ChargerHarness {
    let mut h = ChargerHarness::started(at_events(FakeController::charging_v9()), 16_000);
    h.advance(60_000);
    h
}

/// Paused by a short press, minimum off time elapsed: the next press would resume.
fn paused_by_the_button() -> ChargerHarness {
    let mut h = charging();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), BY_USER);
    h.advance(MIN_OFF_MS + 1_000);
    h
}

/// The controller stopped on its own (an unexplained stop), minimum off time elapsed.
fn stopped_by_itself() -> ChargerHarness {
    let mut h = charging();
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&bytes);
    assert_eq!(h.status(), BY_USER);
    h.advance(MIN_OFF_MS + 1_000);
    h
}

fn button_events(h: &ChargerHarness, from: usize) -> Vec<ButtonAction> {
    h.events[from..]
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Button { action, .. } => Some(action),
            _ => None,
        })
        .collect()
}

/// The `$SB` that releases the lock during the pause wakes nothing.
fn wake_frames(h: &ChargerHarness, from: usize) -> usize {
    h.wakes_from(from).count()
}

#[test]
fn scenario_button_press_during_a_reset() {
    let mut h = paused_by_the_button();
    h.hold_local_resume(true);
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(button_events(&h, events), vec![ButtonAction::ResumeHeld]);
    assert_eq!(h.status(), BY_USER);
    // The reset's mode Off, then the rest of the wait: still no wake.
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn a_pause_press_still_pauses_while_held() {
    let mut h = charging();
    h.hold_local_resume(true);
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(h.control_frames_from(from).first(), Some(&"FS"));
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(button_events(&h, events), vec![ButtonAction::Paused]);
}

#[test]
fn a_long_press_is_only_reported_while_held() {
    let mut h = paused_by_the_button();
    h.hold_local_resume(true);
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, true);
    h.inject(&an);
    assert_eq!(wake_frames(&h, from), 0);
    assert_eq!(button_events(&h, events), vec![ButtonAction::Reported]);
}

#[test]
fn the_press_resumes_again_once_released() {
    let mut h = paused_by_the_button();
    h.hold_local_resume(true);
    h.hold_local_resume(false);
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(h.count(from, "FE"), 1);
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_button_press_racing_the_latch() {
    // The latch is read once per input call: a press in the same bytes still resumes.
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03, "resume accepted just before the hold");
    h.hold_local_resume(true);
    // Then the reset's mode Off.
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(120_000);
    let bodies = h.bodies_from(from);
    assert_eq!(h.count(from, "FE"), 1, "{bodies:?}");
    let fe = h.index_of(from, "FE").unwrap();
    let fs = h.index_of(fe, "FS").expect("the reset's Off pauses it");
    assert!(fe < fs);
    assert_eq!(h.count(fs + 1, "FE"), 0, "no further FE after the FS");
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn a_decided_but_unsent_resume_is_cancelled_by_the_hold() {
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    let events = h.events.len();
    // The press is processed (the decision is made), no frame is taken yet.
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    assert_eq!(button_events(&h, events), vec![ButtonAction::Resumed]);
    h.hold_local_resume(true);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
    assert_eq!(
        button_events(&h, events),
        vec![ButtonAction::Resumed, ButtonAction::ResumeCancelled]
    );
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), BY_USER, "the pause stays");
    // Neither time nor the release of the hold resumes it on its own.
    h.advance(120_000);
    h.hold_local_resume(false);
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
}

#[test]
fn a_cancelled_resume_restores_an_unexplained_stop() {
    let mut h = stopped_by_itself();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    h.hold_local_resume(true);
    assert_eq!(wake_frames(&h, from), 0);
    assert_eq!(h.status(), BY_USER);
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn two_presses_before_the_frame_are_cancelled_by_the_hold() {
    // The second press must not wipe the first one's undo (safety review of 3.2).
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    for _ in 0..2 {
        let an = h.ctl.press_button(h.now, false);
        h.receive(&an);
    }
    h.hold_local_resume(true);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE);
}

/// Safety re-pass of 3.2: a controller reboot between the press and the hold cancels the
/// resume decision (the link resyncs) but not the press's end of the pause. The hold must
/// still restore the pause: no `$SB` may then start the charge.
fn reboot_between_the_press_and_the_hold(unexplained: bool, presses: usize, lost_notice: bool) {
    let case = format!("unexplained {unexplained}, {presses} presses, lost notice {lost_notice}");
    let mut h = if unexplained {
        stopped_by_itself()
    } else {
        paused_by_the_button()
    };
    let (from, events) = (h.sent.len(), h.events.len());
    for _ in 0..presses {
        let an = h.ctl.press_button(h.now, false);
        h.receive(&an);
    }
    let boot = h.ctl.boot(h.now, false);
    if !lost_notice {
        h.receive(&boot);
    }
    h.hold_local_resume(true);
    h.advance(120_000);
    assert_eq!(
        wake_frames(&h, from),
        0,
        "{case}: {:?}",
        h.bodies_from(from)
    );
    // Boot-locked, or put to sleep by the restored user pause's `$FS`: never active.
    assert!(
        matches!(h.ctl.state, 0x00 | 0xFE),
        "{case}: {:#04x}",
        h.ctl.state
    );
    let actions = button_events(&h, events);
    assert_eq!(
        actions.last(),
        Some(&ButtonAction::ResumeCancelled),
        "{case}: {actions:?}"
    );
    assert_eq!(h.status(), BY_USER, "{case}");
}

#[test]
fn a_controller_reboot_between_the_press_and_the_hold_keeps_the_pause() {
    for unexplained in [false, true] {
        for presses in 1..=2 {
            for lost_notice in [false, true] {
                reboot_between_the_press_and_the_hold(unexplained, presses, lost_notice);
            }
        }
    }
}

#[test]
fn an_unexplained_stop_after_the_press_holds_the_user_pause() {
    // Proptest seed of the re-pass: the press ends the user pause, the controller reboots
    // into its delay-timer sleep, which cancels the resume, then the hold. When the controller
    // later wakes by itself, the user pause must still hold it (`$FS`, never a charge).
    let mut h = paused_by_the_button();
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    let boot = h.ctl.boot(h.now, true);
    h.receive(&boot);
    h.hold_local_resume(true);
    // The sleep ended the resume: the hold has nothing to take back.
    assert_eq!(button_events(&h, events), vec![ButtonAction::Resumed]);
    let wake = h.ctl.wake_by_itself(h.now);
    h.inject(&wake);
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
    assert!(h.count(from, "FS") >= 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn the_restore_keeps_an_unexplained_stop_latched_after_the_press() {
    // Nova's own gate pause, still in its dwell: the press resumes it early, then the
    // controller reboots into its delay-timer sleep (an unexplained stop) before the hold.
    // Taking the press back must not clear that stop: it would show as Nova's gate pause
    // and leave only Nova's dwell between the controller and a `$FE`.
    let mut h = charging();
    let from = h.sent.len();
    h.set_installer_max(0);
    let t0 = h.sent[h.index_of(from, "FS").expect("FS")].at_ms;
    h.advance(5000);
    h.set_installer_max(32_000);
    h.advance(t0 + MIN_OFF_MS + 1_000 - h.now);
    assert_eq!(h.status(), by_nova(PauseCause::Gate), "dwell still running");
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    let boot = h.ctl.boot(h.now, true);
    h.receive(&boot);
    h.hold_local_resume(true);
    // The sleep ended the resume: the hold has nothing to take back.
    assert_eq!(button_events(&h, events), vec![ButtonAction::Resumed]);
    assert_eq!(h.status(), BY_USER);
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn a_press_consumed_by_a_local_wake_is_not_taken_back() {
    // The controller wakes by itself after the press, before the hold: the unexplained stop
    // ended (charge-control D5) and nothing is left to take back. Restoring it would keep
    // a stale stop that blocks Nova's later dwell resume.
    let mut h = stopped_by_itself();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    let wake = h.ctl.wake_by_itself(h.now);
    h.receive(&wake);
    h.hold_local_resume(true);
    assert_eq!(button_events(&h, events), vec![ButtonAction::Resumed]);
    assert_eq!(h.status(), ChargeStatus::Charging);
    h.hold_local_resume(false);
    let from = h.sent.len();
    h.set_installer_max(0);
    h.advance(5000);
    h.set_installer_max(32_000);
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0x03);
}

/// A gate that is more than a wait closes before the `$FE`: the next press asks for the start again
/// and is refused, it does not pause.
#[test]
fn a_press_after_a_resume_that_a_gate_stopped_is_refused() {
    let mut h = paused_by_the_button();
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    h.set_installer_max(0);
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    let actions = button_events(&h, events);
    let [ButtonAction::Resumed, ButtonAction::ResumeRefused(gates)] = actions[..] else {
        panic!("{actions:?}");
    };
    assert!(gates.contains(Gate::InstallerConfigInvalid));
    assert_eq!(wake_frames(&h, from), 0);
    // The first press ended the user pause: the charge starts by itself once allowed.
    h.set_installer_max(32_000);
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn a_reboot_after_a_press_without_the_hold_still_resumes() {
    // Control: without the hold the press's resume survives the reboot, so Nova releases the
    // boot lock.
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    let boot = h.ctl.boot(h.now, false);
    h.receive(&boot);
    h.advance(120_000);
    assert_eq!(h.count(from, "SB"), 1, "{:?}", h.bodies_from(from));
    assert!(matches!(h.ctl.state, 0x01..=0x03));
}

/// Take frames (delivering the answers of the others) until a wake frame is taken; its
/// answer is returned undelivered.
fn take_wake_frame(h: &mut ChargerHarness) -> Vec<Vec<u8>> {
    for _ in 0..50 {
        let chunks = h.send_one().expect("a frame is due");
        if matches!(h.sent.last().map(|s| s.body.as_str()), Some("FE" | "SB")) {
            return chunks;
        }
        for c in chunks {
            h.receive(&c);
        }
    }
    panic!("no wake frame");
}

#[test]
fn a_wake_frame_taken_but_unanswered_is_not_cancelled() {
    let mut h = paused_by_the_button();
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    let answer = take_wake_frame(&mut h);
    h.hold_local_resume(true);
    for c in answer {
        h.receive(&c);
    }
    h.pump();
    assert_eq!(button_events(&h, events), vec![ButtonAction::Resumed]);
    assert_eq!(h.count(from, "FE"), 1);
    assert_eq!(h.count(from, "FS"), 0, "the hold sent no pause by itself");
}

#[test]
fn a_command_resume_after_a_press_is_not_cancelled_by_the_hold() {
    // Off then Normal by command (an explicit decision) after a press: the hold has no
    // undo to apply.
    let mut h = paused_by_the_button();
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    h.hold_local_resume(true);
    h.advance(5_000);
    assert!(!button_events(&h, events).contains(&ButtonAction::ResumeCancelled));
    assert!(h.count(from, "FE") <= 1, "{:?}", h.bodies_from(from));
}

#[test]
fn a_resume_whose_frame_was_sent_is_not_cancelled() {
    let mut h = paused_by_the_button();
    let (from, events) = (h.sent.len(), h.events.len());
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    h.hold_local_resume(true);
    assert_eq!(h.count(from, "FE"), 1);
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(button_events(&h, events), vec![ButtonAction::Resumed]);
}

#[test]
fn an_api_resume_is_not_undone_by_the_hold() {
    // A resume decided by a command (not a press) after a press is not the hold's to take
    // back: core 0 refuses such commands during a reset by itself.
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    h.ch.command(h.now, Command::Resume).unwrap();
    h.hold_local_resume(true);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
}

#[derive(Clone, Debug)]
enum Input {
    Press { long_press: bool },
    Advance(u64),
    LocalSleep(Cause),
    LocalWake,
}

fn input() -> impl Strategy<Value = Input> {
    prop_oneof![
        4 => any::<bool>().prop_map(|long_press| Input::Press { long_press }),
        3 => (0u64..90_000).prop_map(Input::Advance),
        1 => prop_oneof![Just(Cause::Own), Just(Cause::DelayTimer), Just(Cause::Button)]
            .prop_map(Input::LocalSleep),
        1 => Just(Input::LocalWake),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// No `$FE` or `$SB` is emitted after the hold is set, whatever the controller does:
    /// presses (short and long), its own sleeps and wakes, reboots and the passing of time.
    /// Nova starts from a pause it holds for the user or for an unexplained stop, so only a
    /// button resume could wake the controller, and the controller is never active unless
    /// it woke by itself. Link cuts are left out: a cut closes a gate and Nova's own dwell
    /// resume after it is legitimate.
    #[test]
    fn no_wake_frame_after_the_hold(
        unexplained in any::<bool>(),
        presses in 0u8..=3,
        between in 0u8..5,
        inputs in prop::collection::vec(input(), 0..30),
    ) {
        let mut h = if unexplained { stopped_by_itself() } else { paused_by_the_button() };
        let from = h.sent.len();
        // Presses decided just before the hold, their frame not taken.
        for _ in 0..presses {
            let an = h.ctl.press_button(h.now, false);
            h.receive(&an);
        }
        match between {
            // A pause command decided in between.
            1 => {
                h.command(Command::Pause).unwrap();
            }
            // A controller reboot in between (not pumped): into its delay-timer sleep or
            // awake (boot-locked), notice heard; awake with every byte lost.
            2 | 3 => {
                let bytes = h.ctl.boot(h.now, between == 2);
                h.receive(&bytes);
            }
            4 => {
                let _lost = h.ctl.boot(h.now, false);
            }
            _ => {}
        }
        h.hold_local_resume(true);
        // Only a resume ends the pause; a wake of the controller does not (the button is Nova's).
        let mut woke_by_itself = false;
        for i in inputs {
            match i {
                Input::Press { long_press } => {
                    let an = h.ctl.press_button(h.now, long_press);
                    h.inject(&an);
                }
                Input::Advance(ms) => h.advance(ms),
                Input::LocalSleep(cause) if matches!(h.ctl.state, 0x01..=0x03) => {
                    let bytes = h.ctl.sleep_by_itself(h.now, cause);
                    h.inject(&bytes);
                }
                Input::LocalWake if h.ctl.state == 0xFE => {
                    woke_by_itself = true;
                    let bytes = h.ctl.wake_by_itself(h.now);
                    h.inject(&bytes);
                }
                _ => {}
            }
            prop_assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
            prop_assert!(
                woke_by_itself || !matches!(h.ctl.state, 0x01..=0x03),
                "active {:#04x}: {:?}", h.ctl.state, h.bodies_from(from)
            );
        }
    }
}

#[test]
fn the_defaults_are_unchanged_without_a_hold() {
    // Control: the same sequence without the hold does resume.
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(h.count(from, "FE"), 1);
}

// ---- A badge start (change `m4-rfid`, design D3) ------------------------------------------------

/// Paused by a press, the badge start that ends it waits for the off time. The hold revokes it: the
/// permission is gone, so nothing starts once the hold is let go, whoever asks but a new tap.
#[test]
fn a_pending_badge_start_is_cancelled_by_the_hold() {
    for unexplained in [false, true] {
        let mut h = charging();
        h.set_access(true, false);
        h.advance(MIN_OFF_MS + 1_000);
        assert_eq!(h.tap(3), TapEffect::Started);
        h.advance(60_000);
        assert_eq!(h.ctl.state, 0x03);
        let bytes = if unexplained {
            h.ctl.sleep_by_itself(h.now, Cause::Own)
        } else {
            h.ctl.press_button(h.now, false)
        };
        h.inject(&bytes);
        h.advance(5_000);
        let from = h.sent.len();
        assert_eq!(h.tap(3), TapEffect::Started);
        assert_eq!(
            wake_frames(&h, from),
            0,
            "{unexplained}: before the off time"
        );
        h.hold_local_resume(true);
        assert!(h.badges.missing());
        assert_eq!(h.tap(3), TapEffect::Ignored);
        h.advance(60_000);
        h.hold_local_resume(false);
        h.advance(120_000);
        assert_eq!(wake_frames(&h, from), 0, "{unexplained}");
        assert_eq!(h.tap(3), TapEffect::Started);
        h.advance(1_000);
        assert_eq!(h.ctl.state, 0x03, "{unexplained}");
    }
}

/// The wake is sent: the hold ends no charge that runs.
#[test]
fn a_badge_start_whose_wake_was_sent_is_not_cancelled() {
    let mut h = charging();
    h.set_access(true, false);
    h.advance(MIN_OFF_MS + 1_000);
    let from = h.sent.len();
    assert_eq!(h.tap(3), TapEffect::Started);
    assert_eq!(h.count(from, "FE"), 1);
    h.hold_local_resume(true);
    h.advance(60_000);
    assert_eq!(h.ctl.state, 0x03);
    assert!(h.badges.is_given());
}
