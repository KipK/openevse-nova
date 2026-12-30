//! Task 3.1: command mapping and the D4 render, against a real `Charger` driven by the fake
//! controller. The request goes through the guard and the router, the command through the
//! harness (which checks every frame against its oracles), the outcome through the renderer.
use api::command::{render_outcome, Outcome};
use api::queue::{Slots, SLOTS};
use api::route::Call;
use evse_core::charger::{Accepted, Command, LimitValue, Mode};
use evse_core::constraints::{Gate, Gates};

use crate::charger_support::{by_nova, ChargerHarness};
use crate::contract::assert_declared;
use crate::link_support::FakeController;
use crate::samples::{exchange, request, route, sample, Exchange};
use evse_core::charger::PauseCause;
use evse_core::measurement::Quantity;

/// Charging at 16 A with `$AT` reports, past Nova's start window (D11).
pub fn charging(limit_ma: u32) -> ChargerHarness {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, limit_ma);
    h.advance(60_000);
    h
}

/// POST `body` to a command route: guard, router, charger, renderer. `case` names the sample.
pub fn post(h: &mut ChargerHarness, path: &str, body: &str, case: &str) -> Exchange {
    let ex = match route(&request("POST", path, body)) {
        Err(refused) => refused,
        Ok(call) => {
            let Call::Command(cmd) = call else {
                panic!("not a command: {call:?}")
            };
            // Through the reply slots as the glue does: queue, one synchronous step on the
            // loop, the handler collects the reply.
            let slots = Slots::new();
            let (pending, queued) = slots.submit(cmd, h.now).expect("a free slot");
            assert!(slots.run(&queued, h.now, |cmd| {
                h.command(cmd).map(|settings_rev| Accepted { settings_rev })
            }));
            exchange(|buf| render_outcome(pending.finish(), buf))
        }
    };
    assert_declared("POST", path, &ex);
    sample("CommandAccepted", case, &ex);
    ex
}

fn accepted_body(settings_rev: u32) -> String {
    format!("{{\"settings_rev\":{settings_rev}}}")
}

#[test]
fn scenario_user_lowers_the_limit_during_a_charge() {
    let mut h = charging(16_000);
    let rev_before = h.ch.state(h.now).settings_rev;
    let from = h.sent.len();
    let ex = post(
        &mut h,
        "/api/v1/commands/permanent-limit",
        r#"{"limit_ma": 10000}"#,
        "permanent_limit_lowered",
    );
    let rev = h.ch.state(h.now).settings_rev;
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert_ne!(rev, rev_before, "the command changed the settings");
    assert_eq!(ex.body, accepted_body(rev));
    h.advance(2000);
    assert_eq!(h.control_frames_from(from).first(), Some(&"SC 10 V"));
    assert_eq!(h.ctl.capacity_a, 10);
}

#[test]
fn scenario_mode_off() {
    let mut h = charging(16_000);
    let ex = post(
        &mut h,
        "/api/v1/commands/mode",
        r#"{"mode": "off"}"#,
        "mode_off",
    );
    assert_eq!(ex.status, 200, "{}", ex.body);
    h.advance(5000);
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.mode, Mode::Off);
    assert_eq!(s.status, by_nova(PauseCause::ModeOff));
    assert_eq!(ex.body, accepted_body(s.settings_rev));
    let back = post(
        &mut h,
        "/api/v1/commands/mode",
        r#"{"mode": "normal"}"#,
        "mode_normal",
    );
    assert_eq!(back.status, 200);
}

#[test]
fn scenario_mode_written_as_an_object() {
    let mut h = charging(16_000);
    let settings = h.ch.state(h.now).settings;
    let ex = post(
        &mut h,
        "/api/v1/commands/mode",
        r#"{"mode": {"off": null}}"#,
        "mode_as_an_object",
    );
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (400, r#"{"error":{"code":"invalid_body"}}"#)
    );
    assert_eq!(h.ch.state(h.now).settings, settings, "nothing applied");
}

#[test]
fn scenario_limit_above_the_installer_maximum() {
    let mut h = charging(16_000);
    let rev = h.ch.state(h.now).settings_rev;
    let ex = post(
        &mut h,
        "/api/v1/commands/permanent-limit",
        r#"{"limit_ma": 40000}"#,
        "limit_out_of_range",
    );
    assert_eq!(ex.status, 422);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"limit_out_of_range","min_ma":6000,"max_ma":32000}}"#
    );
    let s = h.ch.state(h.now);
    assert_eq!(s.settings_rev, rev, "nothing applied");
    assert_eq!(s.settings.permanent_ma, 16_000);
}

#[test]
fn duration_outside_its_range_is_422_with_the_bounds() {
    let mut h = charging(16_000);
    h.set_wall_clock(1_798_758_000);
    let ex = post(
        &mut h,
        "/api/v1/commands/temporary-limit",
        r#"{"limit_ma": 10000, "duration_s": 30}"#,
        "duration_out_of_range",
    );
    assert_eq!(ex.status, 422);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"duration_out_of_range","min_s":60,"max_s":86400}}"#
    );
}

#[test]
fn scenario_temporary_limit_without_a_clock() {
    let mut h = charging(32_000);
    let ex = post(
        &mut h,
        "/api/v1/commands/temporary-limit",
        r#"{"limit_ma": 10000, "duration_s": 3600}"#,
        "clock_not_set",
    );
    assert_eq!(ex.status, 409);
    assert_eq!(ex.body, r#"{"error":{"code":"clock_not_set"}}"#);
    assert_eq!(h.ch.state(h.now).settings.temporary, None);
    // With a plausible clock the same body is accepted, so the refusal was the clock's.
    h.set_wall_clock(1_798_758_000);
    let ok = post(
        &mut h,
        "/api/v1/commands/temporary-limit",
        r#"{"limit_ma": 10000, "duration_s": 3600}"#,
        "temporary_limit",
    );
    assert_eq!(ok.status, 200);
    let cleared = post(
        &mut h,
        "/api/v1/commands/clear-temporary-limit",
        "{}",
        "clear_temporary_limit",
    );
    assert_eq!(cleared.status, 200);
}

#[test]
fn scenario_resume_with_a_closed_gate() {
    let mut ctl = FakeController::charging_v9();
    ctl.heartbeat_supported = false;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    let from = h.sent.len();
    let ex = post(&mut h, "/api/v1/commands/resume", "{}", "gate_closed");
    assert_eq!(ex.status, 409);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"gate_closed","gates":["heartbeat_unavailable"]}}"#
    );
    h.advance(5000);
    assert!(h.control_frames_from(from).is_empty(), "no `$FE`");
}

/// `m5-manual-start`, "Start over HTTP": a resume is the start.
#[test]
fn scenario_start_over_http() {
    let mut h = charging(16_000);
    h.set_manual_start(true);
    plug(&mut h, false);
    plug(&mut h, true);
    let state = h.ch.state(h.now);
    let mut only = Gates::NONE;
    only.insert(Gate::ManualStart);
    assert_eq!(state.closed, only);
    let ex = post(&mut h, "/api/v1/commands/resume", "{}", "manual_start");
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(!h.ch.state(h.now).closed.contains(Gate::ManualStart));
}

/// "No car": the absence is known.
#[test]
fn scenario_start_without_a_car() {
    let mut h = charging(16_000);
    h.set_manual_start(true);
    plug(&mut h, false);
    let ex = post(
        &mut h,
        "/api/v1/commands/resume",
        "{}",
        "gate_closed_manual",
    );
    assert_eq!(ex.status, 409);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"gate_closed","gates":["manual_start"]}}"#
    );
    plug(&mut h, true);
    assert!(
        h.ch.state(h.now).closed.contains(Gate::ManualStart),
        "waits"
    );
}

/// The car comes or goes, and a minute passes.
fn plug(h: &mut ChargerHarness, there: bool) {
    h.ctl.awake_state = if there { 0x03 } else { 0x01 };
    // The controller tells of the car while it sleeps too.
    h.ctl.ev_flag = there;
    if matches!(h.ctl.state, 0x01..=0x03) {
        let at = h.ctl.wake_by_itself(h.now);
        h.inject(&at);
    }
    h.advance(60_000);
}

#[test]
fn scenario_resume_too_soon_after_a_pause() {
    let mut h = charging(16_000);
    let from = h.sent.len();
    let paused = post(&mut h, "/api/v1/commands/pause", "{}", "pause");
    assert_eq!(paused.status, 200);
    let fs = h.index_of(from, "FS").expect("the pause sends `$FS`");
    let t0 = h.sent[fs].at_ms;
    h.advance(t0 + 10_000 - h.now);
    let ex = post(&mut h, "/api/v1/commands/resume", "{}", "too_soon");
    assert_eq!(ex.status, 409);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"too_soon","retry_after_s":20}}"#
    );
    h.advance(15_000);
    assert_eq!(
        h.count(from, "FE"),
        0,
        "no `$FE` before the minimum off time"
    );
}

#[test]
fn a_full_charger_channel_is_busy_and_applies_nothing() {
    let h = charging(16_000);
    let rev = h.ch.state(h.now).settings_rev;
    let slots = Slots::new();
    let held: Vec<_> = (0..SLOTS)
        .map(|_| slots.submit(Command::Pause, h.now).expect("a free slot"))
        .collect();
    // No slot left, or the channel refuses: the handler answers busy and nothing was queued.
    assert!(slots.submit(Command::Pause, h.now).is_none());
    let ex = exchange(|buf| render_outcome(Outcome::QueueFull, buf));
    sample("CommandAccepted", "busy", &ex);
    assert_eq!(ex.status, 503);
    assert_eq!(ex.body, r#"{"error":{"code":"busy"}}"#);
    assert_declared("POST", "/api/v1/commands/pause", &ex);
    assert_eq!(h.ch.state(h.now).settings_rev, rev);
    drop(held);
}

#[test]
fn every_command_route_maps_to_one_command() {
    let cases = [
        (
            "/api/v1/commands/mode",
            r#"{"mode":"normal"}"#,
            Command::SetMode(Mode::Normal),
        ),
        (
            "/api/v1/commands/mode",
            r#"{"mode":"off"}"#,
            Command::SetMode(Mode::Off),
        ),
        (
            "/api/v1/commands/permanent-limit",
            r#"{"limit_ma":12000}"#,
            Command::SetPermanentLimit { limit_ma: 12_000 },
        ),
        (
            "/api/v1/commands/temporary-limit",
            r#"{"limit_ma":9000,"duration_s":600}"#,
            Command::SetTemporaryLimit {
                limit_ma: 9000,
                duration_s: 600,
            },
        ),
        (
            "/api/v1/commands/clear-temporary-limit",
            "{}",
            Command::ClearTemporaryLimit,
        ),
        (
            "/api/v1/commands/session-limit",
            r#"{"duration_s":7200}"#,
            Command::SetSessionLimit(LimitValue::DurationS(7_200)),
        ),
        (
            "/api/v1/commands/session-limit",
            r#"{"energy_wh":10000}"#,
            Command::SetSessionLimit(LimitValue::EnergyWh(10_000)),
        ),
        (
            "/api/v1/commands/clear-session-limit",
            "{}",
            Command::ClearSessionLimit,
        ),
        ("/api/v1/commands/pause", "{}", Command::Pause),
        ("/api/v1/commands/resume", "{}", Command::Resume),
    ];
    for (path, body, want) in cases {
        let call = route(&request("POST", path, body)).expect("routed");
        assert!(matches!(call, Call::Command(c) if c == want), "{path}");
    }
}

#[test]
fn temporary_limit_above_the_installer_maximum_is_422() {
    let mut h = charging(16_000);
    h.set_wall_clock(1_798_758_000);
    let ex = post(
        &mut h,
        "/api/v1/commands/temporary-limit",
        r#"{"limit_ma": 40000, "duration_s": 3600}"#,
        "temporary_limit_out_of_range",
    );
    assert_eq!(ex.status, 422);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"limit_out_of_range","min_ma":6000,"max_ma":32000}}"#
    );
}

#[test]
fn resume_while_mode_off_is_409() {
    let mut h = charging(16_000);
    post(
        &mut h,
        "/api/v1/commands/mode",
        r#"{"mode":"off"}"#,
        "mode_off",
    );
    h.advance(61_000);
    let ex = post(&mut h, "/api/v1/commands/resume", "{}", "resume_mode_off");
    assert_eq!(ex.status, 409);
    assert_eq!(ex.body, r#"{"error":{"code":"mode_off"}}"#);
}

// ---- m2-solar-divert 5.2 ----

fn solar_option(h: &mut ChargerHarness, enabled: bool) {
    h.ch.set_solar(evse_core::solar::Settings {
        enabled,
        ..evse_core::solar::Settings::DEFAULT
    });
}

#[test]
fn scenario_choose_solar() {
    let mut h = charging(16_000);
    solar_option(&mut h, true);
    let rev_before = h.ch.state(h.now).settings_rev;
    let ex = post(
        &mut h,
        "/api/v1/commands/mode",
        r#"{"mode":"solar"}"#,
        "mode_solar",
    );
    let state = h.ch.state(h.now);
    assert!(state.settings_rev > rev_before);
    assert_eq!(
        (ex.status, ex.body),
        (200, accepted_body(state.settings_rev))
    );
    assert_eq!(state.settings.mode, Mode::Solar);
    let body = crate::state::get_state(&h, h.now, &crate::state::context(), "mode_solar").body;
    assert!(body.contains(r#""mode":"solar""#), "{body}");
}

#[test]
fn scenario_mode_solar_with_the_option_off() {
    let mut h = charging(16_000);
    solar_option(&mut h, false);
    let before = h.ch.state(h.now).settings;
    let ex = post(
        &mut h,
        "/api/v1/commands/mode",
        r#"{"mode":"solar"}"#,
        "solar_off",
    );
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"solar_off"}}"#)
    );
    assert_eq!(h.ch.state(h.now).settings, before);
}

// ---- m2-session-limits 3.2 ----

const SESSION_LIMIT: &str = "/api/v1/commands/session-limit";
const CLEAR_SESSION_LIMIT: &str = "/api/v1/commands/clear-session-limit";

#[test]
fn scenario_ten_kilowatt_hours() {
    let mut h = charging(16_000);
    let ex = post(
        &mut h,
        SESSION_LIMIT,
        r#"{"energy_wh": 10000}"#,
        "session_limit_energy",
    );
    assert_eq!(
        (ex.status, ex.body),
        (200, accepted_body(h.ch.state(h.now).settings_rev))
    );
    let body = crate::state::get_state_with_limit(&h, "session_limit_set").body;
    assert!(
        body.contains(r#""session_limit":{"target_wh":10000,"used_wh":0,"reached":false}"#),
        "{body}"
    );
}

#[test]
fn scenario_both_or_neither() {
    let mut h = charging(16_000);
    post(
        &mut h,
        SESSION_LIMIT,
        r#"{"duration_s": 3600}"#,
        "session_limit_duration",
    );
    let before = (h.ch.session_limit(), h.ch.state(h.now).settings_rev);
    for (case, body) in [
        (
            "session_limit_both",
            r#"{"duration_s": 7200, "energy_wh": 10000}"#,
        ),
        ("session_limit_neither", "{}"),
        (
            "session_limit_both_units",
            r#"{"range_km": 200, "range_mi": 200}"#,
        ),
        (
            "session_limit_car_and_energy",
            r#"{"soc_pct": 80, "energy_wh": 10000}"#,
        ),
        (
            "session_limit_null_beside",
            r#"{"duration_s": 7200, "energy_wh": null}"#,
        ),
    ] {
        let ex = post(&mut h, SESSION_LIMIT, body, case);
        assert_eq!(ex.status, 400, "{case}");
        assert_eq!(ex.body, r#"{"error":{"code":"invalid_body"}}"#, "{case}");
        assert_eq!(
            (h.ch.session_limit(), h.ch.state(h.now).settings_rev),
            before,
            "{case}"
        );
    }
}

#[test]
fn scenario_too_much_energy() {
    let mut h = charging(16_000);
    let ex = post(
        &mut h,
        SESSION_LIMIT,
        r#"{"energy_wh": 250000}"#,
        "energy_out_of_range",
    );
    assert_eq!(ex.status, 422);
    assert_eq!(
        ex.body,
        r#"{"error":{"code":"energy_out_of_range","min_wh":1000,"max_wh":200000}}"#
    );
    assert_eq!(h.ch.session_limit(), None);
}

#[test]
fn session_limit_bounds_just_inside_and_outside() {
    let energy = r#"{"error":{"code":"energy_out_of_range","min_wh":1000,"max_wh":200000}}"#;
    let time = r#"{"error":{"code":"duration_out_of_range","min_s":300,"max_s":86400}}"#;
    let mut h = charging(16_000);
    for (body, refused) in [
        (r#"{"energy_wh": 999}"#, energy),
        (r#"{"energy_wh": 200001}"#, energy),
        (r#"{"duration_s": 299}"#, time),
        (r#"{"duration_s": 86401}"#, time),
    ] {
        let ex = post(&mut h, SESSION_LIMIT, body, "session_limit_outside");
        assert_eq!((ex.status, ex.body.as_str()), (422, refused), "{body}");
        assert_eq!(h.ch.session_limit(), None, "{body}");
    }
    for (body, value) in [
        (r#"{"energy_wh": 1000}"#, LimitValue::EnergyWh(1_000)),
        (r#"{"energy_wh": 200000}"#, LimitValue::EnergyWh(200_000)),
        (r#"{"duration_s": 300}"#, LimitValue::DurationS(300)),
        (r#"{"duration_s": 86400}"#, LimitValue::DurationS(86_400)),
    ] {
        let ex = post(&mut h, SESSION_LIMIT, body, "session_limit_inside");
        assert_eq!(ex.status, 200, "{body}");
        let limit = h.ch.session_limit().map(|v| v.limit.value);
        assert_eq!(limit, Some(value), "{body}");
    }
}

#[test]
fn a_refused_session_limit_leaves_the_one_in_force() {
    let mut h = charging(16_000);
    post(
        &mut h,
        SESSION_LIMIT,
        r#"{"duration_s": 3600}"#,
        "session_limit_duration",
    );
    let before = (h.ch.session_limit(), h.ch.state(h.now).settings_rev);
    assert!(before.0.is_some());
    for (body, status) in [
        (r#"{"energy_wh": 250000}"#, 422),
        (r#"{"duration_s": 299}"#, 422),
        (r#"{"duration_s": 7200, "energy_wh": 10000}"#, 400),
    ] {
        let ex = post(&mut h, SESSION_LIMIT, body, "session_limit_refused");
        assert_eq!(ex.status, status, "{body}");
        assert_eq!(
            (h.ch.session_limit(), h.ch.state(h.now).settings_rev),
            before,
            "{body}"
        );
    }
}

#[test]
fn the_revision_moves_on_set_and_on_clear_and_not_on_a_clear_of_nothing() {
    let mut h = charging(16_000);
    let mut rev = h.ch.state(h.now).settings_rev;
    for (path, body, moves) in [
        (CLEAR_SESSION_LIMIT, "{}", false),
        (SESSION_LIMIT, r#"{"duration_s": 7200}"#, true),
        (CLEAR_SESSION_LIMIT, "{}", true),
        (CLEAR_SESSION_LIMIT, "{}", false),
    ] {
        let ex = post(&mut h, path, body, "session_limit_revision");
        let now = h.ch.state(h.now).settings_rev;
        assert_eq!((ex.status, ex.body), (200, accepted_body(now)), "{path}");
        assert_eq!(now > rev, moves, "{path} {body}: {rev} -> {now}");
        assert_eq!(
            h.ch.session_limit().is_some(),
            path == SESSION_LIMIT,
            "{path}"
        );
        rev = now;
    }
}

// ---- m3-vehicle-data 3.2 ----

/// [`charging`], and the car told these values a second ago.
fn charging_with(values: &[(Quantity, &str)]) -> ChargerHarness {
    let mut h = charging(16_000);
    let now = h.now;
    for (quantity, payload) in values {
        h.vehicle.tells(*quantity, payload, false, now);
    }
    h.advance(1_000);
    h
}

#[test]
fn scenario_eighty_percent() {
    let mut h = charging_with(&[(Quantity::VehicleSoc, "62")]);
    let body = r#"{"soc_pct": 80}"#;
    let ex = post(&mut h, SESSION_LIMIT, body, "session_limit_soc");
    let rev = h.ch.state(h.now).settings_rev;
    assert_eq!((ex.status, ex.body), (200, accepted_body(rev)));
    let body = crate::state::get_state_with_limit(&h, "session_limit_soc").body;
    let want = r#""session_limit":{"target_soc_pct":80,"reached":false}"#;
    assert!(body.contains(want), "{body}");
}

/// For the state of charge, and for a range in the other unit.
#[test]
fn scenario_value_not_available() {
    let mut h = charging_with(&[(Quantity::VehicleRange, "200")]);
    post(
        &mut h,
        SESSION_LIMIT,
        r#"{"energy_wh": 10000}"#,
        "session_limit_energy",
    );
    let before = (h.ch.session_limit(), h.ch.state(h.now).settings_rev);
    for body in [r#"{"soc_pct": 80}"#, r#"{"range_mi": 200}"#] {
        let ex = post(&mut h, SESSION_LIMIT, body, "vehicle_value_unavailable");
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (409, r#"{"error":{"code":"vehicle_value_unavailable"}}"#),
            "{body}"
        );
        assert_eq!(
            (h.ch.session_limit(), h.ch.state(h.now).settings_rev),
            before,
            "{body}"
        );
    }
}

#[test]
fn vehicle_limit_bounds_just_inside_and_outside() {
    let soc = r#"{"error":{"code":"soc_out_of_range","min_pct":1,"max_pct":100}}"#;
    let km = r#"{"error":{"code":"range_out_of_range","min_km":10,"max_km":1000}}"#;
    let mi = r#"{"error":{"code":"range_out_of_range","min_mi":10,"max_mi":1000}}"#;
    let told = [(Quantity::VehicleSoc, "0"), (Quantity::VehicleRange, "0")];
    let mut h = charging_with(&told);
    for (body, refused) in [
        (r#"{"soc_pct": 0}"#, soc),
        (r#"{"soc_pct": 101}"#, soc),
        (r#"{"range_km": 9}"#, km),
        (r#"{"range_km": 1001}"#, km),
        // The bounds come before the unit of the topic.
        (r#"{"range_mi": 9}"#, mi),
        (r#"{"range_mi": 1001}"#, mi),
    ] {
        let ex = post(&mut h, SESSION_LIMIT, body, "vehicle_limit_outside");
        assert_eq!((ex.status, ex.body.as_str()), (422, refused), "{body}");
        assert_eq!(h.ch.session_limit(), None, "{body}");
    }
    for (body, value) in [
        (r#"{"soc_pct": 1}"#, LimitValue::SocPct(1)),
        (r#"{"soc_pct": 100}"#, LimitValue::SocPct(100)),
        (r#"{"range_km": 10}"#, LimitValue::RangeKm(10)),
        (r#"{"range_km": 1000}"#, LimitValue::RangeKm(1_000)),
    ] {
        let ex = post(&mut h, SESSION_LIMIT, body, "vehicle_limit_inside");
        assert_eq!(ex.status, 200, "{body}");
        let limit = h.ch.session_limit().map(|v| v.limit.value);
        assert_eq!(limit, Some(value), "{body}");
    }
}
