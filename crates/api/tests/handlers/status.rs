//! Task 3.2 (continued): pause causes, faults and staleness in the state document, each from a
//! real `Charger` in the situation, not from a hand-built state.
use evse_core::charger::{Command, Mode, DEFAULT_RESUME_DWELL_MS};

use crate::charger_support::ChargerHarness;
use crate::link_support::{FakeController, FrontButton, Override};
use crate::samples::Exchange;
use crate::state::{context, get_state};
use api::render;
use api::state::{state_doc, Snapshot, SNAPSHOT_MAX_AGE_MS};

fn charging(button: FrontButton) -> ChargerHarness {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = button;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h
}

/// The body must show a paused status with this cause and this `resume_in_ms` (JSON text).
fn assert_paused(ex: &Exchange, by: &str, resume_in_ms: &str) {
    let status = format!(r#""status":{{"kind":"paused","paused_by":{by},"fault_state":null}}"#);
    assert!(ex.body.contains(&status), "{}", ex.body);
    let resume = format!(r#""resume_in_ms":{resume_in_ms}"#);
    assert!(ex.body.contains(&resume), "{}", ex.body);
}

#[test]
fn paused_by_user_pause_after_a_sleep_that_nova_cannot_explain() {
    let mut h = charging(FrontButton::Kept);
    let at = h.ctl.press_button(h.now, false);
    h.inject(&at);
    let ex = get_state(&h, h.now, &context(), "paused_after_a_local_stop");
    assert_paused(&ex, r#""user_pause""#, "null");
}

#[test]
fn paused_by_user_pause() {
    let mut h = charging(FrontButton::Obeys);
    h.command(Command::Pause).unwrap();
    h.advance(2000);
    let ex = get_state(&h, h.now, &context(), "paused_user_pause");
    assert_paused(&ex, r#""user_pause""#, "null");
}

#[test]
fn paused_by_a_closed_gate_then_the_dwell_after_it_reopens() {
    let mut h = charging(FrontButton::Obeys);
    let from = h.sent.len();
    h.set_installer_max(0);
    let t0 = h.sent[h.index_of(from, "FS").expect("`$FS`")].at_ms;
    let closed = get_state(&h, h.now, &context(), "paused_gate_closed");
    assert_paused(&closed, r#""gate""#, "null");
    assert!(
        closed
            .body
            .contains(r#""closed_gates":["installer_config_invalid","below_minimum"]"#),
        "{}",
        closed.body
    );
    assert!(
        closed.body.contains(r#""installer_max_ma":0"#),
        "the state shows the maximum in force: {}",
        closed.body
    );
    h.advance(5000);
    h.set_installer_max(32_000);
    let dwell = get_state(&h, h.now, &context(), "paused_gate_dwell");
    let left = t0 + 5000 + u64::from(DEFAULT_RESUME_DWELL_MS) - h.now;
    assert_paused(&dwell, r#""gate""#, &left.to_string());
    assert!(dwell.body.contains(r#""installer_max_ma":32000"#));
    assert!(dwell.body.contains(r#""closed_gates":[]"#));
}

#[test]
fn paused_by_the_minimum_off_time() {
    let mut h = charging(FrontButton::Obeys);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    let t0 = h.sent[h.index_of(from, "FS").expect("`$FS`")].at_ms;
    h.advance(t0 + 10_000 - h.now);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    let ex = get_state(&h, h.now, &context(), "paused_min_off_time");
    assert_paused(&ex, r#""min_off_time""#, "20000");
}

#[test]
fn paused_resuming_until_the_controller_answers() {
    let mut h = charging(FrontButton::Obeys);
    h.ctl.override_next("FE", Override::Ok(""));
    let from = h.sent.len();
    h.set_installer_max(0);
    let t0 = h.sent[h.index_of(from, "FS").expect("`$FS`")].at_ms;
    h.advance(5000);
    h.set_installer_max(32_000);
    h.advance(t0 + 5000 + u64::from(DEFAULT_RESUME_DWELL_MS) - 1 - h.now);
    h.jump(10);
    h.ch.handle_tick(h.now);
    // Frame by frame: right after `$FE` is answered the controller still reads asleep.
    for _ in 0..50 {
        let Some(chunks) = h.send_one() else { break };
        let body = h.sent.last().unwrap().body.clone();
        for c in chunks {
            h.receive(&c);
        }
        if body == "FE" {
            let ex = get_state(&h, h.now, &context(), "paused_resuming");
            assert_paused(&ex, r#""resuming""#, "null");
            return;
        }
    }
    panic!("no `$FE` was sent: {:?}", h.control_frames_from(from));
}

#[test]
fn fault_state_shows_the_controller_code() {
    let mut h = charging(FrontButton::Obeys);
    let fault = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&fault);
    let ex = get_state(&h, h.now, &context(), "fault");
    assert!(
        ex.body
            .contains(r#""status":{"kind":"fault","paused_by":null,"fault_state":6}"#),
        "{}",
        ex.body
    );
}

#[test]
fn a_down_link_marks_the_measurements_stale() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.advance(100_000 - h.now);
    let live = get_state(&h, h.now, &context(), "link_up");
    assert!(live
        .body
        .contains(r#""current_ma":{"value":16000,"age_ms":0,"stale":false}"#));
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.ch.link().health() == rapi::link::Health::Down);
    let ex = get_state(&h, h.now, &context(), "link_down");
    assert!(ex.body.contains(r#""link":"down""#), "{}", ex.body);
    assert!(ex.body.contains(r#""stale":true"#));
    // The voltage is not a reading of the link: it is the effective voltage, shown as is.
    let voltage = r#""voltage_mv":{"value":230000,"age_ms":0,"stale":false},"#;
    assert!(ex.body.contains(voltage), "{}", ex.body);
    let without_voltage = ex.body.replacen(voltage, "", 1);
    assert!(!without_voltage.contains(r#""stale":false"#), "{}", ex.body);
    assert!(ex.body.contains(r#""kind":"unknown""#));
}

/// A snapshot read at `read_at` and served at `served_at`.
fn served(h: &ChargerHarness, read_at: u64, served_at: u64, case: &str) -> Exchange {
    let snapshot = Snapshot::read(&h.ch, read_at);
    let ex = crate::samples::exchange(|buf| {
        render::json(200, &state_doc(&snapshot, served_at, &context()), buf)
    });
    crate::samples::sample("State", case, &ex);
    ex
}

#[test]
fn a_snapshot_served_shortly_after_its_reading_is_aged_to_the_serve_time() {
    let h = charging(FrontButton::Obeys);
    let read_at = h.now;
    let ex = served(&h, read_at, read_at + 900, "snapshot_served_late");
    assert!(ex.body.contains(r#""kind":"charging""#), "{}", ex.body);
    // The reading was 0 ms old when read; it is 900 ms old when served.
    assert!(
        ex.body
            .contains(r#""current_ma":{"value":16000,"age_ms":900,"stale":false}"#),
        "{}",
        ex.body
    );
}

#[test]
fn a_snapshot_core_1_stopped_refreshing_is_not_shown_as_current() {
    let h = charging(FrontButton::Obeys);
    let read_at = h.now;
    let ex = served(&h, read_at, read_at + 10_000, "snapshot_stalled");
    assert!(
        ex.body
            .contains(r#""status":{"kind":"unknown","paused_by":null,"fault_state":null}"#),
        "{}",
        ex.body
    );
    assert!(!ex.body.contains(r#""stale":false"#), "{}", ex.body);
    assert!(
        ex.body
            .contains(r#""current_ma":{"value":16000,"age_ms":10000,"stale":true}"#),
        "{}",
        ex.body
    );
    // At the bound itself it is still current.
    let edge = served(&h, read_at, read_at + SNAPSHOT_MAX_AGE_MS, "snapshot_edge");
    assert!(edge.body.contains(r#""kind":"charging""#), "{}", edge.body);
}
