//! `Charger::hold_local_resume` (change `m1-firmware-integration`, task 3.2, design D4,
//! spec `firmware-runtime`): while core 0 holds the factory reset latch, a front-button
//! press cannot wake the controller that the reset's mode Off is about to pause. L1.
//!
//! Oracles: the frames Nova sends and the fake controller's state, never the core's
//! latches.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, ChargerHarness, EXTERNAL};
use evse_core::charger::{ButtonAction, Command, EventKind, Mode, PauseCause, MIN_OFF_MS};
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
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    h.advance(MIN_OFF_MS + 1_000);
    h
}

/// The controller stopped on its own (an external stop), minimum off time elapsed.
fn stopped_externally() -> ChargerHarness {
    let mut h = charging();
    let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&bytes);
    assert_eq!(h.status(), EXTERNAL);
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

fn wake_frames(h: &ChargerHarness, from: usize) -> usize {
    h.count(from, "FE") + h.count(from, "SB")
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
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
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
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_button_press_racing_the_latch() {
    // The latch is read once per input call: a press in the same bytes still resumes.
    let mut h = paused_by_the_button();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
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
    assert_eq!(
        h.status(),
        by_nova(PauseCause::UserPause),
        "the pause stays"
    );
    // Neither time nor the release of the hold resumes it on its own.
    h.advance(120_000);
    h.hold_local_resume(false);
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0, "{:?}", h.bodies_from(from));
}

#[test]
fn a_cancelled_resume_restores_an_external_stop() {
    let mut h = stopped_externally();
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.receive(&an);
    h.hold_local_resume(true);
    assert_eq!(wake_frames(&h, from), 0);
    assert_eq!(h.status(), EXTERNAL);
    h.advance(120_000);
    assert_eq!(wake_frames(&h, from), 0);
    assert_eq!(h.status(), EXTERNAL);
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
    /// presses (short and long), its own sleeps and wakes, and the passing of time. Nova
    /// starts from a pause it holds for the user or for an external stop, so only a button
    /// resume could wake the controller. Link cuts are left out: a cut closes a gate and
    /// Nova's own dwell resume after it is legitimate.
    #[test]
    fn no_wake_frame_after_the_hold(
        external in any::<bool>(),
        presses in 0u8..=3,
        between in 0u8..3,
        inputs in prop::collection::vec(input(), 0..30),
    ) {
        let mut h = if external { stopped_externally() } else { paused_by_the_button() };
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
            // A controller reboot, notice heard, in between (not pumped).
            2 => {
                let bytes = h.ctl.boot(h.now, true);
                h.receive(&bytes);
            }
            _ => {}
        }
        let from = h.sent.len();
        h.hold_local_resume(true);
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
                    let bytes = h.ctl.wake_by_itself(h.now);
                    h.inject(&bytes);
                }
                _ => {}
            }
            // After a reboot Nova's own `$SB` releasing the boot lock is legitimate, so
            // only the `$FE` is counted there.
            let woken = if between == 2 { h.count(from, "FE") } else { wake_frames(&h, from) };
            prop_assert_eq!(woken, 0, "{:?}", h.bodies_from(from));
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
