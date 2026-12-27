//! Scenarios of the change `m3-controller-health`, task 1.3 (delta `local-api`): the controller
//! health in `info`, the thermal reduction and the two warnings in the state. "Widest state" is
//! `state::worst_case_state_fits_its_buffer`.
use std::string::String;
use std::vec::Vec;

use api::render;
use api::state::{
    info_doc, state_doc, ControllerVersion, FlashErases, InfoDoc, NetworkView, Snapshot,
    StateContext, SNAPSHOT_MAX_AGE_MS,
};
use api::ws::{Session, FRAME_BUF, INFO_MIN_INTERVAL_MS};
use evse_core::charger::ControllerHealth;
use rapi::link::Health;

use crate::charger_support::{config, normal, ChargerHarness};
use crate::link_support::{line, FakeController};
use crate::samples::{exchange, settings, write, Exchange};
use crate::state::context;

/// Charging on a stored maximum of 24 A, at these temperatures.
fn charging(ambient_dc: i16) -> ChargerHarness {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 24;
    ctl.capacity_a = 24;
    ctl.temperatures_dc = [ambient_dc, -2560, -2560];
    ChargerHarness::started(ctl, 20_000)
}

/// Nova asks for 20 A, the hot controller applies 12 A and says so.
fn reduced() -> ChargerHarness {
    let mut h = charging(660);
    h.ctl.capacity_a = 12;
    let at = format!("AT {:02x} 01 12 0040", h.ctl.state);
    h.inject(&line(&at));
    h
}

/// The state served at `now_ms` from the snapshot read at `h.now`, with the context the glue builds.
fn served(h: &ChargerHarness, now_ms: u64, case: &str) -> String {
    let ctx = StateContext {
        safety_check_disabled: h.ch.controller_health().safety_check_disabled(),
        ..context()
    };
    let snap = Snapshot::read(&h.ch, h.now);
    let ex = exchange(|buf| render::json(200, &state_doc(&snap, now_ms, &ctx), buf));
    write("State", case, &ex);
    ex.body
}

fn info(health: ControllerHealth) -> InfoDoc<'static> {
    info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        settings("nova-a1b2c3"),
        FlashErases::default(),
        Some(ControllerVersion {
            firmware: "9.0.0",
            rapi: "5.2.0",
            health,
        }),
        NetworkView::default(),
    )
}

fn info_body(health: ControllerHealth, case: &str) -> String {
    let ex: Exchange = exchange(|buf| render::json(200, &info(health), buf));
    write("Info", case, &ex);
    ex.body
}

/// What the session sends at `now_ms`, `state` messages left out.
fn infos(s: &mut Session, h: &ChargerHarness, now_ms: u64) -> Vec<String> {
    let snap = Snapshot::read(&h.ch, now_ms);
    let mut buf = [0u8; FRAME_BUF];
    let mut out = Vec::new();
    while let Some(len) = s
        .poll(
            now_ms,
            &snap,
            &context(),
            || info(h.ch.controller_health()),
            &mut buf,
        )
        .expect("fits")
    {
        let frame = String::from_utf8(buf[..len].to_vec()).expect("UTF-8");
        if frame.starts_with(r#"{"type":"info""#) {
            out.push(frame);
        }
    }
    out
}

#[test]
fn scenario_counter_rises() {
    let mut h = charging(300);
    let mut s = Session::new();
    let first = infos(&mut s, &h, h.now);
    assert!(
        first[0].contains(r#""fault_counts":{"gfci":0,"ground":0,"stuck_relay":0}"#),
        "{first:?}"
    );
    assert!(infos(&mut s, &h, h.now + INFO_MIN_INTERVAL_MS).is_empty());

    h.ctl.fault_counts = [0, 14, 0];
    h.advance(301_000);
    let next = infos(&mut s, &h, h.now);
    assert_eq!(next.len(), 1);
    assert!(
        next[0].contains(r#""fault_counts":{"gfci":0,"ground":14,"stuck_relay":0}"#),
        "{next:?}"
    );
    write(
        "WsInfo",
        "counter_rises",
        &Exchange {
            status: 200,
            retry_after_s: None,
            body: next[0].clone(),
        },
    );
}

#[test]
fn scenario_controller_not_read_yet() {
    // No frame was exchanged: neither the counts nor the settings are known.
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let body = info_body(h.ch.controller_health(), "controller_not_read");
    assert!(
        body.contains(
            r#""controller":{"firmware":"9.0.0","rapi":"5.2.0","health":{"fault_counts":null,"safety_checks":{"diode":null,"vent":null,"ground":null,"stuck_relay":null,"gfi_self_test":null,"temperature":null,"over_current":null,"boot_lock":null}}}"#
        ),
        "{body}"
    );
}

#[test]
fn each_check_has_its_member_and_an_off_one_warns() {
    let mut ctl = FakeController::idle_v9();
    ctl.ge_flags = 0x0008; // ground check disabled
    let h = ChargerHarness::started(ctl, 16_000);
    let body = info_body(h.ch.controller_health(), "ground_check_off");
    assert!(
        body.contains(
            r#""safety_checks":{"diode":true,"vent":true,"ground":false,"stuck_relay":true,"gfi_self_test":true,"temperature":true,"over_current":true,"boot_lock":true}"#
        ),
        "{body}"
    );
    let state = served(&h, h.now, "ground_check_off");
    assert!(state.contains(r#""safety_check_disabled""#), "{state}");
}

#[test]
fn scenario_reduced_to_12_a() {
    let h = reduced();
    let body = served(&h, h.now, "temperature_reduced");
    // Beside the caps, not one of them, and the permitted current does not move.
    assert!(body.contains(r#""permitted_ma":20000,"#), "{body}");
    assert!(
        body.contains(r#""solar":null},"temperature_ma":12000},"#),
        "{body}"
    );
    assert!(
        body.contains(r#""warnings":["temperature_limited"]"#),
        "{body}"
    );
}

#[test]
fn scenario_link_lost_while_reduced() {
    let mut h = reduced();
    h.ctl.mute = true;
    h.advance_until(30_000, |h| h.health() == Health::Down);
    let body = served(&h, h.now, "temperature_link_down");
    assert!(body.contains(r#""temperature_ma":null"#), "{body}");
    assert!(!body.contains("temperature_limited"), "{body}");
}

#[test]
fn scenario_core_stalled_while_reduced() {
    let h = reduced();
    let live = served(&h, h.now + SNAPSHOT_MAX_AGE_MS, "temperature_live");
    assert!(live.contains(r#""temperature_ma":12000"#), "{live}");
    let body = served(&h, h.now + SNAPSHOT_MAX_AGE_MS + 1, "temperature_stalled");
    assert!(body.contains(r#""temperature_ma":null"#), "{body}");
    assert!(!body.contains("temperature_limited"), "{body}");
}
