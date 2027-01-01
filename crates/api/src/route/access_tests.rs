//! Who may call each route (`m3-settings-by-subject` tasks 2.1 and 2.2, invariants I1 to I3), L1.
//! [`WHO`] is written apart from `ENDPOINTS`: a route without its line here fails.

use std::format;
use std::vec::Vec;

use config::Pages;

use super::*;
use crate::installer_auth::tests::Rig;
use crate::queue::Slots;
use crate::ws::Interface;

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[],
    extra_host_names: &[],
};

/// `None`: anyone, or a rule of its own (the login, see [`expected`]). `Some`: anyone while one of
/// these pages is open, else an installer session; `Some(&[])` is always a session.
type Who = Option<&'static [&'static str]>;

#[rustfmt::skip] // one route per line
const WHO: &[(&str, &str, Who)] = &[
    ("GET", "/api/v1/state", None),
    ("GET", "/api/v1/info", None),
    ("GET", "/api/v1/history", None),
    ("GET", "/api/v1/events", None),
    ("POST", "/api/v1/commands/mode", None),
    ("POST", "/api/v1/commands/permanent-limit", None),
    ("POST", "/api/v1/commands/temporary-limit", None),
    ("POST", "/api/v1/commands/clear-temporary-limit", None),
    ("POST", "/api/v1/commands/session-limit", None),
    ("POST", "/api/v1/commands/clear-session-limit", None),
    ("POST", "/api/v1/commands/pause", None),
    ("POST", "/api/v1/commands/resume", None),
    ("POST", "/api/v1/commands/boost", None),
    ("POST", "/api/v1/commands/stop-boost", None),
    ("GET", "/api/v1/schedule", None),
    ("PUT", "/api/v1/schedule", Some(&["schedule"])),
    ("GET", "/api/v1/installer/solar", Some(&["solar", "measurements"])),
    ("PUT", "/api/v1/installer/solar", Some(&["solar"])),
    ("GET", "/api/v1/installer/shedding", Some(&["shedding", "measurements"])),
    ("PUT", "/api/v1/installer/shedding", Some(&["shedding"])),
    ("GET", "/api/v1/installer/vehicle", Some(&["vehicle"])),
    ("PUT", "/api/v1/installer/vehicle", Some(&["vehicle"])),
    ("GET", "/api/v1/installer/wake", Some(&["vehicle"])),
    ("PUT", "/api/v1/installer/wake", Some(&["vehicle"])),
    ("GET", "/api/v1/installer/system", Some(&["network"])),
    ("PUT", "/api/v1/installer/system", Some(&["network"])),
    ("PUT", "/api/v1/installer/ap-password", Some(&["network"])),
    ("POST", "/api/v1/installer/wifi-scan", Some(&["network"])),
    ("POST", "/api/v1/installer/wifi-join", Some(&["network"])),
    ("GET", "/api/v1/installer/mqtt", Some(&["mqtt"])),
    ("PUT", "/api/v1/installer/mqtt", Some(&["mqtt"])),
    // Never open (`m6-mqtt-tls` D4).
    ("PUT", "/api/v1/installer/mqtt/certificate", Some(&[])),
    ("DELETE", "/api/v1/installer/mqtt/certificate", Some(&[])),
    ("GET", "/api/v1/installer/measurements", Some(&["solar", "shedding", "mqtt", "measurements"])),
    ("PUT", "/api/v1/installer/measurements", Some(&["measurements"])),
    ("GET", "/api/v1/installer/energy", Some(&["energy"])),
    ("POST", "/api/v1/installer/energy/import", Some(&["energy"])),
    ("POST", "/api/v1/installer/energy/reset", Some(&["energy"])),
    ("POST", "/api/v1/installer/firmware", Some(&["firmware"])),
    ("POST", "/api/v1/installer/firmware/download", Some(&["firmware"])),
    ("POST", "/api/v1/installer/restart", Some(&["network", "firmware"])),
    ("GET", "/api/v1/installer/controller/calibration", Some(&["energy"])),
    ("PUT", "/api/v1/installer/controller/calibration", Some(&["energy"])),
    ("POST", "/api/v1/installer/controller/restart", Some(&["firmware"])),
    // Electrical installation and Safety.
    ("GET", "/api/v1/installer/controller", Some(&[])),
    ("PUT", "/api/v1/installer/controller", Some(&[])),
    // Electrical installation.
    ("GET", "/api/v1/installer/limits", Some(&[])),
    ("PUT", "/api/v1/installer/limits", Some(&[])),
    ("GET", "/api/v1/installer/voltage", Some(&[])),
    ("PUT", "/api/v1/installer/voltage", Some(&[])),
    // Light and screen.
    ("GET", "/api/v1/installer/controller/display", Some(&["display"])),
    ("PUT", "/api/v1/installer/controller/display", Some(&["display"])),
    ("GET", "/api/v1/installer/led", Some(&["display"])),
    ("PUT", "/api/v1/installer/led", Some(&["display"])),
    ("GET", "/api/v1/installer/display-text", Some(&["display"])),
    ("PUT", "/api/v1/installer/display-text", Some(&["display"])),
    // Access.
    ("GET", "/api/v1/installer/host-names", Some(&[])),
    ("PUT", "/api/v1/installer/host-names", Some(&[])),
    ("PUT", "/api/v1/installer/access", Some(&[])),
    ("GET", "/api/v1/installer/input-token", Some(&[])),
    ("POST", "/api/v1/installer/input-token", Some(&[])),
    ("GET", "/api/v1/installer/rfid", Some(&[])),
    ("PUT", "/api/v1/installer/rfid", Some(&[])),
    ("POST", "/api/v1/installer/rfid/remove", Some(&[])),
    ("POST", "/api/v1/installer/rfid/scan", Some(&[])),
    ("POST", "/api/v1/installer/rfid/cancel", Some(&[])),
    // Of the input token alone, whatever the pages.
    ("POST", "/api/v1/inputs/measurements", None),
    ("POST", "/api/v1/inputs/vehicle", None),
    ("POST", "/api/v1/auth/login", None),
    ("POST", "/api/v1/auth/logout", Some(&[])),
    ("POST", "/api/v1/auth/pin", Some(&[])),
    ("POST", "/api/v1/installer/factory-reset", Some(&[])),
    ("PUT", "/api/v1/installer/console", Some(&[])),
    ("POST", "/api/v1/installer/console/rapi", Some(&[])),
];

const LOGIN: &str = "/api/v1/auth/login";
const REPORTS: [&str; 2] = ["/api/v1/inputs/measurements", "/api/v1/inputs/vehicle"];
const PIN_CHANGE: &str = "/api/v1/auth/pin";
const UPDATES: [&str; 2] = [
    "/api/v1/installer/firmware",
    "/api/v1/installer/firmware/download",
];

fn row(endpoint: &Endpoint) -> (&'static str, &'static str) {
    let text = |bytes| core::str::from_utf8(bytes).unwrap();
    (text(endpoint.method), text(endpoint.path))
}

#[test]
fn every_route_is_open_for_the_pages_decided_and_no_other() {
    for endpoint in ENDPOINTS {
        let (method, path) = row(endpoint);
        let decided = WHO.iter().find(|w| (w.0, w.1) == (method, path));
        let Some((_, _, who)) = decided else {
            panic!("nobody decided who may call {method} {path}: add its line to WHO");
        };
        let pages = endpoint
            .access
            .map(|access| access.needs_one_of().names().collect::<Vec<_>>());
        let who = who.map(<[&str]>::to_vec);
        assert_eq!(pages, who, "{method} {path}");
    }
    for (method, path, _) in WHO {
        let routed = ENDPOINTS.iter().any(|e| row(e) == (*method, *path));
        assert!(routed, "no route {method} {path}");
    }
}

/// D1: two pages may show a setting, one may change it. The restart stores nothing.
#[test]
fn a_write_that_stores_a_setting_names_one_page_at_most() {
    for endpoint in ENDPOINTS.iter().filter(|e| e.method != b"GET") {
        let (_, path) = row(endpoint);
        let pages = endpoint
            .access
            .map_or(0, |a| a.needs_one_of().names().count());
        assert!(
            pages <= 1 || path == "/api/v1/installer/restart",
            "{path} is a write of {pages} pages"
        );
    }
}

/// The body that no route takes: the access check, then, has already passed when it is refused.
const GARBAGE: &[u8] = b"garbage";

fn request<'a>(method: &'a str, path: &'a str, authorization: Option<&'a [u8]>) -> Request<'a> {
    Request {
        method: method.as_bytes(),
        path: path.as_bytes(),
        query: &[],
        host: Some(b"nova-a1b2c3.local"),
        origin: None,
        content_type: Some(if (method, path.as_bytes()) == ("PUT", CERTIFICATE_PATH) {
            b"application/octet-stream"
        } else {
            b"application/json"
        }),
        authorization,
        websocket_upgrade: true,
        body: GARBAGE,
    }
}

/// Answers the call as the firmware does, up to the first thing that is not the access check. No
/// default arm: a new kind of call is added here with its handler.
fn answer(rig: &mut Rig, call: Call<'_>, authorization: Option<&[u8]>) -> Result<(), ApiError> {
    let now_ms = rig.now_ms;
    let auth = &mut rig.auth;
    match call {
        Call::GetState
        | Call::GetInfo
        | Call::GetHistory
        | Call::GetSchedule
        | Call::Events
        | Call::Command(_) => Ok(()),
        Call::PutSchedule(gated) => {
            let body = auth.open(gated, authorization, now_ms)?;
            assert_eq!(body, GARBAGE);
            Ok(())
        }
        Call::InputReport(report) => rig.report(report, authorization),
        Call::Login(gated) => auth.begin_login(gated, now_ms).map(drop),
        Call::Logout(gated) => auth.open(gated, authorization, now_ms),
        Call::SetPin(gated) => auth
            .set_pin(gated, authorization, now_ms, [1; 16], 1_000)
            .map(drop),
        Call::SetAccess(gated) => auth.set_access(gated, authorization, now_ms).map(drop),
        Call::ChangeInputToken(gated) => auth
            .begin_token_change(gated, authorization, now_ms, None, Ok(()))
            .map(drop),
        Call::Installer(_, access) => auth.authorize(access, authorization, now_ms).map(drop),
        Call::WifiJoin(gated) => {
            let station = Interface::Station;
            crate::wifi_join::admit(auth, gated, authorization, now_ms, station, "home").map(drop)
        }
        Call::PutConsole(gated) => auth.put_console(gated, authorization, now_ms).map(drop),
        Call::ConsoleRapi(gated) => auth
            .begin_console_command(gated, authorization, now_ms)
            .map(drop),
        Call::Restart(gated) => {
            crate::reset::restart(auth, gated, authorization, now_ms, &Slots::new()).map(drop)
        }
        Call::FactoryReset(gated) => auth
            .begin_factory_reset(gated, authorization, now_ms, false)
            .map(drop),
    }
}

/// The refusal of the access check, or `None` when the request came through it.
fn refusal(
    rig: &mut Rig,
    method: &str,
    path: &str,
    authorization: Option<&[u8]>,
) -> Option<ApiError> {
    let outcome = if UPDATES.contains(&path) {
        let now_ms = rig.now_ms;
        rig.auth
            .begin_firmware_update(authorization, None, now_ms, || Ok(()))
            .map(drop)
    } else {
        dispatch(&POLICY, &request(method, path, authorization))
            .and_then(|call| answer(rig, call, authorization))
    };
    match outcome {
        Ok(()) | Err(ApiError::InvalidBody) => None,
        Err(e) => Some(e),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unit {
    Claimed,
    NoPassword,
    LostCredentials,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Header {
    Absent,
    Unknown,
    /// 81 bytes, as a proxy may add.
    TooLong,
    LiveSession,
}

/// The rule of D2 in words, not a call to the code under test.
fn expected(path: &str, who: Who, unit: Unit, open: &[&str], header: Header) -> Option<ApiError> {
    let without_password = match unit {
        Unit::Claimed => None,
        Unit::NoPassword => Some(ApiError::PinNotSet),
        Unit::LostCredentials => Some(ApiError::RecoveryRequired),
    };
    if path == LOGIN {
        let too_long = (header == Header::TooLong).then_some(ApiError::Unauthorized);
        return too_long.or(without_password);
    }
    if REPORTS.contains(&path) {
        return Some(ApiError::Unauthorized); // a session is not the input token
    }
    let pages = who?;
    if pages.iter().any(|page| open.contains(page)) {
        return None;
    }
    if header == Header::TooLong {
        return Some(ApiError::Unauthorized);
    }
    if path == PIN_CHANGE && unit == Unit::NoPassword {
        return None; // the first password
    }
    match header {
        _ if without_password.is_some() => without_password,
        // A session alone does not start an update.
        Header::LiveSession if UPDATES.contains(&path) => Some(ApiError::PinRequired),
        Header::LiveSession => None,
        _ => Some(ApiError::Unauthorized),
    }
}

/// Every route, on `rig` where `open` are the open pages, with and without a session.
fn check_every_route(rig: &mut Rig, unit: Unit, open: &[&str], live: Option<&[u8]>) {
    let unknown: &[u8] = b"Bearer 0123456789abcdef0123456789abcdef";
    let headers = [
        (Header::Absent, None),
        (Header::Unknown, Some(unknown)),
        (Header::TooLong, Some(&[b'a'; 81][..])),
    ];
    let live = live.map(|token| (Header::LiveSession, Some(token)));
    for (header, authorization) in headers.into_iter().chain(live) {
        for &(method, path, who) in WHO {
            assert_eq!(
                refusal(rig, method, path, authorization),
                expected(path, who, unit, open, header),
                "{method} {path}, open: {open:?}, {unit:?}, header: {header:?}"
            );
        }
    }
}

/// I1 and I2: for no open page, each one alone and all of them.
#[test]
fn each_open_page_opens_its_own_routes_and_no_other() {
    let alone = Pages::NAMED.iter().map(|(_, page)| *page);
    for pages in [Pages::NONE, Pages::ALL].into_iter().chain(alone) {
        let mut rig = Rig::claimed("482916");
        rig.choose_open_pages(pages, "482916");
        let live = rig.login("482916").unwrap();
        let open: Vec<_> = pages.names().collect();
        check_every_route(&mut rig, Unit::Claimed, &open, Some(&live));
    }
}

/// Spec `api-auth` "Light and screen on an updated unit" (`m4-status-led`,
/// `m4-controller-display`): the nine pages of before stay open, and Light and screen asks for the
/// password.
#[test]
fn scenario_light_and_screen_on_an_updated_unit() {
    let before = Pages::NAMED.iter().filter(|(name, _)| *name != "display");
    let before = before.fold(Pages::NONE, |all, (_, page)| all.with(*page));
    let mut rig = Rig::claimed("482916");
    rig.choose_open_pages(before, "482916");
    let open: Vec<_> = before.names().collect();
    assert_eq!(open.len(), 9);
    check_every_route(&mut rig, Unit::Claimed, &open, None);
}

/// I2.
#[test]
fn without_a_known_password_no_page_but_schedule_is_open() {
    check_every_route(&mut Rig::fresh(), Unit::NoPassword, &["schedule"], None);
    let mut lost = Rig::lost_credentials();
    check_every_route(&mut lost, Unit::LostCredentials, &[], None);
}

/// Whether the call only reads. No default arm, as in [`answer`].
fn only_reads(call: &Call<'_>) -> bool {
    match call {
        Call::GetState | Call::GetInfo | Call::GetHistory | Call::GetSchedule | Call::Events => {
            true
        }
        Call::Installer(call, _) => match call {
            // `$GU`, which reads.
            InstallerCall::GetEnergy(_)
            | InstallerCall::GetLimits(_)
            | InstallerCall::GetSystem(_)
            | InstallerCall::GetVoltage(_)
            | InstallerCall::GetHostNames(_)
            | InstallerCall::GetWake(_)
            | InstallerCall::GetLed(_)
            | InstallerCall::GetDisplayText(_)
            | InstallerCall::GetMqtt(_)
            | InstallerCall::GetMeasurements(_)
            | InstallerCall::GetVehicle(_)
            | InstallerCall::GetShedding(_)
            | InstallerCall::GetSolar(_)
            | InstallerCall::GetController(_)
            | InstallerCall::GetInputToken(_)
            | InstallerCall::GetRfid(_) => true,
            InstallerCall::PutLimits(_)
            | InstallerCall::ImportEnergy(_)
            | InstallerCall::ResetEnergy(_)
            | InstallerCall::PutSystem(_)
            | InstallerCall::PutMqtt(_)
            | InstallerCall::PutCertificate(_)
            | InstallerCall::DeleteCertificate(_)
            | InstallerCall::PutMeasurements(_)
            | InstallerCall::PutVehicle(_)
            | InstallerCall::PutShedding(_)
            | InstallerCall::PutSolar(_)
            | InstallerCall::PutApPassword(_)
            | InstallerCall::WifiScan(_)
            | InstallerCall::ChangeController(_)
            | InstallerCall::PutRfid(_)
            | InstallerCall::RemoveBadge(_)
            | InstallerCall::ScanBadge(_)
            | InstallerCall::CancelScan(_) => false,
        },
        Call::PutSchedule(_)
        | Call::Command(_)
        | Call::InputReport(_)
        | Call::Login(_)
        | Call::Logout(_)
        | Call::SetPin(_)
        | Call::SetAccess(_)
        | Call::ChangeInputToken(_)
        | Call::WifiJoin(_)
        | Call::PutConsole(_)
        | Call::ConsoleRapi(_)
        | Call::Restart(_)
        | Call::FactoryReset(_) => false,
    }
}

/// I3. A browser sends a GET to another site without asking, so none may change anything.
#[test]
fn a_get_only_reads() {
    for endpoint in ENDPOINTS.iter().filter(|e| e.method == b"GET") {
        let (method, path) = row(endpoint);
        let call = dispatch(&POLICY, &request(method, path, None)).unwrap();
        assert!(only_reads(&call), "{path}");
    }
}

/// I3 for every row, those of a page that can be open first of all: nothing of the request but its
/// headers is looked at. `firmware_update/tests.rs` does the same for the upload, which does not come
/// through here.
#[test]
fn every_route_refuses_other_web_sites_before_its_body() {
    for endpoint in ENDPOINTS {
        let (method, path) = row(endpoint);
        let own = request(method, path, None);
        let evil = Some(&b"http://evil.example"[..]);
        for (host, origin) in [
            (None, None),
            (Some(&b"evil.example"[..]), None),
            (Some(b"evil.example"), evil),
            (own.host, evil),
            (own.host, Some(b"https://nova-a1b2c3.local.evil.example")),
            (own.host, Some(b"null")),
        ] {
            let foreign = Request {
                host,
                origin,
                ..own
            };
            assert_eq!(
                dispatch(&POLICY, &foreign).unwrap_err(),
                ApiError::OriginRejected,
                "{foreign:?}"
            );
        }
        // Another port of an allowed name passes for a read, whose answer the browser withholds. For
        // a write it must ask first, and is told no.
        let other_port = Some(&b"https://nova-a1b2c3.local:8443"[..]);
        let preflight = Request {
            method: b"OPTIONS",
            origin: other_port,
            ..own
        };
        assert_eq!(
            dispatch(&POLICY, &preflight).unwrap_err(),
            ApiError::MethodNotAllowed,
            "{path}"
        );
        if method == "GET" {
            continue;
        }
        // The types that a browser sends without asking, and none at all.
        for content_type in [
            None,
            Some(&b"text/plain"[..]),
            Some(b"application/x-www-form-urlencoded"),
            Some(b"multipart/form-data; boundary=x"),
        ] {
            let write = Request {
                origin: other_port,
                content_type,
                ..own
            };
            assert_eq!(
                dispatch(&POLICY, &write).unwrap_err(),
                ApiError::UnsupportedMediaType,
                "{write:?}"
            );
        }
    }
}

/// A row with a constructor that closes nothing would answer 400 before the access check, and one
/// without a decision would never ask.
#[test]
fn a_body_is_closed_exactly_where_access_is_checked() {
    for endpoint in ENDPOINTS {
        let (method, path) = row(endpoint);
        if UPDATES.contains(&path) {
            continue;
        }
        let call = format!("{:?}", dispatch(&POLICY, &request(method, path, None)));
        let closed = call.contains("<withheld>)");
        let checked = endpoint.access.is_some() || path == LOGIN || REPORTS.contains(&path);
        assert_eq!(closed, checked, "{method} {path}: {call}");
    }
}
