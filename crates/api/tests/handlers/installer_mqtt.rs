//! `m2-mqtt-client` tasks 4.1 and 4.2: `installer/mqtt` (strict body, kept/replaced/cleared
//! password, the image mark, the status block), L1, through the [`Rig`] of `installer`.
use api::mqtt::dispatch::{dispatch, ReadingCells, SessionRx};
use api::mqtt::reconnect::ErrorKind;
use api::mqtt::resource::{
    render_mqtt, render_put_mqtt, stage_mqtt, ConnectionState, MqttView, SessionStatus,
};
use api::route::Call;
use config::{decode_mqtt, RecordKey};
use evse_core::charger::{Command, Mode};
use evse_core::measurement::Quantity;

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, sample, Exchange};

const MQTT: &str = "/api/v1/installer/mqtt";
const PASSWORD: &str = "hunter2-broker";
const DEVICE_ID: [u8; 3] = [0xa1, 0xb2, 0xc3];

/// A confirmed image, so a PUT is accepted.
fn rig() -> Rig {
    let mut rig = Rig::bare(Some(32_000), None);
    rig.config.image_confirmed();
    rig
}

fn stored(rig: &Rig) -> config::MqttSettings {
    decode_mqtt(&rig.flash[&(RecordKey::Mqtt as u8)]).expect("a readable MQTT record")
}

const L1: [(&str, Quantity); 1] = [("meter/l1", Quantity::GridCurrentL1)];

/// A message of a session with the option `use_retained`, received at `at_ms`.
fn receive(cells: &ReadingCells, use_retained: bool, value: &str, retain: bool, at_ms: u64) {
    let mut rx = SessionRx::new(cells.rev(), use_retained);
    dispatch(
        cells,
        &mut rx,
        &L1,
        "meter/l1",
        value.as_bytes(),
        retain,
        at_ms,
    );
}

fn cells_with_l1(value: &str, received_at_ms: u64) -> ReadingCells {
    let cells = ReadingCells::new();
    receive(&cells, false, value, false, received_at_ms);
    cells
}

fn get_with(rig: &mut Rig, session: SessionStatus, cells: &ReadingCells, now_ms: u64) -> Exchange {
    let ex = rig
        .installer_call("GET", MQTT, "", |rig, call, authorized| {
            let Call::GetInstallerMqtt(gated) = call else {
                panic!("not the MQTT GET")
            };
            gated.open(authorized)?;
            let view = MqttView {
                settings: rig.config.mqtt(),
                session,
                cells,
                now_ms,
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

/// `PUT installer/mqtt` as the glue runs it: router, session, stage, flash writer, verdict, then
/// the stored document. Pushes the `Debug` of the call and of the opened update to `debug`.
fn put(rig: &mut Rig, body: &str, flash_ok: bool, debug: &mut Vec<String>) -> Exchange {
    let staged = rig.installer_call("PUT", MQTT, body, |rig, call, authorized| {
        debug.push(format!("{call:?}"));
        let Call::PutInstallerMqtt(gated) = call else {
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
    };
    let ex = exchange(|b| render_put_mqtt(result, &view, b));
    assert_declared("PUT", MQTT, &ex);
    ex
}

/// A full PUT document; `extra` is appended inside the object (each part starts with a comma).
fn doc(extra: &str) -> String {
    format!(
        r#"{{"enabled":true,"host":"broker.lan","port":1883,"protocol":"5","client_id":"nova-garage","user":"nova","base_topic":"nova/garage","grid_power_topic":"meter/power","grid_current_l1_topic":"meter/l1","grid_current_l2_topic":"","grid_current_l3_topic":"","grid_voltage_topic":"meter/volts"{extra}}}"#
    )
}

fn with_password(rig: &mut Rig) {
    let mut debug = Vec::new();
    let ex = put(
        rig,
        &doc(&format!(r#","password":"{PASSWORD}""#)),
        true,
        &mut debug,
    );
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
fn scenario_reading_shown_with_its_age() {
    let mut rig = rig();
    let cells = cells_with_l1("12", 10_000);
    let ex = get_with(&mut rig, SessionStatus::new(), &cells, 13_000);
    sample("InstallerMqtt", "reading_with_age", &ex);
    assert!(
        ex.body
            .contains(r#""grid_current_l1":{"value_milli":12000,"age_ms":3000,"retained":false}"#),
        "{}",
        ex.body
    );
    // Quantities nothing arrived for are null.
    assert!(ex.body.contains(r#""grid_power":null"#), "{}", ex.body);
}

#[test]
fn scenario_retained_reading_marked() {
    let mut rig = rig();
    // The option is stored on first, so the sample shows it next to the retained reading.
    let mut debug = Vec::new();
    let stored_on = put(&mut rig, &doc(r#","use_retained":true"#), true, &mut debug);
    assert_eq!(stored_on.status, 200, "{}", stored_on.body);
    let cells = ReadingCells::new();
    receive(&cells, true, "12", true, 10_000);
    let ex = get_with(&mut rig, SessionStatus::new(), &cells, 13_000);
    sample("InstallerMqtt", "retained_reading", &ex);
    assert!(ex.body.contains(r#""use_retained":true"#), "{}", ex.body);
    // `age_ms` is the age of the receipt; the mark says it is not the age of the measurement.
    assert!(
        ex.body
            .contains(r#""grid_current_l1":{"value_milli":12000,"age_ms":3000,"retained":true}"#),
        "{}",
        ex.body
    );
    // A live message replaces it and clears the mark.
    receive(&cells, true, "13", false, 14_000);
    let ex = get_with(&mut rig, SessionStatus::new(), &cells, 15_000);
    assert!(
        ex.body
            .contains(r#""grid_current_l1":{"value_milli":13000,"age_ms":1000,"retained":false}"#),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_retained_option_stored_and_shown() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let ex = put(&mut rig, &doc(r#","use_retained":true"#), true, &mut debug);
    sample("InstallerMqtt", "retained_option_on", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""use_retained":true"#), "{}", ex.body);
    assert!(stored(&rig).use_retained);
    let ex = get(&mut rig);
    assert!(ex.body.contains(r#""use_retained":true"#), "{}", ex.body);
}

#[test]
fn scenario_retained_option_omitted() {
    let mut rig = rig();
    let mut debug = Vec::new();
    put(&mut rig, &doc(r#","use_retained":true"#), true, &mut debug);
    assert!(stored(&rig).use_retained);
    // A client that does not know the option turns it off rather than keeping it silently.
    let ex = put(&mut rig, &doc(""), true, &mut debug);
    sample("InstallerMqtt", "retained_option_omitted", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""use_retained":false"#), "{}", ex.body);
    assert!(!stored(&rig).use_retained);
    // A non-boolean is a 400.
    let ex = put(&mut rig, &doc(r#","use_retained":"yes""#), true, &mut debug);
    assert_eq!(ex.status, 400, "{}", ex.body);
}

#[test]
fn a_refused_payload_shows_its_error_and_never_the_old_value() {
    let mut rig = rig();
    let cells = cells_with_l1("12", 1_000);
    receive(&cells, false, "unavailable", false, 2_000);
    let ex = get_with(&mut rig, SessionStatus::new(), &cells, 2_500);
    sample("InstallerMqtt", "reading_error", &ex);
    assert!(
        ex.body.contains(
            r#""grid_current_l1":{"error":"not_a_number","age_ms":500,"retained":false}"#
        ),
        "{}",
        ex.body
    );
    assert!(!ex.body.contains("value_milli"), "{}", ex.body);
}

#[test]
fn scenario_no_installer_session() {
    let mut rig = rig();
    with_password(&mut rig);
    let req = crate::samples::request("GET", MQTT, "");
    let Ok(call @ Call::GetInstallerMqtt(_)) = crate::samples::route(&req) else {
        panic!("not the MQTT GET")
    };
    assert_eq!(call.access(), api::route::Access::Installer);
    for header in [None, Some(&b"Bearer nope"[..])] {
        let e = rig.auth.authorize(header, rig.now()).expect_err("refused");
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
    let Ok(call @ Call::PutInstallerMqtt(_)) = crate::samples::route(&req) else {
        panic!("not the MQTT PUT")
    };
    assert_eq!(call.access(), api::route::Access::Installer);
    // An unclaimed unit: 409 pin_not_set.
    let mut unclaimed = Rig::boot(Default::default());
    let e = unclaimed
        .auth
        .authorize(None, unclaimed.now())
        .expect_err("refused");
    let ex = error_exchange(e);
    assert_declared("GET", MQTT, &ex);
    assert_eq!(ex.status, 409);
}

#[test]
fn scenario_status_during_an_upload() {
    let mut rig = rig();
    let cells = cells_with_l1("12", 1_000);
    let session = SessionStatus {
        state: ConnectionState::Yielded,
        last_error: None,
        connected_since_ms: Some(500),
    };
    let ex = get_with(&mut rig, session, &cells, 21_000);
    sample("InstallerMqtt", "yielded", &ex);
    assert!(ex.body.contains(r#""state":"yielded""#), "{}", ex.body);
    assert!(
        ex.body.contains(r#""value_milli":12000,"age_ms":20000"#),
        "{}",
        ex.body
    );
    // The session is not up: no uptime is claimed.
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
fn a_reading_from_the_future_has_age_zero() {
    let mut rig = rig();
    let cells = cells_with_l1("1", 5_000);
    let ex = get_with(&mut rig, SessionStatus::new(), &cells, 4_000);
    assert!(ex.body.contains(r#""age_ms":0"#), "{}", ex.body);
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
    let body = doc("").replace("broker.lan", "other.lan");
    let ex = put(&mut rig, &body, true, &mut debug);
    sample("InstallerMqtt", "password_kept", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""host":"other.lan""#));
    assert!(ex.body.contains(r#""password_set":true"#));
    let s = stored(&rig);
    assert_eq!(s.password.expose(), PASSWORD.as_bytes());
    assert_eq!(s.host.as_str(), "other.lan");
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
fn a_kept_password_without_a_user_is_refused() {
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
fn scenario_invalid_topic() {
    let mut rig = rig();
    with_password(&mut rig);
    let before = stored(&rig);
    let mut debug = Vec::new();
    let body = doc("").replace("meter/l1", "meter/#");
    let ex = put(&mut rig, &body, true, &mut debug);
    sample("InstallerMqtt", "invalid_topic", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            invalid_field_body("grid_current_l1_topic", None).as_str()
        )
    );
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), before);
    // Over its bound: 422 with the length bounds; far beyond the bound: 400.
    let long = "a".repeat(53);
    let ex = put(
        &mut rig,
        &doc("").replace("meter/l1", &long),
        true,
        &mut debug,
    );
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            invalid_field_body("grid_current_l1_topic", Some((0, 52))).as_str()
        )
    );
    let huge = "a".repeat(200);
    let ex = put(
        &mut rig,
        &doc("").replace("meter/l1", &huge),
        true,
        &mut debug,
    );
    assert_eq!(ex.status, 400);
    assert!(!rig.flash(true), "nothing stored");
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
        &doc("").replace("broker.lan", "x.lan"),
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
        let Call::PutInstallerMqtt(gated) = call else {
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
    let refused = doc(&format!(r#","password":"{new_secret}""#)).replace("meter/l1", "a/#");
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
    // Every setting at its bound, every character escaped in the user name, every reading and
    // counter at its widest.
    let mut rig = rig();
    let mut debug = Vec::new();
    let topic = "t".repeat(52);
    let body = doc(r#","use_retained":true"#)
        .replace(
            "broker.lan",
            &format!("{}.{}", "h".repeat(30), "h".repeat(33)),
        )
        .replace("meter/power", &topic)
        .replace("meter/l1", &"u".repeat(52))
        .replace("meter/volts", &"v".repeat(52))
        .replace(
            r#""grid_current_l2_topic":"""#,
            &format!(r#""grid_current_l2_topic":"{}""#, "w".repeat(52)),
        )
        .replace(
            r#""grid_current_l3_topic":"""#,
            &format!(r#""grid_current_l3_topic":"{}""#, "x".repeat(52)),
        )
        .replace(
            r#""use_retained":true"#,
            &format!(
                r#""use_retained":true,"grid_power_limit_topic":"{}""#,
                "y".repeat(52)
            ),
        )
        .replace(
            r#""user":"nova""#,
            &format!(r#""user":"{}""#, r"\u0001".repeat(32)),
        );
    let ex = put(&mut rig, &body, true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    let cells = ReadingCells::new();
    let topics = [
        (topic.as_str(), Quantity::GridPower),
        ("u".repeat(52).leak() as &str, Quantity::GridCurrentL1),
        ("w".repeat(52).leak() as &str, Quantity::GridCurrentL2),
        ("x".repeat(52).leak() as &str, Quantity::GridCurrentL3),
        ("v".repeat(52).leak() as &str, Quantity::GridVoltage),
        ("y".repeat(52).leak() as &str, Quantity::GridPowerLimit),
    ];
    for (i, (t, _)) in topics.iter().enumerate() {
        // The last one is the widest error name; the others the widest number.
        let payload: &[u8] = if i == 4 {
            b"99999999999999"
        } else {
            b"-2147483.648"
        };
        let mut rx = SessionRx::new(cells.rev(), true);
        dispatch(&cells, &mut rx, &topics, t, payload, true, 0);
    }
    let session = SessionStatus {
        state: ConnectionState::WaitingNetwork,
        last_error: Some((ErrorKind::RefusedAuth, 0)),
        connected_since_ms: Some(0),
    };
    let ex = get_with(&mut rig, session, &cells, u64::MAX);
    // Ages are 20 digits here; the three counters stay at 1 digit (u32::MAX would add 27 B), so a
    // fixed margin under `STATE_BUF` covers them. Group 5's HTTP reply buffer must be at least
    // `STATE_BUF` (2048 B).
    assert_eq!(ex.status, 200);
    assert!(ex.body.contains("out_of_range"), "{}", ex.body);
    assert!(ex.body.contains(r#""use_retained":true"#), "{}", ex.body);
    assert_eq!(
        ex.body.matches(r#""retained":true"#).count(),
        6,
        "{}",
        ex.body
    );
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
        let Call::PutInstallerMqtt(gated) = call else {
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
fn scenario_dynamic_power_limit_reading() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    let mut rx = SessionRx::new(cells.rev(), true);
    let topic = [("meter/limit", Quantity::GridPowerLimit)];
    dispatch(
        &cells,
        &mut rx,
        &topic,
        "meter/limit",
        b"4000",
        true,
        10_000,
    );
    let ex = get_with(&mut rig, SessionStatus::new(), &cells, 15_000);
    sample("InstallerMqtt", "power_limit_reading", &ex);
    assert!(
        ex.body.contains(
            r#""grid_power_limit":{"value_milli":4000000,"age_ms":5000,"retained":true}"#
        ),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_topic_omitted_in_a_put() {
    let mut rig = rig();
    let mut debug = Vec::new();
    let with_topic = doc(r#","grid_power_limit_topic":"meter/limit""#);
    let ex = put(&mut rig, &with_topic, true, &mut debug);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(
        ex.body
            .contains(r#""grid_power_limit_topic":"meter/limit""#),
        "{}",
        ex.body
    );
    // Another field changes, so the write is not a no-op.
    let omitted = doc("").replace("broker.lan", "other.lan");
    let ex = put(&mut rig, &omitted, true, &mut debug);
    sample("InstallerMqtt", "power_limit_topic_kept", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert_eq!(stored(&rig).grid_power_limit_topic.as_str(), "meter/limit");
    // A kept topic that a new one now collides with is refused, and nothing is stored.
    let collides = doc("").replace("meter/volts", "meter/limit");
    let ex = put(&mut rig, &collides, true, &mut debug);
    assert_eq!(ex.status, 422, "{}", ex.body);
    assert_eq!(stored(&rig).grid_voltage_topic.as_str(), "meter/volts");
    // Null is not "absent".
    let ex = put(
        &mut rig,
        &doc(r#","grid_power_limit_topic":null"#),
        true,
        &mut debug,
    );
    assert_eq!(ex.status, 400, "{}", ex.body);
    // `""` clears it.
    let ex = put(
        &mut rig,
        &doc(r#","grid_power_limit_topic":"""#),
        true,
        &mut debug,
    );
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(stored(&rig).grid_power_limit_topic.is_empty());
}
