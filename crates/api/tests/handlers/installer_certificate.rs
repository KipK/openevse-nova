//! `m6-mqtt-tls` task 2.1: the option `tls` of `installer/mqtt` and the broker certificate route,
//! L1, through the [`Rig`] of `installer`. Scenarios of `local-api` and `api-auth`.
use api::auth::Access;
use api::error::ApiError;
use api::mqtt::command::{Admission, Commands, Message};
use api::mqtt::dispatch::{dispatch, Dispatched, ReadingCells, SessionRx};
use api::mqtt::resource::{
    check_certificate, ends_the_session, render_certificate, render_mqtt, stage_certificate,
    stage_mqtt, MqttView, SessionStatus,
};
use api::route::{body_limit, Call, InstallerCall, CERTIFICATE_PATH};
use api::session::IDLE_TIMEOUT_S;
use config::{Completion, Pages, RecordKey};
use evse_core::measurement::Quantity;

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::installer_mqtt::{rig, stored, DEVICE_ID};
use crate::samples::{error_exchange, exchange, request, route, sample, Exchange, POLICY};

const MQTT: &str = "/api/v1/installer/mqtt";
const CERTIFICATE: &str = "/api/v1/installer/mqtt/certificate";
const P256: &[u8] = include_bytes!("../certificates/p256.der");
const ED25519: &[u8] = include_bytes!("../certificates/ed25519.der");

fn refusal(req: &api::route::Request) -> ApiError {
    api::route::dispatch(&POLICY, req).expect_err("refused")
}

/// A confirmed image with a sector for the certificate.
fn with_storage() -> Rig {
    let mut rig = rig();
    rig.config.restore_certificate(Some(false));
    rig
}

fn certificate_request<'a>(method: &'a str, body: &'a [u8]) -> api::route::Request<'a> {
    let mut req = request(method, CERTIFICATE, "");
    if method == "PUT" {
        req.content_type = Some(b"application/octet-stream");
    }
    req.body = body;
    req
}

/// A PUT (`Some`) or DELETE as the glue runs it, up to its staging.
fn stage(rig: &mut Rig, body: Option<&[u8]>) -> Result<(), ApiError> {
    let header = rig.authorization();
    let method = if body.is_some() { "PUT" } else { "DELETE" };
    let mut req = certificate_request(method, body.unwrap_or_default());
    req.authorization = Some(&header);
    let call = api::route::dispatch(&POLICY, &req)?;
    let Call::Installer(call, access) = call else {
        panic!("not an installer route")
    };
    let authorized = rig.auth.authorize(access, req.authorization, rig.now())?;
    let certificate = match call {
        InstallerCall::PutCertificate(gated) => Some(gated.open(&authorized)?),
        InstallerCall::DeleteCertificate(gated) => {
            gated.open(&authorized)?;
            None
        }
        other => panic!("{other:?}"),
    };
    rig.mqtt_results.clear();
    // Checked before the configuration is taken, as the glue has to.
    let certificate = certificate.map(check_certificate).transpose()?;
    stage_certificate(&mut rig.config, rig.slots, certificate)
}

/// The whole exchange.
fn send(rig: &mut Rig, body: Option<&[u8]>, flash_ok: bool) -> Exchange {
    let method = if body.is_some() { "PUT" } else { "DELETE" };
    let result = stage(rig, body).and_then(|()| {
        // One operation fails, the ones after it succeed.
        assert!(rig.flash(flash_ok));
        rig.flash_all(true);
        rig.mqtt_results.pop().expect("one verdict")
    });
    let set = rig.config.certificate_set();
    let ex = exchange(|b| render_certificate(result, set, b));
    assert_declared(method, CERTIFICATE, &ex);
    ex
}

fn put(rig: &mut Rig, extra: &str) -> Exchange {
    let body = format!(
        r#"{{"enabled":true,"host":"broker.lan","port":8883,"protocol":"5","client_id":"nova","user":"nova","base_topic":"nova/garage"{extra}}}"#
    );
    let staged = rig.installer_call("PUT", MQTT, &body, |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
            panic!("not the MQTT PUT")
        };
        let update = gated.open(authorized)?;
        rig.mqtt_results.clear();
        stage_mqtt(&mut rig.config, rig.slots, update, DEVICE_ID)
    });
    let result = staged.and_then(|()| {
        rig.flash_all(true);
        rig.mqtt_results.pop().expect("one verdict")
    });
    let view = MqttView {
        settings: rig.config.mqtt(),
        session: SessionStatus::new(),
        cells: &ReadingCells::new(),
        now_ms: 0,
        certificate_set: rig.config.certificate_set(),
    };
    let ex = match result {
        Ok(()) => exchange(|b| render_mqtt(&view, b)),
        Err(e) => error_exchange(e),
    };
    assert_declared("PUT", MQTT, &ex);
    ex
}

fn with_option_on(rig: &mut Rig) {
    let ex = put(rig, r#","tls":true,"password":"hunter2""#);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""tls":true"#), "{}", ex.body);
}

fn code(ex: &Exchange) -> &str {
    let (_, rest) = ex.body.split_once(r#""code":""#).expect("an error");
    rest.split('"').next().unwrap()
}

#[test]
fn scenario_certificate_stored() {
    let mut rig = with_storage();
    with_option_on(&mut rig);
    let ex = send(&mut rig, Some(P256), true);
    sample("InstallerMqttCertificate", "stored", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (200, r#"{"certificate_set":true}"#)
    );
    let ex = put(&mut rig, "");
    assert!(ex.body.contains(r#""certificate_set":true"#), "{}", ex.body);
    let ex = send(&mut rig, None, true);
    sample("InstallerMqttCertificate", "removed", &ex);
    assert_eq!(ex.body, r#"{"certificate_set":false}"#);
}

#[test]
fn scenario_unsupported_key_and_text_instead_of_der() {
    let mut rig = with_storage();
    assert_eq!(send(&mut rig, Some(P256), true).status, 200);
    let pem = b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";
    for body in [ED25519, pem, b""] {
        let ex = send(&mut rig, Some(body), true);
        assert_eq!(ex.status, 422, "{}", ex.body);
        assert!(ex.body.contains(r#""field":"certificate""#), "{}", ex.body);
        assert!(rig.config.certificate_set() && !rig.config.certificate_busy());
    }
}

#[test]
fn a_body_over_2048_bytes_or_of_another_type() {
    let long = [0x30; 2049];
    let req = certificate_request("PUT", &long);
    assert_eq!(refusal(&req), ApiError::BodyTooLarge);
    let full = [0x30; 2048];
    assert!(api::route::dispatch(&POLICY, &certificate_request("PUT", &full)).is_ok());
    for content_type in [
        None,
        Some(&b"application/json"[..]),
        Some(b"application/octet-stream; charset=utf-8"),
    ] {
        let mut req = certificate_request("PUT", P256);
        req.content_type = content_type;
        assert_eq!(refusal(&req), ApiError::UnsupportedMediaType);
    }
    // On this route alone.
    let mut req = request("PUT", MQTT, "{}");
    req.body = &full;
    assert_eq!(refusal(&req), ApiError::BodyTooLarge);
    assert_eq!(body_limit(b"DELETE", CERTIFICATE_PATH), 1024);
}

#[test]
fn changes_that_cannot_be_stored_are_refused() {
    // Before the image mark.
    let mut rig = Rig::bare(Some(32_000), None);
    rig.config.restore_certificate(Some(false));
    let ex = send(&mut rig, Some(P256), true);
    assert_eq!((ex.status, code(&ex)), (409, "image_not_confirmed"));
    // No sector for it.
    let mut rig = crate::installer_mqtt::rig();
    for body in [Some(P256), None] {
        let ex = send(&mut rig, body, true);
        assert_eq!((ex.status, code(&ex)), (503, "storage_error"));
    }
    // A factory reset.
    let mut rig = with_storage();
    rig.config.factory_reset(0);
    let ex = send(&mut rig, None, true);
    assert_eq!((ex.status, code(&ex)), (503, "busy"));
}

#[test]
fn scenario_store_and_removal_at_once() {
    let mut rig = with_storage();
    assert_eq!(stage(&mut rig, Some(P256)), Ok(()));
    assert_eq!(stage(&mut rig, None), Err(ApiError::Busy));
    rig.flash_all(true);
    assert_eq!(rig.mqtt_results, [Ok(())]);
    assert!(rig.config.certificate_set());
}

#[test]
fn scenario_failed_write() {
    let mut rig = with_storage();
    assert_eq!(send(&mut rig, Some(P256), true).status, 200);
    let ex = send(&mut rig, Some(P256), false);
    assert_eq!((ex.status, code(&ex)), (503, "storage_error"));
    assert!(!rig.config.certificate_set());
}

#[test]
fn scenario_broker_certificate_while_the_mqtt_page_is_open() {
    let mut open = with_storage().with_open_pages(Pages::MQTT);
    open.config.image_confirmed();
    open.config.restore_certificate(Some(false));
    // The page itself is open.
    assert_eq!(put(&mut open, "").status, 200);
    for method in ["PUT", "DELETE"] {
        let body = if method == "PUT" { P256 } else { b"" };
        let req = certificate_request(method, body);
        let Ok(Call::Installer(_, access)) = route(&req) else {
            panic!("not routed")
        };
        assert_eq!(access, Access::SESSION);
        let e = open
            .auth
            .authorize(access, None, open.now())
            .expect_err("refused");
        assert_eq!(e, ApiError::Unauthorized);
        assert_declared(method, CERTIFICATE, &error_exchange(e));
    }
    assert!(!open.config.certificate_busy() && !open.config.certificate_set());
}

#[test]
fn scenario_earlier_client() {
    let mut rig = with_storage();
    with_option_on(&mut rig);
    let ex = put(&mut rig, "");
    assert!(ex.body.contains(r#""tls":true"#), "{}", ex.body);
    assert!(stored(&rig).tls);
}

#[test]
fn scenario_turned_off_without_the_password() {
    let mut rig = with_storage();
    with_option_on(&mut rig);
    let record = rig.flash[&(RecordKey::Mqtt as u8)].clone();
    let ex = put(&mut rig, r#","tls":false"#);
    assert_eq!(ex.status, 422, "{}", ex.body);
    assert!(ex.body.contains(r#""field":"password""#), "{}", ex.body);
    assert_eq!(rig.flash[&(RecordKey::Mqtt as u8)], record);
    assert!(rig.config.mqtt().tls);
    let ex = put(&mut rig, r#","tls":false,"password":"hunter2""#);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(!stored(&rig).tls);
    // Turning it on with the password kept asks for nothing.
    assert_eq!(put(&mut rig, r#","tls":true"#).status, 200);
}

/// The client went away in the middle of the body: whatever arrived is refused, nothing is staged.
#[test]
fn a_body_cut_in_the_middle() {
    let mut rig = with_storage();
    assert_eq!(send(&mut rig, Some(P256), true).status, 200);
    for len in 0..P256.len() {
        let ex = send(&mut rig, Some(&P256[..len]), true);
        assert_eq!(ex.status, 422, "{len} bytes: {}", ex.body);
        assert!(rig.config.certificate_set() && !rig.config.certificate_busy());
    }
}

#[test]
fn an_expired_session_is_refused() {
    let mut rig = with_storage();
    let header = rig.authorization();
    rig.h.advance(u64::from(IDLE_TIMEOUT_S) * 1000 + 1);
    for method in ["PUT", "DELETE"] {
        let body = if method == "PUT" { P256 } else { b"" };
        let mut req = certificate_request(method, body);
        req.authorization = Some(&header);
        let Ok(Call::Installer(_, access)) = route(&req) else {
            panic!("not routed")
        };
        let e = rig
            .auth
            .authorize(access, req.authorization, rig.now())
            .expect_err("refused");
        assert_eq!(e, ApiError::Unauthorized);
        assert_declared(method, CERTIFICATE, &error_exchange(e));
    }
}

#[test]
fn the_longest_body_is_the_certificate_s_alone() {
    assert_eq!(body_limit(b"PUT", CERTIFICATE_PATH), 2048);
    for (method, path) in [
        (&b"DELETE"[..], CERTIFICATE_PATH),
        (b"GET", CERTIFICATE_PATH),
        (b"PUT", MQTT.as_bytes()),
        (b"POST", CERTIFICATE_PATH),
    ] {
        assert_eq!(body_limit(method, path), 1024);
    }
}

/// Task 2.3 and `mqtt` "Reading and command of a former session": after a store, a removal or a
/// failed store, neither of a session of before counts.
#[test]
fn scenario_readings_refused_after_a_change_of_certificate() {
    const TOPICS: [(&str, Quantity); 1] = [("meter/power", Quantity::GridPower)];
    let pause = Message {
        topic: "nova/set/mode",
        payload: b"off",
        retained: false,
    };
    for (body, flash_ok) in [(Some(P256), true), (Some(P256), false), (None, true)] {
        let mut rig = with_storage();
        let cells = ReadingCells::new();
        // The session that runs.
        let mut rx = SessionRx::new(cells.rev(), false);
        let mut commands = Commands::new();
        commands.start_session(cells.rev(), true);
        let reading = |rx: &mut SessionRx, now| {
            dispatch(&cells, rx, &TOPICS, "meter/power", b"100", false, now)
        };
        assert_eq!(reading(&mut rx, 1), Dispatched::Stored(Quantity::GridPower));
        let submitted = commands.admit(&cells, "nova", &pause, None, 1);
        assert!(matches!(submitted, Admission::Submit(_)), "{submitted:?}");

        rig.completions.clear();
        send(&mut rig, body, flash_ok);
        // The applier, as the glue's `completed` decides it.
        for completion in &rig.completions {
            if ends_the_session(completion) {
                cells.mqtt_stored(rig.config.mqtt(), rig.config.vehicle());
            }
        }
        assert!(cells.snapshot().readings[Quantity::GridPower.index()].is_none());
        assert_eq!(reading(&mut rx, 2), Dispatched::StaleSession);
        let late = commands.admit(&cells, "nova", &pause, None, 2_000);
        assert!(matches!(late, Admission::Settled), "{late:?}");
    }
    assert!(!ends_the_session(&Completion::VehicleStored));
}
