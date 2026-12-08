//! Routing scenarios (OpenSpec change `m1-api-v1`, task 2.3), L1.

use api::dto::Mode;
use api::error::ApiError;
use api::guard::HostPolicy;
use api::route::{dispatch, parse_pin_request, Access, Call, Request};
use proptest::prelude::*;

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[[192, 168, 1, 50]],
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

#[test]
fn every_route_resolves() {
    assert!(matches!(get("/api/v1/state"), Ok(Call::GetState)));
    assert!(matches!(get("/api/v1/info?x=1"), Ok(Call::GetInfo)));
    assert!(matches!(
        get("/api/v1/installer/limits"),
        Ok(Call::GetInstallerLimits)
    ));
    assert!(matches!(
        get("/api/v1/installer/system"),
        Ok(Call::GetInstallerSystem)
    ));
    let mut ws = req(b"GET", b"/api/v1/events", b"");
    ws.websocket_upgrade = true;
    assert!(matches!(dispatch(&POLICY, &ws), Ok(Call::Events)));
    assert!(matches!(
        post("/api/v1/commands/mode", r#"{"mode":"off"}"#),
        Ok(Call::SetMode(Mode::Off))
    ));
    assert!(matches!(
        post("/api/v1/commands/permanent-limit", r#"{"limit_ma":10000}"#),
        Ok(Call::SetPermanentLimit { limit_ma: 10000 })
    ));
    assert!(matches!(
        post(
            "/api/v1/commands/temporary-limit",
            r#" {"limit_ma": 8000, "duration_s": 3600} "#
        ),
        Ok(Call::SetTemporaryLimit {
            limit_ma: 8000,
            duration_s: 3600
        })
    ));
    for path in [
        "/api/v1/commands/clear-temporary-limit",
        "/api/v1/commands/pause",
        "/api/v1/commands/resume",
        "/api/v1/auth/logout",
        "/api/v1/installer/restart",
    ] {
        assert!(post(path, "{}").is_ok(), "{path}");
    }
    assert!(matches!(
        post("/api/v1/auth/login", r#"{"pin":"482916"}"#),
        Ok(Call::Login(_))
    ));
    assert!(matches!(
        post("/api/v1/auth/pin", r#"{"new_pin":"482916"}"#),
        Ok(Call::SetPin { .. })
    ));
    assert!(matches!(
        put("/api/v1/installer/limits", r#"{"max_current_ma":16000}"#),
        Ok(Call::PutInstallerLimits(_))
    ));
    assert!(matches!(
        put(
            "/api/v1/installer/system",
            r#"{"nominal_voltage_mv":230000,"hostname":"nova-a1b2c3","wifi_ssid":"home","sntp_server":"pool.ntp.org"}"#
        ),
        Ok(Call::PutInstallerSystem(_))
    ));
    assert!(matches!(
        post(
            "/api/v1/installer/factory-reset",
            r#"{"confirm":"factory-reset","current_pin":"482916"}"#
        ),
        Ok(Call::FactoryReset(_))
    ));
}

#[test]
fn access_levels() {
    assert_eq!(get("/api/v1/state").unwrap().access(), Access::User);
    assert_eq!(
        post("/api/v1/auth/login", r#"{"pin":"482916"}"#)
            .unwrap()
            .access(),
        Access::Open
    );
    assert_eq!(
        post("/api/v1/installer/restart", "{}").unwrap().access(),
        Access::Installer
    );
    assert_eq!(
        post("/api/v1/auth/pin", "{}").unwrap().access(),
        Access::ClaimOrInstaller
    );
}

#[test]
fn scenario_misspelled_field() {
    let err = post("/api/v1/commands/permanent-limit", r#"{"limit_a": 10}"#).unwrap_err();
    assert_eq!(err, ApiError::InvalidBody);
    assert_eq!((err.status(), err.code()), (400, "invalid_body"));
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
        r#"{"limit_ma":4294967296}"#,
        r#"{"limit_ma":10.5}"#,
        r#"{"limit_ma":10000,"extra":1}"#,
        r#"{"limit_ma":10000,"limit_ma":1}"#,
        r#"{"limit_ma":10000} x"#,
        "{}",
    ] {
        assert_eq!(post(p, body).unwrap_err(), ApiError::InvalidBody, "{body}");
    }
    assert_eq!(
        post("/api/v1/commands/mode", r#"{"mode":"solar"}"#).unwrap_err(),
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
    let err = put("/api/v1/installer/limits", r#"{"max_current_ma":100000}"#).unwrap_err();
    assert_eq!(err, invalid_field("max_current_ma", 6000, 80000));
    assert_eq!(err.status(), 422);
    assert_eq!(
        put("/api/v1/installer/limits", r#"{"max_current_ma":5999}"#).unwrap_err(),
        err
    );
    // Beyond u32 is a wrong type: 400.
    assert_eq!(
        put(
            "/api/v1/installer/limits",
            r#"{"max_current_ma":4294967296}"#
        )
        .unwrap_err(),
        ApiError::InvalidBody
    );
}

#[test]
fn pin_request_is_parsed_after_the_session_check() {
    // The route layer never answers 400/422 for /auth/pin: the auth layer checks the session first.
    assert!(matches!(
        post("/api/v1/auth/pin", "garbage"),
        Ok(Call::SetPin { .. })
    ));
    assert_eq!(
        parse_pin_request(br#"{"new_pin":"12345"}"#).unwrap_err(),
        invalid_field("new_pin", 6, 32)
    );
    assert_eq!(
        parse_pin_request(r#"{"new_pin":"123456é"}"#.as_bytes()).unwrap_err(),
        invalid_field("new_pin", 6, 32)
    );
    assert_eq!(
        parse_pin_request(br#"{"new_pin":"123456789012345678901234567890123"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        parse_pin_request(br#"{"new_pin":"482916","current_pin":null}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    let ok = parse_pin_request(br#"{"new_pin":"482916","current_pin":"111111"}"#).unwrap();
    assert_eq!(ok.current_pin.as_deref(), Some("111111"));
    // Escaped quote and backslash are printable ASCII and must survive decoding.
    let esc = parse_pin_request(br#"{"new_pin":"a\"b\\cde"}"#).unwrap();
    assert_eq!(esc.new_pin.as_str(), "a\"b\\cde");
}

#[test]
fn system_resource_validation() {
    let body = |v: &str, host: &str, psk: &str| {
        format!(
            r#"{{"nominal_voltage_mv":{v},"hostname":"{host}","wifi_ssid":"x","sntp_server":""{psk}}}"#
        )
    };
    let p = "/api/v1/installer/system";
    assert!(put(p, &body("230000", "nova", "")).is_ok());
    assert!(put(p, &body("230000", "nova", r#","wifi_psk":"""#)).is_ok());
    assert!(put(p, &body("230000", "nova", r#","wifi_psk":"longenough""#)).is_ok());
    assert_eq!(
        put(p, &body("90000", "nova", "")).unwrap_err(),
        invalid_field("nominal_voltage_mv", 100_000, 260_000)
    );
    for host in ["", "-nova", "nova-", "No", "a.b", "a b"] {
        assert_eq!(
            put(p, &body("230000", host, "")).unwrap_err(),
            invalid_field("hostname", 1, 32),
            "{host:?}"
        );
    }
    assert_eq!(
        put(p, &body("230000", "nova", r#","wifi_psk":"short""#)).unwrap_err(),
        invalid_field("wifi_psk", 8, 63)
    );
    // A string over its buffer is a wrong type.
    let long_host = "a".repeat(33);
    assert_eq!(
        put(p, &body("230000", &long_host, "")).unwrap_err(),
        ApiError::InvalidBody
    );
}

#[test]
fn unconfirmed_factory_reset_is_400() {
    let p = "/api/v1/installer/factory-reset";
    assert_eq!(
        post(p, r#"{"current_pin":"482916"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
    assert_eq!(
        post(p, r#"{"confirm":"yes","current_pin":"482916"}"#).unwrap_err(),
        ApiError::InvalidBody
    );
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
    for method in [&b"DELETE"[..], b"get"] {
        assert_eq!(
            dispatch(&POLICY, &req(method, b"/api/v1/state", b"")).unwrap_err(),
            ApiError::MethodNotAllowed
        );
    }
    assert_eq!(ApiError::NotFound.status(), 404);
    assert_eq!(ApiError::MethodNotAllowed.status(), 405);
}

#[test]
fn events_without_upgrade_is_426() {
    let err = get("/api/v1/events").unwrap_err();
    assert_eq!((err.status(), err.code()), (426, "upgrade_required"));
}

#[test]
fn guard_runs_first_and_size_and_media_type_apply_to_routes() {
    let mut r = req(b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#);
    r.origin = Some(b"http://evil.example");
    assert_eq!(dispatch(&POLICY, &r).unwrap_err(), ApiError::OriginRejected);
    // Even an unknown path is 403 before 404.
    let mut r = req(b"GET", b"/nope", b"");
    r.host = Some(b"evil.example");
    assert_eq!(dispatch(&POLICY, &r).unwrap_err(), ApiError::OriginRejected);

    let big = [b' '; 2000];
    assert_eq!(
        dispatch(&POLICY, &req(b"POST", b"/api/v1/commands/pause", &big)).unwrap_err(),
        ApiError::BodyTooLarge
    );
    let mut r = req(b"POST", b"/api/v1/commands/mode", br#"{"mode":"off"}"#);
    r.content_type = Some(b"text/plain; application/json");
    assert_eq!(
        dispatch(&POLICY, &r).unwrap_err(),
        ApiError::UnsupportedMediaType
    );
    // Reads need no media type.
    let mut r = req(b"GET", b"/api/v1/state", b"");
    r.content_type = None;
    assert!(dispatch(&POLICY, &r).is_ok());
}

#[test]
fn long_authorization_is_401_on_installer_and_auth_routes_only() {
    let long = [b'a'; 81];
    for (method, path, body) in [
        (&b"POST"[..], &b"/api/v1/installer/restart"[..], &b"{}"[..]),
        (b"GET", b"/api/v1/installer/limits", b""),
        (b"POST", b"/api/v1/auth/logout", b"{}"),
        (b"POST", b"/api/v1/auth/pin", b"{}"),
        (b"POST", b"/api/v1/auth/login", br#"{"pin":"482916"}"#),
    ] {
        let mut r = req(method, path, body);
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

fn known_status(s: u16) -> bool {
    matches!(s, 400 | 401 | 403 | 404 | 405 | 413 | 415 | 422 | 426)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20_000))]

    // Scenario "Arbitrary request": a status code without panic, whatever the bytes.
    #[test]
    fn scenario_arbitrary_request(
        method in prop_oneof![
            Just(b"GET".to_vec()), Just(b"POST".to_vec()), Just(b"PUT".to_vec()),
            proptest::collection::vec(any::<u8>(), 0..8)
        ],
        path in prop_oneof![
            Just(b"/api/v1/commands/mode".to_vec()),
            Just(b"/api/v1/installer/system".to_vec()),
            Just(b"/api/v1/auth/pin".to_vec()),
            Just(b"/api/v1/events".to_vec()),
            proptest::collection::vec(any::<u8>(), 0..100)
        ],
        host in proptest::option::of(prop_oneof![
            Just(b"nova-a1b2c3.local".to_vec()),
            proptest::collection::vec(any::<u8>(), 0..80)
        ]),
        origin in proptest::option::of(proptest::collection::vec(any::<u8>(), 0..140)),
        content_type in proptest::option::of(prop_oneof![
            Just(b"application/json".to_vec()),
            proptest::collection::vec(any::<u8>(), 0..40)
        ]),
        authorization in proptest::option::of(proptest::collection::vec(any::<u8>(), 0..100)),
        upgrade in any::<bool>(),
        body in prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..1100),
            "[ -~]{0,200}".prop_map(String::into_bytes),
            Just(br#"{"new_pin":"482916","current_pin":"\u00"}"#.to_vec()),
        ],
    ) {
        let r = Request {
            method: &method,
            path: &path,
            host: host.as_deref(),
            origin: origin.as_deref(),
            content_type: content_type.as_deref(),
            authorization: authorization.as_deref(),
            websocket_upgrade: upgrade,
            body: &body,
        };
        match dispatch(&POLICY, &r) {
            Ok(call) => {
                if let Call::SetPin { body } = call {
                    // The deferred parse is total as well.
                    let _ = parse_pin_request(body);
                }
            }
            Err(e) => {
                prop_assert!(known_status(e.status()));
                prop_assert!(!e.code().is_empty());
            }
        }
    }
}
