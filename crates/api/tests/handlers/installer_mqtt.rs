//! `m2-mqtt-client` tasks 4.1 and 4.2, `m2-measurements-page` 2.2: `installer/mqtt` (strict body, kept/replaced/cleared
//! password, the image mark, the status block), L1, through the [`Rig`] of `installer`.
use api::auth::Access;
use api::mqtt::dispatch::ReadingCells;
use api::mqtt::reconnect::ErrorKind;
use api::mqtt::resource::{
    render_mqtt, render_put_mqtt, stage_mqtt, ConnectionState, MqttView, SessionStatus,
};
use api::route::{Call, InstallerCall};
use config::{decode_mqtt, RecordKey};
use evse_core::charger::{Command, Mode};
use proptest::prelude::*;

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange};
use api::error::ApiError;

const MQTT: &str = "/api/v1/installer/mqtt";
const PASSWORD: &str = "hunter2-broker";
pub const DEVICE_ID: [u8; 3] = [0xa1, 0xb2, 0xc3];

/// A confirmed image, so a PUT is accepted.
pub fn rig() -> Rig {
    let mut rig = Rig::bare(Some(32_000), None);
    rig.config.image_confirmed();
    rig
}

pub fn stored(rig: &Rig) -> config::MqttSettings {
    decode_mqtt(&rig.flash[&(RecordKey::Mqtt as u8)]).expect("a readable MQTT record")
}

fn get_with(rig: &mut Rig, session: SessionStatus, cells: &ReadingCells, now_ms: u64) -> Exchange {
    let ex = rig
        .installer_call("GET", MQTT, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetMqtt(gated), _) = call else {
                panic!("not the MQTT GET")
            };
            gated.open(authorized)?;
            let view = MqttView {
                settings: rig.config.mqtt(),
                session,
                cells,
                now_ms,
                certificate_set: false,
            };
            Ok(exchange(|b| render_mqtt(&view, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", MQTT, &ex);
    ex
}

fn get(rig: &mut Rig) -> Exchange {
    get_with(rig, SessionStatus::new(), &ReadingCells::new(), 0)
}

/// What the firmware's applier does before the PUT is answered (`mqtt::completed`).
pub fn apply(rig: &Rig, cells: &ReadingCells, result: &Result<(), ApiError>) {
    if result.is_ok() {
        cells.mqtt_stored(rig.config.mqtt(), rig.config.vehicle());
    }
}

/// `PUT installer/mqtt` as the glue runs it: router, session, stage, flash writer, verdict, then
/// the stored document. Pushes the `Debug` of the call and of the opened update to `debug`.
fn put(rig: &mut Rig, body: &str, flash_ok: bool, debug: &mut Vec<String>) -> Exchange {
    let staged = rig.installer_call("PUT", MQTT, body, |rig, call, authorized| {
        debug.push(format!("{call:?}"));
        let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
            panic!("not the MQTT PUT")
        };
        let update = gated.open(authorized)?;
        debug.push(format!("{update:?}"));
        rig.mqtt_results.clear();
        stage_mqtt(&mut rig.config, rig.slots, update, DEVICE_ID)
    });
    let result = staged.and_then(|()| {
        rig.flash_all(flash_ok);
        rig.mqtt_results.pop().expect("one verdict")
    });
    let view = MqttView {
        settings: rig.config.mqtt(),
        session: SessionStatus::new(),
        cells: &ReadingCells::new(),
        now_ms: 0,
        certificate_set: false,
    };
    let ex = exchange(|b| render_put_mqtt(result, &view, b));
    assert_declared("PUT", MQTT, &ex);
    ex
}

fn doc(extra: &str) -> String {
    format!(
        r#"{{"enabled":true,"host":"broker.lan","port":1883,"protocol":"5","client_id":"nova-garage","user":"nova","base_topic":"nova/garage"{extra}}}"#
    )
}

/// MQTT on, with a password.
pub fn with_password(rig: &mut Rig) {
    let mut debug = Vec::new();
    let ex = put(
        rig,
        &doc(&format!(r#","password":"{PASSWORD}""#)),
        true,
        &mut debug,
    );
    assert_eq!(ex.status, 200, "{}", ex.body);
}

/// MQTT turned off, its other settings kept.
pub fn turn_off(rig: &mut Rig) {
    let off = doc("").replace(r#""enabled":true"#, r#""enabled":false"#);
    let ex = put(rig, &off, true, &mut Vec::new());
    assert_eq!(ex.status, 200, "{}", ex.body);
}

fn invalid_field_body(field: &str, rule: Option<(u32, u32)>) -> String {
    match rule {
        Some((min, max)) => format!(
            r#"{{"error":{{"code":"invalid_field","field":"{field}","min":{min},"max":{max}}}}}"#
        ),
        None => format!(r#"{{"error":{{"code":"invalid_field","field":"{field}"}}}}"#),
    }
}

#[test]
fn scenario_read_with_a_password_stored() {
    let mut rig = rig();
    with_password(&mut rig);
    let ex = get(&mut rig);
    sample("InstallerMqtt", "password_stored", &ex);
    assert_eq!(ex.status, 200);
    assert!(ex.body.contains(r#""password_set":true"#), "{}", ex.body);
    assert!(!ex.body.contains(PASSWORD));
    assert!(!ex.body.contains(r#""password""#));
}

#[test]
fn scenario_no_installer_session() {
    let mut rig = rig();
    with_password(&mut rig);
    let req = crate::samples::request("GET", MQTT, "");
    let Ok(Call::Installer(InstallerCall::GetMqtt(_), access)) = crate::samples::route(&req) else {
        panic!("not the MQTT GET")
    };
    for header in [None, Some(&b"Bearer nope"[..])] {
        let e = rig
            .auth
            .authorize(access, header, rig.now())
            .expect_err("refused");
        let ex = error_exchange(e);
        assert_declared("GET", MQTT, &ex);
        assert_eq!(ex.status, 401);
        assert!(
            !ex.body.contains("broker.lan"),
            "nothing about the settings"
        );
    }
    // The same for the PUT.
    let body = doc("");
    let req = crate::samples::request("PUT", MQTT, &body);
    let Ok(Call::Installer(InstallerCall::PutMqtt(_), _)) = crate::samples::route(&req) else {
        panic!("not the MQTT PUT")
    };
    // An unclaimed unit: 409 pin_not_set.
    let mut unclaimed = Rig::boot(Default::default());
    let e = unclaimed
        .auth
        .authorize(Access::SESSION, None, unclaimed.now())
        .expect_err("refused");
    let ex = error_exchange(e);
    assert_declared("GET", MQTT, &ex);
    assert_eq!(ex.status, 409);
}

#[test]
fn scenario_status_during_an_upload() {
    let mut rig = rig();
    let session = SessionStatus {
        state: ConnectionState::Yielded,
        last_error: None,
        connected_since_ms: Some(500),
        commands_refused: true,
        vehicle_refused: 0,
    };
    let ex = get_with(&mut rig, session, &ReadingCells::new(), 21_000);
    sample("InstallerMqtt", "yielded", &ex);
    assert!(ex.body.contains(r#""state":"yielded""#), "{}", ex.body);
    // The session is not up: no uptime and no refused command topic is claimed.
    assert!(
        ex.body.contains(r#""commands_refused":false"#),
        "{}",
        ex.body
    );
    assert!(
        ex.body.contains(r#""connected_for_ms":null"#),
        "{}",
        ex.body
    );
}

#[test]
fn status_names_every_state_and_every_error() {
    let mut rig = rig();
    let states = [
        (ConnectionState::Disabled, "disabled"),
        (ConnectionState::WaitingNetwork, "waiting_network"),
        (ConnectionState::Connecting, "connecting"),
        (ConnectionState::Connected, "connected"),
        (ConnectionState::Backoff, "backoff"),
        (ConnectionState::Yielded, "yielded"),
    ];
    let errors = [
        (ErrorKind::Dns, "dns"),
        (ErrorKind::Tcp, "tcp"),
        (ErrorKind::Timeout, "timeout"),
        (ErrorKind::RefusedAuth, "refused_auth"),
        (ErrorKind::Refused, "refused"),
        (ErrorKind::Protocol, "protocol"),
        (ErrorKind::NoMemory, "no_memory"),
        (ErrorKind::TlsCertificate, "tls_certificate"),
        (ErrorKind::TlsHandshake, "tls_handshake"),
        (ErrorKind::ClockNotSet, "clock_not_set"),
    ];
    let cells = ReadingCells::new();
    for (state, name) in states {
        let session = SessionStatus {
            state,
            ..SessionStatus::new()
        };
        let ex = get_with(&mut rig, session, &cells, 1_000);
        assert!(ex.body.contains(&format!(r#""state":"{name}""#)), "{name}");
        assert!(ex.body.contains(r#""last_error":null"#));
    }
    for (error, name) in errors {
        let session = SessionStatus {
            state: ConnectionState::Backoff,
            last_error: Some((error, 400)),
            ..SessionStatus::new()
        };
        let ex = get_with(&mut rig, session, &cells, 1_000);
        sample("InstallerMqtt", name, &ex);
        let want = format!(r#""last_error":"{name}","last_error_age_ms":600"#);
        assert!(ex.body.contains(&want), "{}", ex.body);
    }
    // Uptime of a connected session, and the dropped counts.
    let session = SessionStatus {
        state: ConnectionState::Connected,
        connected_since_ms: Some(200),
        ..SessionStatus::new()
    };
    (0..3).for_each(|_| cells.count_oversized());
    let ex = get_with(&mut rig, session, &cells, 1_000);
    sample("InstallerMqtt", "connected", &ex);
    assert!(ex.body.contains(r#""connected_for_ms":800"#), "{}", ex.body);
    assert!(
        ex.body
            .contains(r#""dropped":{"retained":0,"unknown_topic":0,"oversized":3}"#),
        "{}",
        ex.body
    );
}

#[test]
fn read_before_any_write_shows_the_defaults() {
    let mut rig = rig();
    let ex = get(&mut rig);
    sample("InstallerMqtt", "defaults", &ex);
    assert!(ex.body.contains(r#""enabled":false"#), "{}", ex.body);
    assert!(ex.body.contains(r#""port":1883"#));
    assert!(ex.body.contains(r#""protocol":"5""#));
    assert!(ex.body.contains(r#""password_set":false"#));
}

#[test]
fn scenario_password_kept() {
    let mut rig = rig();
    with_password(&mut rig);
    let mut debug = Vec::new();
    let body = doc("").replace("nova/garage", "nova/car");
    let ex = put(&mut rig, &body, true, &mut debug);
    sample("InstallerMqtt", "password_kept", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""base_topic":"nova/car""#));
    assert!(ex.body.contains(r#""password_set":true"#));
    let s = stored(&rig);
    assert_eq!(s.password.expose(), PASSWORD.as_bytes());
    assert_eq!(s.base_topic.as_str(), "nova/car");
    assert!(!ex.body.contains(PASSWORD));
}

#[test]
fn password_replaced_and_cleared() {
    let mut rig = rig();
    with_password(&mut rig);
    let mut debug = Vec::new();
    let ex = put(
        &mut rig,
        &doc(r#","password":"second-secret""#),
        true,
        &mut debug,
    );
    assert_eq!(ex.status, 200);
    assert_eq!(stored(&rig).password.expose(), b"second-secret");
    assert!(!ex.body.contains("second-secret"));
    // An empty string clears it; with no user the document is valid again.
    let cleared = doc(r#","password":"""#).replace(r#""user":"nova""#, r#""user":"""#);
    let ex = put(&mut rig, &cleared, true, &mut debug);
    sample("InstallerMqtt", "password_cleared", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""password_set":false"#));
    assert!(!stored(&rig).password.is_set());
}

#[test]
fn scenario_kept_password_without_a_user() {
    let mut rig = rig();
    with_password(&mut rig);
    let mut debug = Vec::new();
    let no_user = doc("").replace(r#""user":"nova""#, r#""user":"""#);
    let ex = put(&mut rig, &no_user, true, &mut debug);
    sample("InstallerMqtt", "password_needs_user", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (422, invalid_field_body("password", None).as_str())
    );
    assert_eq!(stored(&rig).password.expose(), PASSWORD.as_bytes());
}

#[test]
fn an_empty_client_id_gets_the_default_and_the_protocol_is_stored() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let body = doc("")
        .replace(r#""client_id":"nova-garage""#, r#""client_id":"""#)
        .replace(r#""protocol":"5""#, r#""protocol":"3.1.1""#);
    let ex = put(&mut rig, &body, true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(
        ex.body.contains(r#""client_id":"nova-a1b2c3""#),
        "{}",
        ex.body
    );
    assert!(ex.body.contains(r#""protocol":"3.1.1""#));
    assert_eq!(stored(&rig).protocol.as_str(), "3.1.1");
}

#[test]
fn other_field_rules_name_their_field() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let cases = [
        (
            doc("").replace(r#""protocol":"5""#, r#""protocol":"4""#),
            "protocol",
        ),
        (doc("").replace(r#""port":1883"#, r#""port":0"#), "port"),
        (doc("").replace(r#""port":1883"#, r#""port":70000"#), "port"),
        (doc("").replace("broker.lan", "broker.local"), "host"),
        (
            doc("").replace(r#""client_id":"nova-garage""#, r#""client_id":"a b""#),
            "client_id",
        ),
        (
            doc("").replace(r#""base_topic":"nova/garage""#, r#""base_topic":"""#),
            "base_topic",
        ),
        (
            doc("").replace("nova/garage", "homeassistant"),
            "base_topic",
        ),
        (doc("").replace("nova/garage", "nova/set"), "base_topic"),
        (
            doc(r#","password":"x""#).replace(r#""user":"nova""#, r#""user":"""#),
            "password",
        ),
    ];
    for (body, field) in cases {
        let ex = put(&mut rig, &body, true, &mut debug);
        assert_eq!(ex.status, 422, "{field}: {}", ex.body);
        assert!(
            ex.body.contains(&format!(r#""field":"{field}""#)),
            "{}",
            ex.body
        );
    }
    assert!(!rig.flash(true), "nothing stored");
}

#[test]
fn scenario_malformed_body() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let cases = [
        "not json".to_string(),
        "{}".to_string(),
        doc(r#","extra":1"#),
        doc(r#","password":null"#),
        doc(r#","password":5"#),
        doc(r#","home_assistant":null"#),
        doc(r#","accept_commands":1"#),
        doc("").replace(r#""enabled":true"#, r#""enabled":"yes""#),
        doc("").replace(r#""host":"broker.lan","#, ""),
        doc("").replace(r#""port":1883"#, r#""port":-1"#),
        format!("{} ", doc("")) + "{}",
    ];
    for body in cases {
        let ex = put(&mut rig, &body, true, &mut debug);
        sample("InstallerMqtt", "invalid_body", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (400, r#"{"error":{"code":"invalid_body"}}"#),
            "{body}"
        );
    }
    assert!(!rig.flash(true), "nothing stored");
}

#[test]
fn scenario_before_the_image_mark() {
    let mut rig = Rig::bare(Some(32_000), None);
    let mut debug = Vec::new();
    let ex = put(&mut rig, &doc(""), true, &mut debug);
    sample("InstallerMqtt", "image_not_confirmed", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"image_not_confirmed"}}"#)
    );
    assert!(!rig.config.writes_wait_for_mark(), "nothing queued");
    assert!(!rig.flash(true), "nothing stored");
    assert!(!rig.flash.contains_key(&(RecordKey::Mqtt as u8)));
    rig.config.image_confirmed();
    let ex = put(&mut rig, &doc(""), true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
}

#[test]
fn storage_failure_changes_nothing_and_busy_is_503() {
    let mut rig = rig();
    with_password(&mut rig);
    let before = stored(&rig);
    let mut debug = Vec::new();
    let ex = put(
        &mut rig,
        &doc("").replace("nova-garage", "nova-car"),
        false,
        &mut debug,
    );
    sample("InstallerMqtt", "storage_error", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(stored(&rig), before);
    assert_eq!(
        rig.config.mqtt(),
        &before,
        "the running settings are unchanged"
    );
    // A job still staged: 503 busy, nothing queued behind it.
    let staged = rig.installer_call("PUT", MQTT, &doc(""), |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
            panic!("not the MQTT PUT")
        };
        stage_mqtt(
            &mut rig.config,
            rig.slots,
            gated.open(authorized)?,
            DEVICE_ID,
        )
    });
    assert_eq!(staged, Ok(()));
    let ex = put(&mut rig, &doc(""), true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    rig.flash_all(true);
    // During a factory reset.
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    let ex = put(&mut rig, &doc(""), true, &mut debug);
    assert_eq!(ex.status, 503);
    drop(hold);
    rig.config.factory_reset(rig.now());
    let ex = put(&mut rig, &doc(""), true, &mut debug);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
}

#[test]
fn secret_guard_no_body_or_debug_output_contains_the_password() {
    let mut rig = rig();
    let mut out = Vec::new();
    let new_secret = "s3cr3t-replacement";
    let mut bodies = Vec::new();
    bodies.push(put(
        &mut rig,
        &doc(&format!(r#","password":"{PASSWORD}""#)),
        true,
        &mut out,
    ));
    bodies.push(get(&mut rig));
    bodies.push(put(&mut rig, &doc(""), true, &mut out));
    // A refused document that carries a secret: invalid topic, wrong shape, flash failure.
    let refused =
        doc(&format!(r#","password":"{new_secret}""#)).replace("broker.lan", "broker.local");
    bodies.push(put(&mut rig, &refused, true, &mut out));
    bodies.push(put(
        &mut rig,
        &doc(&format!(r#","password":"{new_secret}","x":1"#)),
        true,
        &mut out,
    ));
    bodies.push(put(
        &mut rig,
        &doc(&format!(r#","password":"{new_secret}""#)),
        false,
        &mut out,
    ));
    bodies.push(get(&mut rig));
    assert_eq!(stored(&rig).password.expose(), PASSWORD.as_bytes());
    out.extend(bodies.iter().map(|ex| ex.body.clone()));
    out.push(format!("{:?}", rig.config));
    out.push(format!("{:?}", rig.config.mqtt()));
    out.push(format!("{:?}", rig.applier));
    assert!(out.iter().any(|o| o.contains("password_set")));
    for o in &out {
        assert!(!o.contains(PASSWORD) && !o.contains(new_secret), "{o}");
    }
}

#[test]
fn the_widest_document_fits_its_buffer() {
    // Every setting at its bound, the user name escaped, every time at its widest.
    let mut rig = rig();
    let mut debug = Vec::new();
    let body = doc("")
        .replace(
            "broker.lan",
            &format!("{}.{}", "h".repeat(30), "h".repeat(33)),
        )
        .replace("nova/garage", &"b".repeat(32))
        .replace(
            r#""user":"nova""#,
            &format!(r#""user":"{}""#, r"\u0001".repeat(32)),
        );
    let ex = put(&mut rig, &body, true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    let session = SessionStatus {
        state: ConnectionState::WaitingNetwork,
        last_error: Some((ErrorKind::RefusedAuth, 0)),
        connected_since_ms: Some(0),
        commands_refused: false,
        vehicle_refused: 0,
    };
    let ex = get_with(&mut rig, session, &ReadingCells::new(), u64::MAX);
    // The three counters stay at 1 digit (u32::MAX would add 27 B).
    assert_eq!(ex.status, 200);
    assert!(ex.body.len() < 1792, "{} B: {}", ex.body.len(), ex.body);
}

/// A kept password without a user is a 422 only when nothing else refuses first: the image mark
/// (409) and a job still staged (503) win.
#[test]
fn a_kept_password_without_a_user_is_refused_after_the_other_refusals() {
    let mut rig = rig();
    with_password(&mut rig);
    let no_user = doc("").replace(r#""user":"nova""#, r#""user":"""#);
    let mut debug = Vec::new();
    // A job already staged: 503 busy.
    rig.installer_call("PUT", MQTT, &doc(""), |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
            panic!("not the MQTT PUT")
        };
        stage_mqtt(
            &mut rig.config,
            rig.slots,
            gated.open(authorized)?,
            DEVICE_ID,
        )
    })
    .expect("staged");
    let ex = put(&mut rig, &no_user, true, &mut debug);
    assert_eq!(ex.body, r#"{"error":{"code":"busy"}}"#);
    rig.flash_all(true);
    // Before the image mark: 409.
    let mut fresh = Rig::boot(rig.flash.clone());
    assert!(fresh.config.mqtt().password.is_set());
    let ex = put(&mut fresh, &no_user, true, &mut debug);
    assert_eq!(ex.body, r#"{"error":{"code":"image_not_confirmed"}}"#);
}

#[test]
fn scenario_topics_sent_to_the_mqtt_resource() {
    let mut rig = rig();
    let mut debug = Vec::new();
    for extra in [
        r#","grid_power_topic":"meter/power""#,
        r#","grid_current_l1_topic":"""#,
        r#","grid_current_l2_topic":"""#,
        r#","grid_current_l3_topic":"""#,
        r#","grid_voltage_topic":"""#,
        r#","grid_power_limit_topic":"""#,
        r#","use_retained":true"#,
    ] {
        let ex = put(&mut rig, &doc(extra), true, &mut debug);
        sample("InstallerMqtt", "topics_refused", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (400, r#"{"error":{"code":"invalid_body"}}"#),
            "{extra}"
        );
    }
    assert!(!rig.flash(true), "nothing stored");
}

#[test]
fn scenario_base_topic_above_a_stored_topic() {
    let mut rig = rig();
    crate::installer_measurements::store(
        &mut rig,
        &crate::installer_measurements::topics([("grid_power_topic", "home/meter/power")]),
    );
    let before = stored(&rig);
    let mut debug = Vec::new();
    let body = doc("").replace("nova/garage", "home/meter");
    let ex = put(&mut rig, &body, true, &mut debug);
    sample("InstallerMqtt", "base_topic_above_topic", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (422, invalid_field_body("base_topic", None).as_str())
    );
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), before);
}

// ---- m3-mqtt-discovery 1.2: the options and the refused command topic ----

fn options_in(body: &str, home_assistant: bool, accept_commands: bool) -> bool {
    body.contains(&format!(
        r#""home_assistant":{home_assistant},"accept_commands":{accept_commands},"#
    ))
}

/// PUT both options and check the 200 answer and the record.
fn put_options(rig: &mut Rig, name: &str, home_assistant: bool, accept_commands: bool) {
    let body = doc(&format!(
        r#","home_assistant":{home_assistant},"accept_commands":{accept_commands}"#
    ));
    let ex = put(rig, &body, true, &mut Vec::new());
    sample("InstallerMqtt", name, &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(
        options_in(&ex.body, home_assistant, accept_commands),
        "{}",
        ex.body
    );
    let s = stored(rig);
    assert_eq!(
        (s.home_assistant, s.accept_commands),
        (home_assistant, accept_commands)
    );
}

#[test]
fn scenario_options_stored() {
    let mut rig = rig();
    assert!(options_in(&get(&mut rig).body, false, false));
    put_options(&mut rig, "options_stored", true, false);
    assert!(options_in(&get(&mut rig).body, true, false));
}

#[test]
fn scenario_options_omitted() {
    let mut rig = rig();
    put_options(&mut rig, "both_options", true, true);
    let ex = put(&mut rig, &doc(""), true, &mut Vec::new());
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(options_in(&ex.body, true, true), "{}", ex.body);
    // Each one is kept on its own.
    for (extra, expected) in [
        (r#","home_assistant":false"#, (false, true)),
        (r#","accept_commands":false"#, (false, false)),
        (r#","home_assistant":true"#, (true, false)),
    ] {
        let ex = put(&mut rig, &doc(extra), true, &mut Vec::new());
        assert_eq!(ex.status, 200, "{}", ex.body);
        let s = stored(&rig);
        assert_eq!((s.home_assistant, s.accept_commands), expected, "{extra}");
    }
}

#[test]
fn scenario_commands_without_home_assistant() {
    let mut rig = rig();
    put_options(&mut rig, "commands_only", false, true);
}

/// The status as the MQTT task reports it while connected.
fn connected_status(rig: &mut Rig, commands_refused: bool) -> Exchange {
    let session = SessionStatus {
        state: ConnectionState::Connected,
        last_error: commands_refused.then_some((ErrorKind::Refused, 600)),
        connected_since_ms: Some(100),
        commands_refused,
        vehicle_refused: 0,
    };
    get_with(rig, session, &ReadingCells::new(), 1_000)
}

#[test]
fn scenario_access_rules_of_the_broker() {
    let mut rig = rig();
    let ex = connected_status(&mut rig, true);
    sample("InstallerMqtt", "commands_refused", &ex);
    for field in [
        r#""state":"connected""#,
        r#""last_error":"refused""#,
        r#""commands_refused":true"#,
    ] {
        assert!(ex.body.contains(field), "{field}: {}", ex.body);
    }
}

#[test]
fn scenario_rules_corrected() {
    let mut rig = rig();
    let ex = connected_status(&mut rig, false);
    sample("InstallerMqtt", "rules_corrected", &ex);
    assert!(
        ex.body.contains(r#""commands_refused":false"#),
        "{}",
        ex.body
    );
}

// ---- m3-settings-by-subject 2.6 (D11, I5): the password goes where it was typed for ------------

/// [`doc`] for a broker at another address.
fn doc_at(host: &str, port: u16, extra: &str) -> String {
    doc(extra)
        .replace("broker.lan", host)
        .replace("1883", &port.to_string())
}

/// Nothing stored, nothing on its way to flash, and the settings in force are the old ones.
fn assert_unchanged(rig: &mut Rig, before: &Rig) {
    assert_eq!(rig.flash, before.flash);
    assert_eq!(rig.config.mqtt(), before.config.mqtt());
    let now = rig.now();
    assert!(rig.config.poll_write(now).is_none(), "a write is staged");
}

#[test]
fn scenario_another_broker_without_the_password() {
    let mut claimed = rig();
    with_password(&mut claimed);
    let mut open = claimed.with_every_page_open();
    open.config.image_confirmed();
    let mut debug = Vec::new();
    for rig in [&mut claimed, &mut open] {
        let before = Rig::boot(rig.flash.clone());
        for (host, port) in [
            ("evil.lan", 1883),
            ("broker.lan", 1884),
            ("evil.lan", 1884),
            // Compared as it is written.
            ("Broker.lan", 1883),
        ] {
            // Twice: a refused address is not the one in force.
            for _ in 0..2 {
                let ex = put(rig, &doc_at(host, port, ""), true, &mut debug);
                assert_eq!(
                    (ex.status, ex.body.as_str()),
                    (422, invalid_field_body("password", None).as_str()),
                    "{host}:{port}"
                );
                sample("InstallerMqtt", "password_other_broker", &ex);
                assert_unchanged(rig, &before);
            }
        }
        // The address in force still keeps it.
        let ex = put(rig, &doc(""), true, &mut debug);
        assert_eq!(ex.status, 200, "{}", ex.body);
        assert_eq!(stored(rig).password.expose(), PASSWORD.as_bytes());
    }
    assert!(debug.iter().all(|shown| !shown.contains(PASSWORD)));
}

#[test]
fn another_broker_with_a_password_or_without_one() {
    let mut debug = Vec::new();
    let mut rig = rig();
    with_password(&mut rig);
    let typed = doc_at("other.lan", 8883, r#","password":"second-secret""#);
    let ex = put(&mut rig, &typed, true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert_eq!(stored(&rig).password.expose(), b"second-secret");
    // Back to the first address: the password was typed for the second.
    let back = put(&mut rig, &doc(""), true, &mut debug);
    assert_eq!(back.status, 422);
    // Cleared with the address, and then there is nothing to ask for any more.
    let cleared = doc_at("third.lan", 1883, r#","password":"""#);
    let ex = put(&mut rig, &cleared, true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    let ex = put(&mut rig, &doc_at("fourth.lan", 1885, ""), true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    let s = stored(&rig);
    assert_eq!((s.host.as_str(), s.port), ("fourth.lan", 1885));
    assert!(!s.password.is_set());
}

/// The 503 and the 409 come first, as for the rule on the user.
#[test]
fn another_broker_is_refused_after_the_other_refusals() {
    let mut first = rig();
    with_password(&mut first);
    let moved = doc_at("evil.lan", 1883, "");
    // A restart: the image mark is not set yet.
    let mut rig = Rig::boot(first.flash.clone());
    let ex = put(&mut rig, &moved, true, &mut Vec::new());
    assert!(ex.body.contains("image_not_confirmed"), "{}", ex.body);
    rig.config.image_confirmed();
    rig.installer_call("PUT", MQTT, &doc(""), |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
            panic!("not the MQTT PUT")
        };
        stage_mqtt(
            &mut rig.config,
            rig.slots,
            gated.open(authorized)?,
            DEVICE_ID,
        )
    })
    .expect("staged");
    let ex = put(&mut rig, &moved, true, &mut Vec::new());
    assert!(ex.body.contains("busy"), "{}", ex.body);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    /// I5, whatever is put and whatever flash does: a stored password is with the address of the PUT
    /// that carried it.
    #[test]
    fn a_stored_password_stays_with_its_address(
        puts in proptest::collection::vec(
            (0usize..2, 1883u16..1885, proptest::option::of(0usize..3), any::<bool>()),
            1..12,
        ),
    ) {
        let mut rig = rig();
        let mut typed_for = None;
        for (host, port, password, flash_ok) in puts {
            let host = ["a.lan", "b.lan"][host];
            let secret = password.map(|n| ["", "first", "second"][n]);
            let field = secret.map_or(String::new(), |s| format!(r#","password":"{s}""#));
            let ex = put(&mut rig, &doc_at(host, port, &field), flash_ok, &mut Vec::new());
            if ex.status == 200 {
                if let Some(secret) = secret {
                    typed_for = (!secret.is_empty()).then_some((secret, host, port));
                }
            } else {
                prop_assert!(!flash_ok || ex.status == 422, "{}", ex.body);
            }
            let s = rig.config.mqtt();
            match typed_for {
                Some((secret, host, port)) => {
                    prop_assert_eq!(s.password.expose(), secret.as_bytes());
                    prop_assert_eq!((s.host.as_str(), s.port), (host, port));
                }
                None => prop_assert!(!s.password.is_set()),
            }
        }
    }
}
