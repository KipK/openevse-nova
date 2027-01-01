//! Routing scenarios (OpenSpec change `m1-api-v1`, task 2.3), L1. In-crate because the witnesses
//! that unlock a non-user body can be minted only inside `api`.

use std::format;
use std::string::{String, ToString};
use std::vec::Vec;

use config::Installer;
use core::net::Ipv4Addr;
use evse_core::charger::Mode;
use proptest::prelude::*;

use super::*;
use crate::error::ApiError;

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[Ipv4Addr::new(192, 168, 1, 50)],
    extra_host_names: &[],
};
const JSON: &[u8] = b"application/json";

fn req<'a>(method: &'a [u8], path: &'a [u8], body: &'a [u8]) -> Request<'a> {
    Request {
        method,
        path,
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(JSON),
        authorization: None,
        query: &[],
        websocket_upgrade: false,
        body,
    }
}

fn post<'a>(path: &'a str, body: &'a str) -> Result<Call<'a>, ApiError> {
    dispatch(&POLICY, &req(b"POST", path.as_bytes(), body.as_bytes()))
}

fn put<'a>(path: &'a str, body: &'a str) -> Result<Call<'a>, ApiError> {
    dispatch(&POLICY, &req(b"PUT", path.as_bytes(), body.as_bytes()))
}

fn get(path: &str) -> Result<Call<'_>, ApiError> {
    dispatch(&POLICY, &req(b"GET", path.as_bytes(), b""))
}

fn invalid_field(field: &'static str, min: u32, max: u32) -> ApiError {
    ApiError::InvalidField {
        field,
        min: Some(min),
        max: Some(max),
    }
}

fn format_error(field: &'static str) -> ApiError {
    ApiError::InvalidField {
        field,
        min: None,
        max: None,
    }
}

// Parsing of the non-user bodies, with a witness minted as the auth layer would.

fn limits(body: &str) -> Result<Installer, ApiError> {
    match put("/api/v1/installer/limits", body)? {
        Call::Installer(InstallerCall::PutLimits(p), _) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

fn system(body: &str) -> Result<SystemUpdate, ApiError> {
    match put("/api/v1/installer/system", body)? {
        Call::Installer(InstallerCall::PutSystem(p), _) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

fn voltage(body: &str) -> Result<u32, ApiError> {
    match put("/api/v1/installer/voltage", body)? {
        Call::Installer(InstallerCall::PutSystem(p), _) => match p.open(&Authorized::mint())? {
            SystemUpdate::Voltage { nominal_voltage_mv } => Ok(nominal_voltage_mv),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn host_names(body: &str) -> Result<Vec<String>, ApiError> {
    match put("/api/v1/installer/host-names", body)? {
        Call::Installer(InstallerCall::PutSystem(p), _) => match p.open(&Authorized::mint())? {
            SystemUpdate::ExtraHostNames(names) => {
                Ok(names.iter().map(ToString::to_string).collect())
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

fn access(body: &str) -> Result<AccessUpdate, ApiError> {
    match put("/api/v1/installer/access", body)? {
        Call::SetAccess(p) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

fn pin_request(body: &str) -> Result<PinRequest, ApiError> {
    match post("/api/v1/auth/pin", body)? {
        Call::SetPin(p) => p.open(&PinGate::mint()),
        other => panic!("{other:?}"),
    }
}

fn login(body: &str) -> Result<LoginRequest, ApiError> {
    match post("/api/v1/auth/login", body)? {
        Call::Login(p) => p.open(&LoginGate::mint()),
        other => panic!("{other:?}"),
    }
}

fn ap_password(body: &str) -> Result<Secret<63>, ApiError> {
    match put("/api/v1/installer/ap-password", body)? {
        Call::Installer(InstallerCall::PutApPassword(p), _) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

fn factory_reset(body: &str) -> Result<FactoryReset, ApiError> {
    match post("/api/v1/installer/factory-reset", body)? {
        Call::FactoryReset(p) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_route_resolves() {
    assert!(matches!(get("/api/v1/state"), Ok(Call::GetState)));
    assert!(matches!(get("/api/v1/info?x=1"), Ok(Call::GetInfo)));
    assert!(matches!(
        get("/api/v1/installer/limits"),
        Ok(Call::Installer(InstallerCall::GetLimits(_), _))
    ));
    assert!(matches!(
        get("/api/v1/installer/system"),
        Ok(Call::Installer(InstallerCall::GetSystem(_), _))
    ));
    let mut ws = req(b"GET", b"/api/v1/events", b"");
    ws.websocket_upgrade = true;
    assert!(matches!(dispatch(&POLICY, &ws), Ok(Call::Events)));
    assert!(matches!(
        post("/api/v1/commands/mode", r#"{"mode":"off"}"#),
        Ok(Call::Command(Command::SetMode(Mode::Off)))
    ));
    assert!(matches!(
        post("/api/v1/commands/permanent-limit", r#"{"limit_ma":10000}"#),
        Ok(Call::Command(Command::SetPermanentLimit {
            limit_ma: 10000
        }))
    ));
    assert!(matches!(
        post(
            "/api/v1/commands/temporary-limit",
            r#" {"limit_ma": 8000, "duration_s": 3600} "#
        ),
        Ok(Call::Command(Command::SetTemporaryLimit {
            limit_ma: 8000,
            duration_s: 3600
        }))
    ));
    assert!(matches!(
        post("/api/v1/commands/clear-temporary-limit", "{}"),
        Ok(Call::Command(Command::ClearTemporaryLimit))
    ));
    assert!(matches!(
        post("/api/v1/commands/session-limit", r#"{"duration_s":7200}"#),
        Ok(Call::Command(Command::SetSessionLimit(
            LimitValue::DurationS(7_200)
        )))
    ));
    assert!(matches!(
        post("/api/v1/commands/session-limit", r#"{"energy_wh":10000}"#),
        Ok(Call::Command(Command::SetSessionLimit(
            LimitValue::EnergyWh(10_000)
        )))
    ));
    for (body, value) in [
        (r#"{"soc_pct":80}"#, LimitValue::SocPct(80)),
        (r#"{"range_km":200}"#, LimitValue::RangeKm(200)),
        (r#"{"range_mi":200}"#, LimitValue::RangeMi(200)),
    ] {
        let call = post("/api/v1/commands/session-limit", body);
        assert!(
            matches!(call, Ok(Call::Command(Command::SetSessionLimit(v))) if v == value),
            "{body}"
        );
    }
    for body in [
        "{}",
        r#"{"range_km":200,"range_mi":200}"#,
        r#"{"soc_pct":80,"range_mi":200}"#,
        r#"{"duration_s":7200,"energy_wh":10000,"soc_pct":80,"range_km":200,"range_mi":200}"#,
        r#"{"soc_pct":80,"energy_wh":null}"#,
        r#"{"soc_pct":80.5}"#,
        r#"{"duration_s":7200,"energy_wh":10000}"#,
        r#"{"duration_s":null}"#,
        r#"{"energy_wh":-1}"#,
        r#"{"energy_kwh":10}"#,
    ] {
        assert!(
            matches!(
                post("/api/v1/commands/session-limit", body),
                Err(ApiError::InvalidBody)
            ),
            "{body}"
        );
    }
    assert!(matches!(
        post("/api/v1/commands/clear-session-limit", "{}"),
        Ok(Call::Command(Command::ClearSessionLimit))
    ));
    assert!(matches!(
        post("/api/v1/commands/pause", "{}"),
        Ok(Call::Command(Command::Pause))
    ));
    assert!(matches!(
        post("/api/v1/commands/resume", "{}"),
        Ok(Call::Command(Command::Resume))
    ));
    assert!(matches!(
        post("/api/v1/auth/logout", "{}"),
        Ok(Call::Logout(_))
    ));
    assert!(matches!(
        post("/api/v1/installer/restart", "{}"),
        Ok(Call::Restart(_))
    ));
    assert_eq!(login(r#"{"pin":"482916"}"#).unwrap().pin.as_str(), "482916");
    assert!(pin_request(r#"{"new_pin":"482916"}"#).is_ok());
    assert_eq!(
        limits(r#"{"max_current_ma":16000,"phases":3}"#)
            .unwrap()
            .max_current_ma(),
        16000
    );
    let names = system(r#"{"hostname":"nova-a1b2c3","sntp_server":"pool.ntp.org"}"#).unwrap();
    assert!(matches!(
        names,
        SystemUpdate::Names { hostname, sntp_server }
            if hostname == "nova-a1b2c3" && sntp_server == "pool.ntp.org"
    ));
    assert_eq!(voltage(r#"{"nominal_voltage_mv":240000}"#), Ok(240_000));
    assert_eq!(
        host_names(r#"{"extra_host_names":["nova.lan"]}"#),
        Ok(std::vec!["nova.lan".to_string()])
    );
    assert!(factory_reset(r#"{"confirm":"factory-reset","current_pin":"482916"}"#).is_ok());
}

/// `tests/http_routes.rs` names every row, so that a route cannot be added without its line there.
#[test]
fn the_host_test_covers_every_row() {
    let source = include_str!("../../tests/http_routes.rs");
    for endpoint in ENDPOINTS {
        let (method, path) = names(endpoint);
        let row = format!(r#"("{method}", "{path}","#);
        assert!(source.contains(&row), "no line for {method} {path}");
    }
}

/// The first of two rows would answer for both.
#[test]
fn no_two_rows_have_the_same_method_and_path() {
    let mut rows: Vec<_> = ENDPOINTS.iter().map(names).collect();
    rows.sort_unstable();
    for pair in rows.windows(2) {
        assert_ne!(pair[0], pair[1]);
    }
}

fn names(endpoint: &Endpoint) -> (&'static str, &'static str) {
    let text = |bytes| core::str::from_utf8(bytes).unwrap();
    (text(endpoint.method), text(endpoint.path))
}

/// The two routes that bound `Authorization` in the router: they are never on an open page. Any
/// other route with access control bounds it in `InstallerAuth::authorize`, after the open pages.
fn bounds_the_token(path: &[u8]) -> bool {
    path == b"/api/v1/auth/login" || path == b"/api/v1/auth/pin"
}

/// 400 and 422 of a gated route are decided only after the witness; user routes parse at once.
#[test]
fn a_user_route_parses_at_once() {
    assert_eq!(
        post("/api/v1/commands/pause", "garbage").unwrap_err(),
        ApiError::InvalidBody
    );
}

/// The three writes without any field read their body all the same: only `{}` is good.
#[test]
fn a_write_without_fields_still_reads_its_body() {
    let open = |path, body| {
        let gated = match post(path, body)? {
            Call::Logout(gated) | Call::Restart(gated) => gated,
            Call::Installer(InstallerCall::WifiScan(gated), _) => gated,
            other => panic!("{other:?}"),
        };
        gated.open(&Authorized::mint())
    };
    for path in [
        "/api/v1/auth/logout",
        "/api/v1/installer/restart",
        "/api/v1/installer/wifi-scan",
    ] {
        assert_eq!(open(path, "{}"), Ok(()), "{path}");
        assert_eq!(open(path, "garbage"), Err(ApiError::InvalidBody), "{path}");
    }
}

#[test]
fn scenario_misspelled_field() {
    let err = post("/api/v1/commands/permanent-limit", r#"{"limit_a": 10}"#).unwrap_err();
    assert_eq!(err, ApiError::InvalidBody);
    assert_eq!((err.status(), err.code()), (400, "invalid_body"));
}

#[test]
fn scenario_non_browser_client() {
    // No Origin, upper-case Host, a valid command: processed normally.
    let mut r = req(b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#);
    r.host = Some(b"NOVA-A1B2C3.local");
    assert!(matches!(
        dispatch(&POLICY, &r),
        Ok(Call::Command(Command::SetMode(Mode::Off)))
    ));
}

#[test]
fn malformed_bodies_are_400() {
    let p = "/api/v1/commands/permanent-limit";
    for body in [
        "",
        "{",
        "[]",
        "null",
        r#"{"limit_ma":"10"}"#,
        r#"{"limit_ma":-1}"#,
        r#"{"limit_ma":-0}"#,
        r#"{"limit_ma":4294967296}"#,
        r#"{"limit_ma":10.5}"#,
        r#"{"limit_ma":10000,"extra":1}"#,
        r#"{"limit_ma":10000,"limit_ma":1}"#,
        r#"{"limit_ma":10000} x"#,
        r#"{"limit_ma":10000}{}"#,
        "{}",
    ] {
        assert_eq!(post(p, body).unwrap_err(), ApiError::InvalidBody, "{body}");
    }
    assert_eq!(
        post("/api/v1/commands/mode", r#"{"mode":"eco"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        post("/api/v1/commands/pause", r#"{"x":1}"#).unwrap_err(),
        ApiError::InvalidBody
    );
}

#[test]
fn range_values_are_left_to_the_charger() {
    // Out-of-range limits and durations are 422 from the charger (task 3.1), not the router.
    assert!(post("/api/v1/commands/permanent-limit", r#"{"limit_ma":40000}"#).is_ok());
    assert!(post(
        "/api/v1/commands/temporary-limit",
        r#"{"limit_ma":8000,"duration_s":5}"#
    )
    .is_ok());
}

#[test]
fn installer_limits_out_of_range_is_422() {
    let err = limits(r#"{"max_current_ma":100000,"phases":1}"#).unwrap_err();
    assert_eq!(err, invalid_field("max_current_ma", 6000, 80000));
    assert_eq!(err.status(), 422);
    assert_eq!(
        limits(r#"{"max_current_ma":5999,"phases":1}"#).unwrap_err(),
        err
    );
    // Beyond u32 is a wrong type: 400.
    assert_eq!(
        limits(r#"{"max_current_ma":4294967296,"phases":1}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        limits(r#"{"max_current_ma":-0,"phases":1}"#).unwrap_err(),
        ApiError::InvalidBody
    );
}

fn invalid_phases() -> ApiError {
    ApiError::InvalidPhases
}

#[test]
fn scenario_invalid_phase_count() {
    for phases in ["2", "0", "4", "256", "4294967295"] {
        let body = format!(r#"{{"max_current_ma":32000,"phases":{phases}}}"#);
        assert_eq!(limits(&body).unwrap_err(), invalid_phases(), "{phases}");
    }
    // A negative or non-integer count is a wrong type.
    for phases in ["-1", "1.5", r#""3""#, "null", "true"] {
        let body = format!(r#"{{"max_current_ma":32000,"phases":{phases}}}"#);
        assert_eq!(
            limits(&body).unwrap_err(),
            ApiError::InvalidBody,
            "{phases}"
        );
    }
    assert_eq!(invalid_phases().status(), 422);
    assert_eq!(invalid_phases().code(), "invalid_field");
}

#[test]
fn scenario_put_without_a_phase_count() {
    assert_eq!(
        limits(r#"{"max_current_ma":16000}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        limits(r#"{"phases":1}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        limits(r#"{"max_current_ma":32000,"phases":1}"#)
            .unwrap()
            .phases(),
        1
    );
    assert_eq!(
        limits(r#"{"max_current_ma":32000,"phases":3}"#)
            .unwrap()
            .phases(),
        3
    );
}

fn import(body: &str) -> Result<EnergyImport, ApiError> {
    match post("/api/v1/installer/energy/import", body)? {
        Call::Installer(InstallerCall::ImportEnergy(p), _) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

fn reset(body: &str) -> Result<(), ApiError> {
    match post("/api/v1/installer/energy/reset", body)? {
        Call::Installer(InstallerCall::ResetEnergy(p), _) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn energy_routes_resolve_with_their_methods() {
    assert!(matches!(
        get("/api/v1/installer/energy"),
        Ok(Call::Installer(InstallerCall::GetEnergy(_), _))
    ));
    for (method, path) in [
        ("POST", "/api/v1/installer/energy"),
        ("GET", "/api/v1/installer/energy/import"),
        ("PUT", "/api/v1/installer/energy/reset"),
    ] {
        let r = req(method.as_bytes(), path.as_bytes(), b"{}");
        assert_eq!(
            dispatch(&POLICY, &r).unwrap_err(),
            ApiError::MethodNotAllowed
        );
    }
    for call in [
        post("/api/v1/installer/energy/import", "{}").unwrap(),
        post("/api/v1/installer/energy/reset", "{}").unwrap(),
        get("/api/v1/installer/energy").unwrap(),
    ] {
        assert!(matches!(call, Call::Installer(_, _)));
    }
}

#[test]
fn scenario_energy_import_body() {
    assert_eq!(
        import(r#"{"controller_total_wh":400000}"#)
            .unwrap()
            .controller_total_wh,
        400_000
    );
    // Beyond what the controller can report is still a number; the comparison refuses it.
    assert!(import(r#"{"controller_total_wh":18446744073709551615}"#).is_ok());
    for body in [
        "{}",
        r#"{"controller_total_wh":-1}"#,
        r#"{"controller_total_wh":1.5}"#,
        r#"{"controller_total_wh":"1"}"#,
        r#"{"controller_total_wh":1,"x":1}"#,
        "garbage",
    ] {
        assert_eq!(import(body).unwrap_err(), ApiError::InvalidBody, "{body}");
    }
}

#[test]
fn scenario_unconfirmed_reset() {
    assert!(reset(r#"{"confirm":"energy-reset"}"#).is_ok());
    for body in [
        "{}",
        r#"{"confirm":"factory-reset"}"#,
        r#"{"confirm":"Energy-Reset"}"#,
        r#"{"confirm":true}"#,
        r#"{"confirm":"energy-reset","x":1}"#,
        "",
    ] {
        assert_eq!(reset(body).unwrap_err(), ApiError::InvalidBody, "{body}");
    }
}

#[test]
fn pin_request_validation() {
    // The router checks the shape only; the new PIN's 422 comes from the handler (task 4.4).
    assert!(pin_request(r#"{"new_pin":"12345"}"#).is_ok());
    assert!(pin_request(r#"{"new_pin":"123456é"}"#).is_ok());
    assert_eq!(
        pin_request(r#"{"new_pin":"123456789012345678901234567890123"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        pin_request(r#"{"new_pin":"482916","current_pin":null}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    let ok = pin_request(r#"{"new_pin":"482916","current_pin":"111111"}"#).unwrap();
    assert_eq!(ok.current_pin.as_deref(), Some("111111"));
    // Escaped quote and backslash are printable ASCII and must survive decoding.
    let esc = pin_request(r#"{"new_pin":"a\"b\\cde"}"#).unwrap();
    assert_eq!(esc.new_pin.as_str(), "a\"b\\cde");
}

#[test]
fn json_strings_decode_per_rfc_8259() {
    let pin = |json_string: &str| login(&format!(r#"{{"pin":"{json_string}"}}"#));
    // Surrogate pair: U+1F600 is four bytes in UTF-8.
    assert_eq!(
        pin(r"\ud83d\ude00abc").unwrap().pin.as_str(),
        "\u{1f600}abc"
    );
    assert_eq!(pin(r"\u0041\/").unwrap().pin.as_str(), "A/");
    // A lone half, a reversed pair, a bad escape or a short escape is a 400.
    for bad in [
        r"\ud83d",
        r"\ud83dabc",
        r"\ud83d\u0041",
        r"\ude00",
        r"\ude00\ud83d",
        r"\x41",
        r"\u12",
        r"\u12g4",
        "\\",
    ] {
        assert_eq!(pin(bad).unwrap_err(), ApiError::InvalidBody, "{bad}");
    }
    // A raw control character inside a string is a 400; the escaped form decodes.
    assert_eq!(
        login("{\"pin\":\"ab\u{1}cdef\"}").unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        login("{\"pin\":\"ab\ncdef\"}").unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(pin(r"ab\ncdef").unwrap().pin.as_str(), "ab\ncdef");
    // The buffer counts UTF-8 bytes of the decoded string.
    let thirty_three = "a".repeat(33);
    assert_eq!(pin(&thirty_three).unwrap_err(), ApiError::InvalidBody);
    assert!(pin(&"é".repeat(16)).is_ok());
    assert_eq!(pin(&"é".repeat(17)).unwrap_err(), ApiError::InvalidBody);
}

/// Every char as a `\u` escape (a surrogate pair above the BMP), as a JSON string body.
fn escape_all(text: &str) -> String {
    let mut out = String::new();
    let mut units = [0u16; 2];
    for c in text.chars() {
        for unit in c.encode_utf16(&mut units) {
            out.push_str(&format!("\\u{unit:04x}"));
        }
    }
    out
}

proptest! {
    // Escaped text round-trips through `Text`, control characters included: the escaped form is
    // legal JSON. Only a result over the buffer is refused.
    #[test]
    fn escaped_strings_decode_back(chars in proptest::collection::vec(any::<char>(), 0..40)) {
        let text: String = chars.into_iter().collect();
        let body = format!(r#"{{"pin":"{}"}}"#, escape_all(&text));
        match login(&body) {
            Ok(r) => {
                prop_assert!(text.len() <= 32);
                prop_assert_eq!(r.pin.as_str(), text.as_str());
            }
            Err(e) => {
                prop_assert_eq!(e, ApiError::InvalidBody);
                prop_assert!(text.len() > 32);
            }
        }
    }

    #[test]
    fn raw_control_characters_are_refused(c in 0u8..0x20, at in 0usize..6) {
        let mut raw = String::from("abcdef");
        raw.insert(at, char::from(c));
        let body = format!(r#"{{"pin":"{raw}"}}"#);
        prop_assert_eq!(login(&body).unwrap_err(), ApiError::InvalidBody);
    }
}

#[test]
fn system_resource_validation() {
    let body =
        |host: &str, sntp: &str| format!(r#"{{"hostname":"{host}","sntp_server":"{sntp}"}}"#);
    assert!(system(&body("nova", "pool.ntp.org")).is_ok());
    assert_eq!(
        system(&body("", "")).unwrap_err(),
        invalid_field("hostname", 1, 32)
    );
    // No dot: a host name can never be the name of a public site (m3-settings-by-subject F15b).
    for host in ["-nova", "nova-", "No", "a.b", "a b"] {
        assert_eq!(
            system(&body(host, "")).unwrap_err(),
            format_error("hostname"),
            "{host:?}"
        );
    }
    // A string over its buffer is a wrong type.
    assert_eq!(
        system(&body(&"a".repeat(33), "")).unwrap_err(),
        ApiError::InvalidBody
    );
    // `config` also validates the SNTP server.
    assert_eq!(
        system(&body("nova", "pool.ntp.org.")).unwrap_err(),
        format_error("sntp_server")
    );
}

/// The parts of the record that a session guards, and those of the Wi-Fi join, are unknown fields:
/// 400, before any value rule.
#[test]
fn scenario_other_fields_of_the_record_refused_on_the_system_resource() {
    for field in [
        r#","wifi_ssid":"home""#,
        r#","wifi_ssid":"""#,
        r#","wifi_psk":"longenough""#,
        r#","wifi_psk":"""#,
        r#","wifi_psk":null"#,
        r#","wifi_ssid":"home","wifi_psk":"longenough""#,
        r#","nominal_voltage_mv":230000"#,
        r#","extra_host_names":[]"#,
        r#","extra_host_names":["evil.example"]"#,
    ] {
        let body = format!(r#"{{"hostname":"nova","sntp_server":""{field}}}"#);
        assert_eq!(system(&body).unwrap_err(), ApiError::InvalidBody, "{field}");
    }
}

#[test]
fn voltage_resource_validation() {
    let body = |mv: &str| format!(r#"{{"nominal_voltage_mv":{mv}}}"#);
    for mv in [100_000, 260_000] {
        assert_eq!(voltage(&body(&mv.to_string())), Ok(mv));
    }
    let out_of_range = invalid_field("nominal_voltage_mv", 100_000, 260_000);
    for mv in ["99999", "260001"] {
        assert_eq!(voltage(&body(mv)), Err(out_of_range), "{mv}");
    }
    for bad in [
        "{}",
        &body("null"),
        r#"{"nominal_voltage_mv":230000,"hostname":"x"}"#,
    ] {
        assert_eq!(voltage(bad), Err(ApiError::InvalidBody), "{bad}");
    }
}

#[test]
fn host_names_resource_validation() {
    let body = |names: &str| format!(r#"{{"extra_host_names":[{names}]}}"#);
    assert_eq!(host_names(&body("")), Ok(Vec::new()));
    assert!(host_names(&body(r#""a.lan","b.lan","c.lan","d.lan""#)).is_ok());
    assert_eq!(
        host_names(&body(r#""nova.lan","a..b""#)),
        Err(invalid_field("extra_host_names", 1, 64))
    );
    for bad in [
        "{}",
        r#"{"extra_host_names":null}"#,
        &body(r#""a.lan","b.lan","c.lan","d.lan","e.lan""#),
        &body(&format!(r#""{}""#, "a".repeat(65))),
    ] {
        assert_eq!(host_names(bad), Err(ApiError::InvalidBody), "{bad}");
    }
}

/// m3-settings-by-subject D6: a name that is no page is 422, whatever its length and its place, and
/// the three pages that are never open are no pages.
#[test]
fn access_resource_validation() {
    let body = |pages: &str| format!(r#"{{"open_pages":[{pages}],"current_pin":"482916"}}"#);
    let pages = |names: &str| access(&body(names)).map(|update| update.open_pages);
    assert_eq!(pages(""), Ok(Pages::NONE));
    assert_eq!(
        pages(r#""solar","schedule","solar""#),
        Ok(Pages::SCHEDULE.with(Pages::SOLAR))
    );
    let every: Vec<_> = Pages::ALL.names().map(|name| format!("{name:?}")).collect();
    assert_eq!(pages(&every.join(",")), Ok(Pages::ALL));
    for unknown in [
        "access",
        "electrical",
        "safety",
        "limits",
        "",
        "Solar",
        r"caf\u00e9",
    ] {
        for names in [
            format!(r#""{unknown}""#),
            format!(r#""{unknown}","solar""#),
            format!(r#""solar","{unknown}""#),
        ] {
            assert_eq!(pages(&names), Err(format_error("open_pages")), "{names}");
        }
    }
    let long = format!("{:?}", "a".repeat(200));
    assert_eq!(pages(&long), Err(format_error("open_pages")));
    // As many as the body holds.
    let many = [r#""solar""#; 100].join(",");
    assert_eq!(pages(&many), Ok(Pages::SOLAR));

    for bad in [
        "{}",
        r#"{"open_pages":[]}"#,
        r#"{"current_pin":"482916"}"#,
        r#"{"open_pages":null,"current_pin":"482916"}"#,
        r#"{"open_pages":"solar","current_pin":"482916"}"#,
        r#"{"open_pages":[1],"current_pin":"482916"}"#,
        r#"{"open_pages":["solar"],"current_pin":null}"#,
        r#"{"open_pages":["solar"],"current_pin":"482916","x":1}"#,
        r#"{"open_pages":["solar"],"open_pages":[],"current_pin":"482916"}"#,
        r#"{"open_pages":["access",],"current_pin":"482916"}"#,
        // A wrong shape after an unknown name is still 400.
        r#"{"open_pages":["access"],"current_pin":1}"#,
    ] {
        assert_eq!(access(bad).unwrap_err(), ApiError::InvalidBody, "{bad}");
    }
}

// ---- m1-setup-network 1.5: the join body ----

fn wifi_join(body: &str) -> Result<WifiJoin, ApiError> {
    match post("/api/v1/installer/wifi-join", body)? {
        Call::WifiJoin(p) => p.open(&Authorized::mint()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn wifi_join_body_shape_and_rules() {
    let ok = wifi_join(r#"{"wifi_ssid":"home","wifi_psk":"correct horse"}"#).unwrap();
    assert_eq!(ok.ssid.as_str(), "home");
    assert_eq!(ok.psk.as_ref().unwrap().expose(), b"correct horse");
    // Absent: the stored password, to be checked against the stored SSID.
    assert!(wifi_join(r#"{"wifi_ssid":"home"}"#).unwrap().psk.is_none());
    // `""` is an open network.
    assert!(!wifi_join(r#"{"wifi_ssid":"home","wifi_psk":""}"#)
        .unwrap()
        .psk
        .unwrap()
        .is_set());
    // 400: shape, unknown field, null, over-long values.
    let long_ssid = "s".repeat(33);
    let long_psk = "p".repeat(64);
    for body in [
        "{}".to_string(),
        r#"{"wifi_psk":"correct horse"}"#.to_string(),
        r#"{"wifi_ssid":"home","wifi_psk":null}"#.to_string(),
        r#"{"wifi_ssid":"home","channel":6}"#.to_string(),
        format!(r#"{{"wifi_ssid":"{long_ssid}"}}"#),
        format!(r#"{{"wifi_ssid":"home","wifi_psk":"{long_psk}"}}"#),
    ] {
        assert_eq!(
            wifi_join(&body).unwrap_err(),
            ApiError::InvalidBody,
            "{body}"
        );
    }
    // 422: the configuration's rules.
    assert_eq!(
        wifi_join(r#"{"wifi_ssid":""}"#).unwrap_err(),
        invalid_field("wifi_ssid", 1, 32)
    );
    assert_eq!(
        wifi_join(r#"{"wifi_ssid":"a\u0001b","wifi_psk":""}"#).unwrap_err(),
        format_error("wifi_ssid")
    );
    assert_eq!(
        wifi_join(r#"{"wifi_ssid":"home","wifi_psk":"short"}"#).unwrap_err(),
        invalid_field("wifi_psk", 8, 63)
    );
    assert_eq!(
        wifi_join(r#"{"wifi_ssid":"home","wifi_psk":"caf\u00e9 horse"}"#).unwrap_err(),
        format_error("wifi_psk")
    );
    // The longest valid pair.
    let ssid = "s".repeat(32);
    let psk = "p".repeat(63);
    assert!(wifi_join(&format!(r#"{{"wifi_ssid":"{ssid}","wifi_psk":"{psk}"}}"#)).is_ok());
}

#[test]
fn the_join_password_text_is_redacted_and_wipes_itself() {
    // Safety review 6.2 L1: the body's password buffer decodes as `Text` does, never formats,
    // and its wipe (run by its `Drop`) empties it.
    let mut r: crate::dto::WifiJoinRequest =
        parse(br#"{"wifi_ssid":"home","wifi_psk":"correct \"h\u00f6rse\""}"#).unwrap();
    assert!(!format!("{r:?}").contains("rse"));
    let p = r.wifi_psk.as_mut().unwrap();
    assert_eq!(&**p, "correct \"h\u{f6}rse\"");
    p.wipe();
    assert!(p.is_empty());
    // Invalid or over-long: refused as by `Text` (the part decoded is dropped and wiped).
    let long = "p".repeat(64);
    for body in [
        r#"{"wifi_ssid":"home","wifi_psk":"bad\q"}"#.to_string(),
        format!(r#"{{"wifi_ssid":"home","wifi_psk":"{long}"}}"#),
    ] {
        assert_eq!(
            parse::<crate::dto::WifiJoinRequest>(body.as_bytes()).unwrap_err(),
            ApiError::InvalidBody
        );
    }
}

#[test]
fn unconfirmed_factory_reset_is_400() {
    assert_eq!(
        factory_reset(r#"{"current_pin":"482916"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        factory_reset(r#"{"confirm":"yes","current_pin":"482916"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
}

#[test]
fn debug_output_never_shows_a_secret() {
    let secrets = ["482916", "739105", "hunter2hunter2"];
    let outputs: Vec<String> = std::vec![
        format!("{:?}", login(r#"{"pin":"482916"}"#).unwrap()),
        format!(
            "{:?}",
            pin_request(r#"{"new_pin":"739105","current_pin":"482916"}"#).unwrap()
        ),
        format!(
            "{:?}",
            factory_reset(r#"{"confirm":"factory-reset","current_pin":"482916"}"#).unwrap()
        ),
        format!(
            "{:?}",
            ap_password(r#"{"ap_psk":"hunter2hunter2"}"#).unwrap()
        ),
        format!(
            "{:?}",
            put(
                "/api/v1/installer/ap-password",
                r#"{"ap_psk":"hunter2hunter2"}"#
            )
        ),
        // I13: the join body type and the validated join never format the password.
        format!(
            "{:?}",
            wifi_join(r#"{"wifi_ssid":"x","wifi_psk":"hunter2hunter2"}"#).unwrap()
        ),
        format!(
            "{:?}",
            crate::route::parse::<WifiJoinRequest>(
                br#"{"wifi_ssid":"x","wifi_psk":"hunter2hunter2"}"#
            )
            .unwrap()
        ),
        format!(
            "{:?}",
            post(
                "/api/v1/installer/wifi-join",
                r#"{"wifi_ssid":"x","wifi_psk":"hunter2hunter2"}"#
            )
        ),
        {
            let long = b"Bearer 482916739105hunter2hunter2";
            let mut r = req(b"POST", b"/api/v1/auth/pin", br#"{"new_pin":"739105"}"#);
            r.authorization = Some(long);
            format!("{r:?}")
        },
        // Unparsed calls hold the raw body: it must not show either.
        format!("{:?}", post("/api/v1/auth/login", r#"{"pin":"482916"}"#)),
        format!("{:?}", post("/api/v1/auth/pin", r#"{"new_pin":"739105"}"#)),
        format!(
            "{:?}",
            put(
                "/api/v1/installer/system",
                r#"{"wifi_psk":"hunter2hunter2"}"#
            )
        ),
        format!(
            "{:?}",
            access(r#"{"open_pages":["solar"],"current_pin":"482916"}"#).unwrap()
        ),
        format!(
            "{:?}",
            put(
                "/api/v1/installer/access",
                r#"{"open_pages":["solar"],"current_pin":"482916"}"#
            )
        ),
    ];
    assert!(outputs.iter().any(|o| o.contains("body_len")));
    for out in &outputs {
        for s in secrets {
            assert!(!out.contains(s), "{out}");
        }
    }
}

#[test]
fn not_found_and_method_not_allowed() {
    for path in [
        "/",
        "/api/v1",
        "/api/v1/state/",
        "/api/v2/state",
        "/api/v1/%73tate",
        "/api/v1/commands",
        "/API/v1/state",
    ] {
        assert_eq!(get(path).unwrap_err(), ApiError::NotFound, "{path}");
    }
    let long = format!("/api/v1/state?{}", "a".repeat(64));
    assert_eq!(get(&long).unwrap_err(), ApiError::NotFound);

    assert_eq!(
        post("/api/v1/state", "{}").unwrap_err(),
        ApiError::MethodNotAllowed
    );
    assert_eq!(
        get("/api/v1/commands/pause").unwrap_err(),
        ApiError::MethodNotAllowed
    );
    assert_eq!(
        put("/api/v1/commands/pause", "{}").unwrap_err(),
        ApiError::MethodNotAllowed
    );
    assert_eq!(
        post("/api/v1/installer/limits", "{}").unwrap_err(),
        ApiError::MethodNotAllowed
    );
    assert_eq!(ApiError::NotFound.status(), 404);
    assert_eq!(ApiError::MethodNotAllowed.status(), 405);
}

#[test]
fn options_head_and_other_methods_are_405_on_every_route() {
    for Endpoint { path, .. } in ENDPOINTS {
        for method in [&b"OPTIONS"[..], b"HEAD", b"DELETE", b"PATCH", b"get", b""] {
            if (method, *path) == (b"DELETE", CERTIFICATE_PATH) {
                continue;
            }
            assert_eq!(
                dispatch(&POLICY, &req(method, path, b"")).unwrap_err(),
                ApiError::MethodNotAllowed
            );
        }
    }
}

#[test]
fn events_without_upgrade_is_426() {
    let err = get("/api/v1/events").unwrap_err();
    assert_eq!((err.status(), err.code()), (426, "upgrade_required"));
}

#[test]
fn scenario_oversized_body_on_every_route() {
    let big = [b' '; 2000];
    for &Endpoint { method, path, .. } in ENDPOINTS {
        // 413 comes before the media type and access control, so it applies to all of them.
        let certificate = (method, path) == (b"PUT", CERTIFICATE_PATH);
        let big = if certificate { &[b' '; 2049][..] } else { &big };
        let mut r = req(method, path, big);
        r.content_type = None;
        assert_eq!(
            dispatch(&POLICY, &r).unwrap_err(),
            ApiError::BodyTooLarge,
            "{}",
            String::from_utf8_lossy(path)
        );
    }
    let at_limit = [b' '; 1024];
    assert_eq!(
        dispatch(&POLICY, &req(b"POST", b"/api/v1/auth/login", &at_limit)).map(|_| ()),
        Ok(())
    );
}

#[test]
fn precedence_guard_then_size_then_media_type_then_access() {
    let mut r = req(b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#);
    r.origin = Some(b"http://evil.example");
    assert_eq!(dispatch(&POLICY, &r).unwrap_err(), ApiError::OriginRejected);
    // Even an unknown path is 403 before 404.
    let mut r = req(b"GET", b"/nope", b"");
    r.host = Some(b"evil.example");
    assert_eq!(dispatch(&POLICY, &r).unwrap_err(), ApiError::OriginRejected);

    let mut r = req(b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#);
    r.content_type = Some(b"text/plain; application/json");
    assert_eq!(
        dispatch(&POLICY, &r).unwrap_err(),
        ApiError::UnsupportedMediaType
    );
    // 415 comes before the Authorization bound.
    let long = [b'a'; 81];
    let mut r = req(b"POST", b"/api/v1/installer/restart", b"{}");
    r.content_type = Some(b"text/plain");
    r.authorization = Some(&long);
    assert_eq!(
        dispatch(&POLICY, &r).unwrap_err(),
        ApiError::UnsupportedMediaType
    );
    // Reads need no media type.
    let mut r = req(b"GET", b"/api/v1/state", b"");
    r.content_type = None;
    assert!(dispatch(&POLICY, &r).is_ok());
}

/// The other routes with access control bound it later, `route/access_tests.rs` checks each one.
#[test]
fn long_authorization_is_401_on_the_pin_routes_and_unread_on_user_routes() {
    let long = [b'a'; 81];
    for (path, body) in [
        (&b"/api/v1/auth/pin"[..], &b"{}"[..]),
        (b"/api/v1/auth/login", br#"{"pin":"482916"}"#),
    ] {
        let mut r = req(b"POST", path, body);
        r.authorization = Some(&long);
        assert_eq!(dispatch(&POLICY, &r).unwrap_err(), ApiError::Unauthorized);
    }
    // User routes drop the header unread: a pause is never refused because of it.
    for (method, path, body) in [
        (&b"POST"[..], &b"/api/v1/commands/pause"[..], &b"{}"[..]),
        (b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#),
        (b"GET", b"/api/v1/state", b""),
        (b"GET", b"/api/v1/info", b""),
    ] {
        let mut r = req(method, path, body);
        r.authorization = Some(&long);
        assert!(dispatch(&POLICY, &r).is_ok());
    }
    let mut ws = req(b"GET", b"/api/v1/events", b"");
    ws.websocket_upgrade = true;
    ws.authorization = Some(&long);
    assert!(dispatch(&POLICY, &ws).is_ok());
}

// ---- properties ----

/// Independent oracle for the Host rule: case-fold, drop a numeric `:port`, then compare with
/// the three accepted spellings of `POLICY`.
fn host_oracle(host: &[u8]) -> bool {
    let Ok(text) = core::str::from_utf8(host) else {
        return false;
    };
    let text = text.to_ascii_lowercase();
    let stripped = match text.rsplit_once(':') {
        Some((h, port)) => {
            let numeric = !port.is_empty()
                && port.len() <= 5
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u32>().is_ok_and(|p| p <= 65535);
            if !numeric {
                return false;
            }
            h
        }
        None => text.as_str(),
    };
    matches!(
        stripped,
        "nova-a1b2c3" | "nova-a1b2c3.local" | "192.168.1.50"
    )
}

fn host_strategy() -> impl Strategy<Value = Vec<u8>> {
    let base = prop_oneof![
        Just("nova-a1b2c3"),
        Just("nova-a1b2c3.local"),
        Just("192.168.1.50"),
        Just("nova-a1b2c3."),
        Just("nova-a1b2c3.local."),
        Just("192.168.1.50."),
        Just("192.168.1.51"),
        Just("evil.example"),
        Just("nova-a1b2c3.local.evil.example"),
        Just("")
    ];
    let port = prop_oneof![
        Just(""),
        Just(":80"),
        Just(":65535"),
        Just(":65536"),
        Just(":"),
        Just(":x")
    ];
    prop_oneof![
        (base, port, any::<u32>()).prop_map(|(b, p, flips)| {
            let mut s = format!("{b}{p}").into_bytes();
            for (i, c) in s.iter_mut().enumerate() {
                if flips >> (i % 32) & 1 == 1 {
                    *c = c.to_ascii_uppercase();
                }
            }
            s
        }),
        proptest::collection::vec(any::<u8>(), 0..80),
    ]
}

fn valid_host_strategy() -> impl Strategy<Value = Vec<u8>> {
    (
        prop_oneof![
            Just("nova-a1b2c3"),
            Just("nova-a1b2c3.local"),
            Just("192.168.1.50")
        ],
        prop_oneof![Just(""), Just(":80"), Just(":65535")],
        any::<u32>(),
    )
        .prop_map(|(b, p, flips)| {
            let mut s = format!("{b}{p}").into_bytes();
            for (i, c) in s.iter_mut().enumerate() {
                if flips >> (i % 32) & 1 == 1 {
                    *c = c.to_ascii_uppercase();
                }
            }
            s
        })
}

fn origin_oracle(origin: &[u8]) -> bool {
    origin
        .strip_prefix(b"http://")
        .or_else(|| origin.strip_prefix(b"https://"))
        .is_some_and(host_oracle)
}

fn origin_strategy() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        host_strategy().prop_map(|h| [&b"http://"[..], &h].concat()),
        host_strategy().prop_map(|h| [&b"https://"[..], &h].concat()),
        Just(b"null".to_vec()),
        proptest::collection::vec(any::<u8>(), 0..140),
    ]
}

/// A valid request per route: (method, path, body).
const VALID: &[(&str, &str, &str)] = &[
    ("GET", "/api/v1/state", ""),
    ("GET", "/api/v1/info", ""),
    ("GET", "/api/v1/installer/limits", ""),
    ("GET", "/api/v1/installer/system", ""),
    ("GET", "/api/v1/installer/mqtt", ""),
    ("GET", "/api/v1/installer/measurements", ""),
    ("GET", "/api/v1/installer/vehicle", ""),
    ("GET", "/api/v1/installer/wake", ""),
    (
        "PUT",
        "/api/v1/installer/wake",
        r#"{"wake_vehicle":true,"short_charge":false,"manual_start":true}"#,
    ),
    ("GET", "/api/v1/installer/shedding", ""),
    ("GET", "/api/v1/installer/solar", ""),
    ("POST", "/api/v1/commands/mode", r#"{"mode":"normal"}"#),
    (
        "POST",
        "/api/v1/commands/permanent-limit",
        r#"{"limit_ma":10000}"#,
    ),
    (
        "POST",
        "/api/v1/commands/temporary-limit",
        r#"{"limit_ma":10000,"duration_s":600}"#,
    ),
    ("POST", "/api/v1/commands/clear-temporary-limit", "{}"),
    (
        "POST",
        "/api/v1/commands/session-limit",
        r#"{"energy_wh":10000}"#,
    ),
    ("POST", "/api/v1/commands/clear-session-limit", "{}"),
    ("POST", "/api/v1/commands/pause", "{}"),
    ("POST", "/api/v1/commands/resume", "{}"),
    ("POST", "/api/v1/commands/boost", r#"{"duration_s":null}"#),
    ("POST", "/api/v1/commands/stop-boost", "{}"),
    ("GET", "/api/v1/schedule", ""),
    (
        "PUT",
        "/api/v1/schedule",
        r#"{"enabled":false,"slots":[],"sun_outside":false,"goal_wh":null,"random_start_min":0,"time_zone":null}"#,
    ),
    ("POST", "/api/v1/auth/login", r#"{"pin":"482916"}"#),
    ("POST", "/api/v1/auth/logout", "{}"),
    ("POST", "/api/v1/auth/pin", r#"{"new_pin":"482916"}"#),
    (
        "PUT",
        "/api/v1/installer/limits",
        r#"{"max_current_ma":16000,"phases":1}"#,
    ),
    ("GET", "/api/v1/installer/energy", ""),
    (
        "POST",
        "/api/v1/installer/energy/import",
        r#"{"controller_total_wh":400000}"#,
    ),
    (
        "POST",
        "/api/v1/installer/energy/reset",
        r#"{"confirm":"energy-reset"}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/system",
        r#"{"hostname":"nova","sntp_server":""}"#,
    ),
    ("GET", "/api/v1/installer/voltage", ""),
    (
        "PUT",
        "/api/v1/installer/voltage",
        r#"{"nominal_voltage_mv":230000}"#,
    ),
    ("GET", "/api/v1/installer/host-names", ""),
    (
        "PUT",
        "/api/v1/installer/host-names",
        r#"{"extra_host_names":["nova.lan"]}"#,
    ),
    ("GET", "/api/v1/installer/led", ""),
    (
        "PUT",
        "/api/v1/installer/led",
        r#"{"brightness_pct":40,"rest_brightness_pct":5,"rest_delay_s":60}"#,
    ),
    ("GET", "/api/v1/installer/display-text", ""),
    (
        "PUT",
        "/api/v1/installer/display-text",
        r#"{"display_text":"fr","off_at_rest":true}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/access",
        r#"{"open_pages":["schedule"],"current_pin":"482916"}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/mqtt",
        r#"{"enabled":false,"host":"","port":1883,"protocol":"5","client_id":"","user":"","base_topic":"nova/x"}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/measurements",
        r#"{"grid_power_topic":"","grid_current_l1_topic":"","grid_current_l2_topic":"","grid_current_l3_topic":"","grid_voltage_topic":""}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/vehicle",
        r#"{"soc_topic":"","range_topic":"","range_unit":"km","charge_time_left_topic":"","charge_limit_topic":""}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/shedding",
        r#"{"enabled":false,"power_limit_w":null,"current_limit_ma":null,"refresh_delay_s":90,"fallback":"stop","rise_filter_s":60}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/solar",
        r#"{"enabled":false,"reference":"grid","accepted_grid_power_w":0,"hold_s":300,"battery":"none","refresh_delay_s":90}"#,
    ),
    (
        "PUT",
        "/api/v1/installer/ap-password",
        r#"{"ap_psk":"test-ap-psk"}"#,
    ),
    ("POST", "/api/v1/installer/restart", "{}"),
    (
        "POST",
        "/api/v1/installer/factory-reset",
        r#"{"confirm":"factory-reset","current_pin":"482916"}"#,
    ),
];

fn is_known(path: &[u8], method: &[u8]) -> bool {
    let path = path.split(|&b| b == b'?').next().unwrap();
    ENDPOINTS
        .iter()
        .any(|e| e.path == path && e.method == method)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20_000))]

    // Scenario "Arbitrary request": a status code without panic, whatever the bytes, and every
    // outcome is a defined route or a D4 error.
    #[test]
    fn scenario_arbitrary_request(
        method in prop_oneof![
            Just(b"GET".to_vec()), Just(b"POST".to_vec()), Just(b"PUT".to_vec()),
            proptest::collection::vec(any::<u8>(), 0..8)
        ],
        path in prop_oneof![
            (0..ENDPOINTS.len()).prop_map(|i| ENDPOINTS[i].path.to_vec()),
            (0..ENDPOINTS.len()).prop_map(|i| [ENDPOINTS[i].path, b"?a=b"].concat()),
            proptest::collection::vec(any::<u8>(), 0..100)
        ],
        host in proptest::option::weighted(0.95, host_strategy()),
        origin in proptest::option::of(origin_strategy()),
        content_type in proptest::option::of(prop_oneof![
            Just(b"application/json".to_vec()),
            Just(b"Application/JSON; charset=UTF-8".to_vec()),
            proptest::collection::vec(any::<u8>(), 0..40)
        ]),
        authorization in proptest::option::of(proptest::collection::vec(any::<u8>(), 0..100)),
        upgrade in any::<bool>(),
        body in prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..1100),
            proptest::collection::vec(any::<u8>(), 1020..1030),
            "[ -~]{0,200}".prop_map(String::into_bytes),
            proptest::sample::select(VALID.to_vec()).prop_map(|(_, _, b)| b.as_bytes().to_vec()),
        ],
    ) {
        let r = Request {
            method: &method,
            path: &path,
            host: host.as_deref(),
            origin: origin.as_deref(),
            content_type: content_type.as_deref(),
            authorization: authorization.as_deref(),
            query: &[],
            websocket_upgrade: upgrade,
            body: &body,
        };
        let outcome = dispatch(&POLICY, &r);

        let guard_ok = host.as_deref().is_some_and(host_oracle)
            && origin.as_deref().is_none_or(origin_oracle);
        if !guard_ok {
            prop_assert_eq!(outcome.unwrap_err(), ApiError::OriginRejected);
            return Ok(());
        }
        let known = is_known(&path, &method);
        let route_path = path.split(|&b| b == b'?').next().unwrap();
        if known && body.len() > body_limit(&method, route_path) {
            // 413 comes before the media type and access control, on every route.
            prop_assert_eq!(outcome.unwrap_err(), ApiError::BodyTooLarge);
            return Ok(());
        }
        match outcome {
            Ok(_) => {
                prop_assert!(known, "an Ok outcome is a known path and an allowed method");
                prop_assert!(body.len() <= body_limit(&method, route_path));
                if method != b"GET" && body_limit(&method, route_path) == guard::MAX_BODY {
                    prop_assert!(guard::check_content_type(content_type.as_deref()).is_ok());
                }
                if bounds_the_token(route_path) {
                    prop_assert!(authorization.as_deref().is_none_or(|a| a.len() <= 80));
                }
            }
            Err(e) => {
                prop_assert!(matches!(e.status(), 400 | 401 | 404 | 405 | 413 | 415 | 422 | 426));
                prop_assert!(!e.code().is_empty());
                if !known {
                    prop_assert!(matches!(e, ApiError::NotFound | ApiError::MethodNotAllowed));
                }
            }
        }
    }

    // The success paths run too: a valid request for every route is accepted whatever the
    // spelling of the Host, the query and the surrounding whitespace.
    #[test]
    fn valid_requests_are_routed(
        idx in 0..VALID.len(),
        host in valid_host_strategy(),
        query in prop_oneof![Just(""), Just("?x=1"), Just("?")],
        pad in "[ \t\r\n]{0,5}",
    ) {
        let (method, path, body) = VALID[idx];
        let path = format!("{path}{query}");
        let body = if body.is_empty() { String::new() } else { format!("{pad}{body}{pad}") };
        let mut r = req(method.as_bytes(), path.as_bytes(), body.as_bytes());
        r.host = Some(&host);
        let call = dispatch(&POLICY, &r);
        prop_assert!(call.is_ok(), "{method} {path}: {call:?}");
    }

    // Host rule: accepted implies the case-folded, port-stripped Host is a policy address, the
    // hostname or hostname.local; refused otherwise.
    #[test]
    fn host_rule(host in host_strategy(), origin in proptest::option::of(origin_strategy())) {
        let accepted = guard::check_host_origin(&POLICY, Some(&host), origin.as_deref()).is_ok();
        let expected = host_oracle(&host) && origin.as_deref().is_none_or(origin_oracle);
        prop_assert_eq!(accepted, expected);
    }
}

#[test]
fn ap_password_bounds() {
    let length = invalid_field("ap_psk", 8, 63);
    assert_eq!(
        ap_password(&format!(r#"{{"ap_psk":"{}"}}"#, "a".repeat(7))).unwrap_err(),
        length
    );
    for n in [8, 63] {
        let psk = "a".repeat(n);
        let got = ap_password(&format!(r#"{{"ap_psk":"{psk}"}}"#)).unwrap();
        assert_eq!(got.expose(), psk.as_bytes());
    }
    assert_eq!(
        ap_password(&format!(r#"{{"ap_psk":"{}"}}"#, "a".repeat(64))).unwrap_err(),
        ApiError::InvalidBody
    );
    for body in [
        r#"{"ap_psk":"tab\there"}"#,
        r#"{"ap_psk":"caf\u00e9-test"}"#,
        r#"{"ap_psk":"café-test"}"#,
    ] {
        assert_eq!(
            ap_password(body).unwrap_err(),
            format_error("ap_psk"),
            "{body}"
        );
    }
    assert_eq!(ap_password("{}").unwrap_err(), ApiError::InvalidBody);
    assert_eq!(
        ap_password(r#"{"ap_psk":null}"#).unwrap_err(),
        ApiError::InvalidBody
    );
}

/// A `Call` is held across the awaits of every HTTP task: it stays the size of a gated body, its
/// access and its tags. The parsed schedule of `m2-schedule-boost` broke the link of the firmware.
#[test]
fn a_call_stays_six_words() {
    assert!(core::mem::size_of::<Call<'_>>() <= 6 * core::mem::size_of::<usize>());
}

/// `m3-controller-installer-tools` 3.1: a page never opens a route whose command it cannot grant, nor
/// the other way round. One body per setting.
#[test]
fn a_controller_route_is_open_for_the_pages_of_its_commands() {
    const CONTROLLER: &str = "/api/v1/installer/controller";
    let calibration = format!("{CONTROLLER}/calibration");
    let display = format!("{CONTROLLER}/display");
    let restart = format!("{CONTROLLER}/restart");
    let bodies = [
        (CONTROLLER, r#"{"cable_detection":true}"#),
        (CONTROLLER, r#"{"max_current_ma":16000}"#),
        (
            CONTROLLER,
            r#"{"hardware_max_current_ma":40000,"confirm":"hardware_max_current_ma"}"#,
        ),
        (CONTROLLER, r#"{"service_level":2}"#),
        (CONTROLLER, r#"{"ground":true}"#),
        (CONTROLLER, r#"{"boot_lock":false,"confirm":"boot_lock"}"#),
        (
            CONTROLLER,
            r#"{"fault_counters":0,"confirm":"fault_counters"}"#,
        ),
        (
            &calibration,
            r#"{"current_calibration":{"scale":214,"offset_ma":0}}"#,
        ),
        (&display, r#"{"display_type":"colour"}"#),
        (&restart, "{}"),
    ];
    let mut covered = Vec::new();
    for (path, body) in bodies {
        let method = if path == restart { "POST" } else { "PUT" };
        let request = req(method.as_bytes(), path.as_bytes(), body.as_bytes());
        let Ok(Call::Installer(InstallerCall::ChangeController(gated), access)) =
            dispatch(&POLICY, &request)
        else {
            panic!("{path} changes no setting of the controller")
        };
        let command = gated.open(&Authorized::mint()).unwrap();
        assert_eq!(crate::auth::access_of(command), access, "{path}: {body}");
        covered.push(path);
    }
    for endpoint in ENDPOINTS.iter().filter(|e| e.method != b"GET") {
        let path = core::str::from_utf8(endpoint.path).unwrap();
        assert!(
            !path.starts_with(CONTROLLER) || covered.contains(&path),
            "{path} has no body here"
        );
    }
}
