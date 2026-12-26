//! What `dispatch` answers to every method and path, and in which order it refuses (OpenSpec change
//! `http-route-table`, design D5), L1. The paths are written out here on purpose and nothing of the
//! router but `dispatch` is used, so that this file passes unchanged before and after the change.

use std::format;
use std::string::String;
use std::vec::Vec;

use api::guard::HostPolicy;
use api::route::{dispatch, Call, Request};
use core::net::Ipv4Addr;

use Fault::*;

const POLICY: HostPolicy = HostPolicy {
    hostname: "nova-a1b2c3",
    ipv4: &[Ipv4Addr::new(192, 168, 1, 50)],
    extra_host_names: &[],
};

/// One way to break a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    ForeignHost,
    ForeignOrigin,
    UnknownPath,
    WrongMethod,
    BodyTooLong,
    WrongMediaType,
    /// An `Authorization` header of 81 bytes.
    LongToken,
    MalformedBody,
    NoUpgrade,
}

/// The order of the refusals: of several faults, the first one in this list is answered.
const ORDER: &[(Fault, &str)] = &[
    (ForeignHost, "403 origin_rejected"),
    (ForeignOrigin, "403 origin_rejected"),
    (UnknownPath, "404 not_found"),
    (WrongMethod, "405 method_not_allowed"),
    (BodyTooLong, "413 body_too_large"),
    (WrongMediaType, "415 unsupported_media_type"),
    (LongToken, "401 unauthorized"),
    (MalformedBody, "400 invalid_body"),
    (NoUpgrade, "426 upgrade_required"),
];

/// Method, path, a good body, the check of its own that the route makes last, and the outcome.
type Row = (
    &'static str,
    &'static str,
    &'static str,
    Option<Fault>,
    &'static str,
);

/// A route that reads `Authorization` leaves its body for after access control, and a route that
/// checks its body here does not read `Authorization`: no route makes both checks.
const TOKEN: Option<Fault> = Some(LongToken);
const BODY: Option<Fault> = Some(MalformedBody);

#[rustfmt::skip] // one row per line
const ROUTES: &[Row] = &[
    ("GET", "/api/v1/state", "", None, "GetState"),
    ("GET", "/api/v1/info", "", None, "GetInfo"),
    ("GET", "/api/v1/events", "", Some(NoUpgrade), "Events"),
    ("GET", "/api/v1/schedule", "", None, "GetSchedule"),
    // The raw body goes to the handler, which reads it.
    ("PUT", "/api/v1/schedule", "{}", None, "PutSchedule"),

    ("POST", "/api/v1/commands/mode", r#"{"mode":"solar"}"#, BODY, "SetMode(Solar)"),
    ("POST", "/api/v1/commands/permanent-limit", r#"{"limit_ma":10000}"#, BODY, "SetPermanentLimit { limit_ma: 10000 }"),
    ("POST", "/api/v1/commands/temporary-limit", r#"{"limit_ma":8000,"duration_s":600}"#, BODY, "SetTemporaryLimit { limit_ma: 8000, duration_s: 600 }"),
    ("POST", "/api/v1/commands/clear-temporary-limit", "{}", BODY, "ClearTemporaryLimit"),
    ("POST", "/api/v1/commands/session-limit", r#"{"energy_wh":9000}"#, BODY, "SetSessionLimit(EnergyWh(9000))"),
    ("POST", "/api/v1/commands/clear-session-limit", "{}", BODY, "ClearSessionLimit"),
    ("POST", "/api/v1/commands/pause", "{}", BODY, "Pause"),
    ("POST", "/api/v1/commands/resume", "{}", BODY, "Resume"),
    ("POST", "/api/v1/commands/boost", r#"{"duration_s":900}"#, BODY, "Boost { duration_s: Some(900) }"),
    ("POST", "/api/v1/commands/stop-boost", "{}", BODY, "StopBoost"),

    ("POST", "/api/v1/auth/login", "{}", TOKEN, "Login"),
    ("POST", "/api/v1/auth/logout", "{}", TOKEN, "Logout"),
    ("POST", "/api/v1/auth/pin", "{}", TOKEN, "SetPin"),

    ("GET", "/api/v1/installer/limits", "", TOKEN, "GetLimits"),
    ("PUT", "/api/v1/installer/limits", "{}", TOKEN, "PutLimits"),
    ("GET", "/api/v1/installer/energy", "", TOKEN, "GetEnergy"),
    ("POST", "/api/v1/installer/energy/import", "{}", TOKEN, "ImportEnergy"),
    ("POST", "/api/v1/installer/energy/reset", "{}", TOKEN, "ResetEnergy"),
    ("GET", "/api/v1/installer/system", "", TOKEN, "GetSystem"),
    ("PUT", "/api/v1/installer/system", "{}", TOKEN, "PutSystem"),
    ("GET", "/api/v1/installer/mqtt", "", TOKEN, "GetMqtt"),
    ("PUT", "/api/v1/installer/mqtt", "{}", TOKEN, "PutMqtt"),
    ("GET", "/api/v1/installer/measurements", "", TOKEN, "GetMeasurements"),
    ("PUT", "/api/v1/installer/measurements", "{}", TOKEN, "PutMeasurements"),
    ("GET", "/api/v1/installer/vehicle", "", TOKEN, "GetVehicle"),
    ("PUT", "/api/v1/installer/vehicle", "{}", TOKEN, "PutVehicle"),
    ("GET", "/api/v1/installer/shedding", "", TOKEN, "GetShedding"),
    ("PUT", "/api/v1/installer/shedding", "{}", TOKEN, "PutShedding"),
    ("GET", "/api/v1/installer/solar", "", TOKEN, "GetSolar"),
    ("PUT", "/api/v1/installer/solar", "{}", TOKEN, "PutSolar"),
    ("PUT", "/api/v1/installer/ap-password", "{}", TOKEN, "PutApPassword"),
    ("POST", "/api/v1/installer/restart", "{}", TOKEN, "Restart"),
    ("POST", "/api/v1/installer/wifi-scan", "{}", TOKEN, "WifiScan"),
    ("POST", "/api/v1/installer/wifi-join", "{}", TOKEN, "WifiJoin"),
    ("POST", "/api/v1/installer/factory-reset", "{}", TOKEN, "FactoryReset"),
    ("PUT", "/api/v1/installer/console", "{}", TOKEN, "PutConsole"),
    ("POST", "/api/v1/installer/console/rapi", "{}", TOKEN, "ConsoleRapi"),
    // The upload streams its body and never comes through `dispatch`: only its 405 matters.
    ("POST", "/api/v1/installer/firmware", "{}", TOKEN, "404 not_found"),
];

/// The name of a call, taken from its `Debug` so that this file names no variant, without what the
/// change may move: the group around a call, and the word `Installer` in a name. A payload that
/// `dispatch` parsed is part of the name, the raw bytes of a schedule are not.
fn name(call: &Call) -> String {
    let shown = format!("{call:?}").replace("(Gated(<withheld>))", "");
    ["Command(", "Installer("]
        .iter()
        .find_map(|group| shown.strip_prefix(group)?.strip_suffix(')'))
        .unwrap_or(&shown)
        .split("([")
        .next()
        .unwrap_or_default()
        .replace("Installer", "")
}

fn outcome(req: &Request) -> String {
    match dispatch(&POLICY, req) {
        Ok(call) => name(&call),
        Err(e) => format!("{} {}", e.status(), e.code()),
    }
}

/// A request without a fault for any route: it asks for an upgrade too, which only the event stream
/// looks at.
fn good<'a>(method: &'a str, path: &'a str, body: &'a str) -> Request<'a> {
    Request {
        method: method.as_bytes(),
        path: path.as_bytes(),
        query: b"",
        host: Some(b"nova-a1b2c3.local"),
        origin: Some(b"http://nova-a1b2c3.local"),
        content_type: Some(b"application/json"),
        authorization: Some(&[b'a'; 80]),
        websocket_upgrade: true,
        body: body.as_bytes(),
    }
}

/// The outcome of a good request with these faults added.
fn outcome_with(&(method, path, body, ..): &Row, faults: &[Fault]) -> String {
    let unknown = format!("{path}/x");
    let mut req = good(method, path, body);
    for fault in faults {
        match fault {
            ForeignHost => req.host = Some(b"evil.example"),
            ForeignOrigin => req.origin = Some(b"http://evil.example"),
            UnknownPath => req.path = unknown.as_bytes(),
            WrongMethod => req.method = b"HEAD",
            BodyTooLong => req.body = &[b' '; 1025],
            WrongMediaType => req.content_type = Some(b"text/plain"),
            LongToken => req.authorization = Some(&[b'a'; 81]),
            MalformedBody if !faults.contains(&BodyTooLong) => req.body = b"garbage",
            MalformedBody => {}
            NoUpgrade => req.websocket_upgrade = false,
        }
    }
    outcome(&req)
}

fn expected(&(method, _, _, last, good): &Row, faults: &[Fault]) -> &'static str {
    let looked_at = |fault: Fault| match fault {
        WrongMediaType => method != "GET",
        LongToken | MalformedBody | NoUpgrade => last == Some(fault),
        _ => true,
    };
    ORDER
        .iter()
        .find(|(fault, _)| faults.contains(fault) && looked_at(*fault))
        .map_or(good, |(_, refusal)| refusal)
}

/// Every route with every combination of faults, none included.
#[test]
fn every_route_refuses_in_the_same_order() {
    for row in ROUTES {
        for chosen in 0u32..1 << ORDER.len() {
            let faults: Vec<Fault> = ORDER
                .iter()
                .enumerate()
                .filter(|(i, _)| chosen & 1 << i != 0)
                .map(|(_, (fault, _))| *fault)
                .collect();
            assert_eq!(
                outcome_with(row, &faults),
                expected(row, &faults),
                "{} {} {faults:?}",
                row.0,
                row.1
            );
        }
    }
}

#[test]
fn every_path_with_every_method() {
    for (_, path, ..) in ROUTES {
        for method in [
            "GET", "POST", "PUT", "HEAD", "DELETE", "PATCH", "OPTIONS", "BREW", "get", "",
        ] {
            let row = ROUTES.iter().find(|r| r.0 == method && r.1 == *path);
            let (body, expected) = row.map_or(("{}", "405 method_not_allowed"), |r| (r.2, r.4));
            assert_eq!(
                outcome(&good(method, path, body)),
                expected,
                "{method} {path}"
            );
        }
    }
}

#[test]
fn unknown_paths_are_404_whatever_the_method() {
    for path in [
        "",
        "/",
        "/api/v1",
        "/api/v1/",
        "/api/v1/state/",
        "/api/v2/state",
        "/API/v1/state",
        "/api/v1/%73tate",
        "/api/v1/commands",
        "/api/v1/installer",
        "/api/v1/installer/energy/",
        "/debug/stats",
    ] {
        for method in ["GET", "POST", "PUT", "HEAD", "BREW"] {
            assert_eq!(
                outcome(&good(method, path, "{}")),
                "404 not_found",
                "{method} {path}"
            );
        }
    }
}

/// A query changes nothing, in the path or apart from it, up to a path of 64 bytes with its query.
#[test]
fn a_query_string_is_ignored() {
    for &(method, path, body, _, expected) in ROUTES {
        for query in ["?", "?x=1", "?/api/v1/info"] {
            let path = format!("{path}{query}");
            let outcome = outcome(&good(method, &path, body));
            assert_eq!(outcome, expected, "{method} {path}");
        }
        let mut req = good(method, path, body);
        req.query = b"confirm=foreign-image";
        assert_eq!(outcome(&req), expected, "{method} {path}");
    }
    for (length, expected) in [(64, "GetState"), (65, "404 not_found")] {
        let path = format!("{:a<length$}", "/api/v1/state?");
        assert_eq!(outcome(&good("GET", &path, "")), expected, "{length}");
    }
}

/// The largest body and an empty one, a media type spelled otherwise, and absent headers, which count
/// as wrong where one is needed.
#[test]
fn bounds_and_absent_headers() {
    for row in ROUTES {
        let &(method, path, body, last, expected) = row;
        let padded = format!("{body:<1024}");
        assert_eq!(outcome(&good(method, path, &padded)), expected, "{path}");

        let mut req = good(method, path, body);
        (req.origin, req.authorization) = (None, None);
        assert_eq!(outcome(&req), expected, "{method} {path}");
        req.host = None;
        assert_eq!(outcome(&req), "403 origin_rejected", "{method} {path}");

        let mut req = good(method, path, body);
        req.content_type = None;
        let no_media_type = if method == "GET" {
            expected
        } else {
            "415 unsupported_media_type"
        };
        assert_eq!(outcome(&req), no_media_type, "{method} {path}");

        let mut req = good(method, path, "");
        req.content_type = Some(b"Application/JSON; charset=UTF-8");
        let empty_body = if last == BODY {
            "400 invalid_body"
        } else {
            expected
        };
        assert_eq!(outcome(&req), empty_body, "{method} {path}");
    }
}
