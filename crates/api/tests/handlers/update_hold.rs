//! `m2-ota-not-while-charging` task 2.4 (spec local-api "State shows a firmware update hold"):
//! the state, the resume refusal and the contract names, from a real `Charger` under a hold.
use api::error::ApiError;
use api::state::FirmwareProgress;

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
