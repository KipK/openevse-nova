//! `m2-ota-not-while-charging` task 2.4 (spec local-api "State shows a firmware update hold"):
//! the state, the resume refusal and the contract names, from a real `Charger` under a hold.
use api::error::ApiError;
use api::handover::{handover_verdict, NoNote};
use api::queue::HandoverView;
use api::state::{FirmwareProgress, Snapshot};
use evse_core::charger::{Command, PauseCause, MIN_OFF_MS};

use crate::charger_support::{by_nova, ChargerHarness, EXTERNAL};
use crate::link_support::{Cause, Override};

use crate::commands::{charging, post};
use crate::contract::assert_declared;
use crate::samples::{error_exchange, sample};
use crate::state::{context, get_state};

#[test]
fn scenario_state_during_a_held_upload() {
    let mut h = charging(16_000);
    assert!(!h.hold_for_update(7), "the bound is far away");
    h.advance(2000);
    let mut ctx = context();
    ctx.firmware_update = Some(FirmwareProgress {
        received_bytes: 400_000,
        total_bytes: 935_312,
    });
    let ex = get_state(&h, h.now, &ctx, "held_upload");
    assert!(
        ex.body
            .contains(r#""status":{"kind":"paused","paused_by":"gate","fault_state":null}"#),
        "{}",
        ex.body
    );
    assert!(
        ex.body.contains(r#""closed_gates":["firmware_update"]"#),
        "{}",
        ex.body
    );
    assert!(
        ex.body
            .contains(r#""firmware_update":{"received_bytes":400000,"total_bytes":935312}"#),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_resume_during_a_held_upload() {
    let mut h = charging(16_000);
    h.hold_for_update(7);
    h.advance(2000);
    let from = h.sent.len();
    let ex = post(
        &mut h,
        "/api/v1/commands/resume",
        "{}",
        "gate_closed_firmware_update",
    );
    assert_eq!(ex.status, 409);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"gate_closed","gates":["firmware_update"]}}"#
    );
    h.advance(5000);
    assert!(h.control_frames_from(from).is_empty(), "no `$FE`");
}

#[test]
fn scenario_contract_carries_the_new_names() {
    // The 409 of the firmware route.
    let ex = error_exchange(ApiError::ChargeInProgress);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"charge_in_progress"}}"#)
    );
    assert_declared("POST", "/api/v1/installer/firmware", &ex);
    sample("Error", "charge_in_progress_route", &ex);
    // The console refusal reason.
    let ex = error_exchange(ApiError::from(rapi::link::ConsoleRefused::FirmwareUpdate));
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            409,
            r#"{"error":{"code":"command_refused","reason":"firmware_update"}}"#
        )
    );
    assert_declared("POST", "/api/v1/installer/console/rapi", &ex);
    // A state with the gate closed is written as a sample by `scenario_state_during_a_held_upload`
    // and the command route's 409 by `scenario_resume_during_a_held_upload`; `api/check.sh`
    // validates both against the schemas that name the gate.
}

// ---- Safety review 8.3 LOW-1: the hand-over note needs a pause confirmed by a reading -------

/// The restart's last check on the harness's latest snapshot, after a held switch (sequence 7).
fn verdict(h: &ChargerHarness) -> Result<u32, NoNote> {
    let view = HandoverView {
        handover_seq: 7,
        runs_published: true,
        no_slot_open: true,
    };
    handover_verdict(&Snapshot::read(&h.ch, h.now), h.now, view)
}

/// The normal held path: the hold's `$FS` sleeps a charging controller, a reading confirms
/// the pause, and the restart writes the note.
#[test]
fn scenario_note_after_a_held_charge() {
    let mut h = charging(16_000);
    assert!(!h.hold_for_update(7));
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    assert!(h.ch.state(h.now).pause_confirmed_at_ms.is_some());
    assert_eq!(verdict(&h), Ok(7));
}

/// An external stop, a user resume whose `$FE` the controller refuses (`$NK`), then an
/// upload's hold before the next state reading: the hold's `$FS` adopts the sleep, so the
/// status shows a gate pause, but no reading has confirmed it, so no note. The next reading
/// latches the external stop again.
#[test]
fn scenario_no_note_for_an_external_stop_after_a_refused_resume() {
    let mut h = charging(16_000);
    let at = h.ctl.sleep_by_itself(h.now, Cause::Own);
    h.inject(&at);
    h.advance(MIN_OFF_MS + 5000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), EXTERNAL);
    h.ctl.at_events = false;
    h.ctl.override_next("FE", Override::Nk(""));
    let from = h.sent.len();
    h.command(Command::Resume).expect("resume accepted");
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, 0xFE, "the controller refused the wake");
    assert!(!h.hold_for_update(7));
    // The window of LOW-1: the gate shows the adopted sleep as Nova's.
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    assert_eq!(h.ch.state(h.now).pause_confirmed_at_ms, None);
    assert_eq!(verdict(&h), Err(NoNote::PauseNotConfirmed));
    // Up to and past the next state reading: never a note.
    for _ in 0..15 {
        h.advance(1000);
        assert_ne!(verdict(&h), Ok(7), "{:?}", h.status());
    }
    assert_eq!(h.status(), EXTERNAL);
    assert_eq!(verdict(&h), Err(NoNote::NotGatePaused));
}
