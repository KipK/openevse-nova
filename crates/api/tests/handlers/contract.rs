//! Task 3.3: scenario "Response matches the contract". One sample per route and per error code
//! is written to `target/api-samples/`, and `api/check.sh` validates them against
//! `api/openapi.yaml`. This test also checks that the routes and the codes it covers are exactly
//! the ones the contract lists, so a new route or code without a sample fails here.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use api::error::ApiError;
use api::render::{
    self, EmptyDoc, InstallerLimitsDoc, InstallerSystemDoc, LoginResult, RestartRequired,
};
use api::state::{info_doc, state_doc, StateContext};
use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::Rejected;
use evse_core::constraints::{Gate, Gates};

use crate::commands::{charging, post};
use crate::samples::{error_exchange, exchange, request, route, write, Exchange};

fn openapi() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/openapi.yaml");
    fs::read_to_string(path).expect("api/openapi.yaml")
}

/// `(METHOD, path)` of every operation in the contract.
fn contract_routes(doc: &str) -> BTreeSet<(String, String)> {
    let paths = doc.split("\ncomponents:").next().expect("paths come first");
    let mut routes = BTreeSet::new();
    let mut path = None;
    for line in paths.lines() {
        if let Some(p) = line.strip_prefix("  /").and_then(|l| l.strip_suffix(':')) {
            path = Some(format!("/{p}"));
        } else if let Some(m) = line.strip_prefix("    ").and_then(|l| l.strip_suffix(':')) {
            if matches!(m, "get" | "post" | "put") {
                routes.insert((m.to_uppercase(), path.clone().expect("a path first")));
            }
        }
    }
    routes
}

/// Every error `code` constant of the contract (the schemas after `ErrorInvalidBody`).
fn contract_codes(doc: &str) -> BTreeSet<String> {
    let errors = doc
        .split("\n    ErrorInvalidBody:")
        .nth(1)
        .expect("error schemas");
    errors
        .lines()
        .filter_map(|l| l.trim().strip_prefix("const: "))
        .map(str::to_owned)
        .collect()
}

fn gates(list: &[Gate]) -> Gates {
    let mut g = Gates::NONE;
    for gate in list {
        g.insert(*gate);
    }
    g
}

/// One value of every [`ApiError`] variant, with the status the design (D4) gives it.
fn every_error() -> Vec<(&'static str, ApiError, u16)> {
    vec![
        ("invalid_body", ApiError::InvalidBody, 400),
        ("not_found", ApiError::NotFound, 404),
        ("method_not_allowed", ApiError::MethodNotAllowed, 405),
        ("body_too_large", ApiError::BodyTooLarge, 413),
        (
            "unsupported_media_type",
            ApiError::UnsupportedMediaType,
            415,
        ),
        ("origin_rejected", ApiError::OriginRejected, 403),
        ("unauthorized", ApiError::Unauthorized, 401),
        ("wrong_pin", ApiError::WrongPin, 401),
        ("pin_not_set", ApiError::PinNotSet, 409),
        ("pin_already_set", ApiError::PinAlreadySet, 409),
        ("recovery_required", ApiError::RecoveryRequired, 409),
        ("locked_out", ApiError::LockedOut { retry_after_s: 30 }, 429),
        (
            "limit_out_of_range",
            Rejected::LimitOutOfRange {
                min_ma: 6000,
                max_ma: 32_000,
            }
            .into(),
            422,
        ),
        (
            "duration_out_of_range",
            Rejected::DurationOutOfRange {
                min_s: 60,
                max_s: 86_400,
            }
            .into(),
            422,
        ),
        (
            "invalid_field",
            ApiError::InvalidField {
                field: "max_current_ma",
                min: Some(6000),
                max: Some(80_000),
            },
            422,
        ),
        ("clock_not_set", Rejected::ClockNotSet.into(), 409),
        ("mode_off", Rejected::ModeOff.into(), 409),
        (
            "gate_closed",
            Rejected::GateClosed(gates(&[Gate::HeartbeatUnavailable, Gate::BelowMinimum])).into(),
            409,
        ),
        (
            "controller_disabled",
            Rejected::ControllerDisabled.into(),
            409,
        ),
        (
            "too_soon",
            Rejected::TooSoon { retry_after_s: 50 }.into(),
            409,
        ),
        ("busy", ApiError::Busy, 503),
        ("outcome_unknown", ApiError::OutcomeUnknown, 504),
        ("stored_apply_pending", ApiError::StoredApplyPending, 504),
        ("storage_error", ApiError::StorageError, 503),
        ("pause_not_confirmed", ApiError::PauseNotConfirmed, 503),
        ("too_many_clients", ApiError::TooManyClients, 503),
        ("upgrade_required", ApiError::UpgradeRequired, 426),
    ]
}

#[test]
fn scenario_response_matches_the_contract_for_every_error_code() {
    let doc = openapi();
    let mut covered = BTreeSet::new();
    for (case, e, status) in every_error() {
        let ex = error_exchange(e);
        assert_eq!(ex.status, status, "{case}");
        assert!(
            ex.body
                .starts_with(&format!(r#"{{"error":{{"code":"{case}""#)),
            "{}",
            ex.body
        );
        assert_eq!(
            ex.retry_after_s.is_some(),
            status == 429,
            "Retry-After only on 429"
        );
        write("Error", case, &ex);
        covered.insert(case.to_owned());
    }
    // An `invalid_field` for a format rule has no bounds, and the bounds are optional.
    let format_rule = error_exchange(ApiError::InvalidField {
        field: "hostname",
        min: None,
        max: None,
    });
    assert_eq!(
        format_rule.body,
        r#"{"error":{"code":"invalid_field","field":"hostname"}}"#
    );
    write("Error", "invalid_field_format", &format_rule);
    assert_eq!(
        covered,
        contract_codes(&doc),
        "codes tested vs codes in the contract"
    );
}

#[test]
fn errors_produced_by_the_router_use_the_codes_of_the_design() {
    let big = "x".repeat(1025);
    let cases = [
        (
            request(
                "POST",
                "/api/v1/commands/permanent-limit",
                r#"{"limit_a":10}"#,
            ),
            400,
            "invalid_body",
        ),
        (request("GET", "/api/v1/nope", ""), 404, "not_found"),
        (
            request("DELETE", "/api/v1/state", ""),
            405,
            "method_not_allowed",
        ),
        (
            request("POST", "/api/v1/commands/pause", &big),
            413,
            "body_too_large",
        ),
        (
            request("GET", "/api/v1/events", ""),
            426,
            "upgrade_required",
        ),
    ];
    for (req, status, code) in cases {
        let ex = route(&req).expect_err("refused");
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (
                status,
                format!(r#"{{"error":{{"code":"{code}"}}}}"#).as_str()
            )
        );
    }
    let mut req = request("POST", "/api/v1/commands/pause", "{}");
    req.content_type = Some(b"text/plain; application/json");
    assert_eq!(route(&req).expect_err("refused").status, 415);
    let mut req = request("POST", "/api/v1/commands/pause", "{}");
    req.host = Some(b"evil.example");
    assert_eq!(route(&req).expect_err("refused").status, 403);
}

#[test]
fn scenario_response_matches_the_contract_for_every_route() {
    let doc = openapi();
    let mut covered: BTreeSet<(String, String)> = BTreeSet::new();
    let mut done = |method: &str, path: &str, schema: &str, case: &str, ex: &Exchange| {
        assert!(ex.status < 300, "{method} {path}: {}", ex.body);
        write(schema, case, ex);
        covered.insert((method.to_owned(), path.to_owned()));
    };

    let mut h = charging(16_000);
    h.set_wall_clock(1_798_758_000);
    let ctx = StateContext {
        installer_max_ma: 32_000,
        clock: ClockStatus::Synced { last_sync_age_s: 5 },
        clock_jumped: false,
        pin_status: PinStatus::Claimed,
        commissioned: true,
        warnings: Warnings::default(),
    };
    let s = h.ch.state(h.now);
    let ex = exchange(|b| render::json(200, &state_doc(&s, h.now, &ctx), b));
    done("GET", "/api/v1/state", "State", "route_state", &ex);
    let ex = exchange(|b| {
        render::json(
            200,
            &info_doc(
                "0.1.0",
                "2026-12-08.g1a2b3c4",
                [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
                "nova-a1b2c3",
            ),
            b,
        )
    });
    done("GET", "/api/v1/info", "Info", "route_info", &ex);

    let commands = [
        ("/api/v1/commands/mode", r#"{"mode":"normal"}"#),
        ("/api/v1/commands/permanent-limit", r#"{"limit_ma":12000}"#),
        (
            "/api/v1/commands/temporary-limit",
            r#"{"limit_ma":9000,"duration_s":600}"#,
        ),
        ("/api/v1/commands/clear-temporary-limit", "{}"),
        ("/api/v1/commands/pause", "{}"),
        ("/api/v1/commands/resume", "{}"),
    ];
    for (path, body) in commands {
        let ex = post(
            &mut h,
            path,
            body,
            &format!("route{}", path.replace('/', "_")),
        );
        // `resume` right after `pause` is `too_soon`; that route's 200 comes after the wait.
        if ex.status == 409 {
            h.advance(61_000);
            let ex = post(
                &mut h,
                path,
                body,
                &format!("route{}", path.replace('/', "_")),
            );
            done(
                "POST",
                path,
                "CommandAccepted",
                &format!("route{}", path.replace('/', "_")),
                &ex,
            );
        } else {
            done(
                "POST",
                path,
                "CommandAccepted",
                &format!("route{}", path.replace('/', "_")),
                &ex,
            );
        }
    }

    let empty = exchange(|b| render::json(200, &EmptyDoc {}, b));
    let accepted = exchange(|b| render::json(202, &EmptyDoc {}, b));
    let login = exchange(|b| {
        render::json(
            200,
            &LoginResult {
                token: "0123456789abcdef0123456789abcdef",
                idle_timeout_s: 600,
                expires_in_s: 3600,
            },
            b,
        )
    });
    done(
        "POST",
        "/api/v1/auth/login",
        "LoginResult",
        "route_login",
        &login,
    );
    done(
        "POST",
        "/api/v1/auth/logout",
        "Empty",
        "route_logout",
        &empty,
    );
    done("POST", "/api/v1/auth/pin", "Empty", "route_pin", &empty);

    let limits = exchange(|b| {
        render::json(
            200,
            &InstallerLimitsDoc {
                max_current_ma: Some(16_000),
                saved: false,
                apply_pending: false,
            },
            b,
        )
    });
    done(
        "GET",
        "/api/v1/installer/limits",
        "InstallerLimits",
        "route_get_limits",
        &limits,
    );
    done(
        "PUT",
        "/api/v1/installer/limits",
        "InstallerLimits",
        "route_put_limits",
        &limits,
    );
    let uncommissioned = exchange(|b| {
        render::json(
            200,
            &InstallerLimitsDoc {
                max_current_ma: None,
                saved: true,
                apply_pending: false,
            },
            b,
        )
    });
    write("InstallerLimits", "uncommissioned", &uncommissioned);

    let system = exchange(|b| {
        render::json(
            200,
            &InstallerSystemDoc {
                nominal_voltage_mv: 230_000,
                hostname: "nova-a1b2c3",
                extra_host_names: &["nova.lan", "evse.example.org"],
                dhcp_domain: Some("fritz.box"),
                wifi_ssid: "home",
                wifi_psk_set: true,
                sntp_server: "pool.ntp.org",
            },
            b,
        )
    });
    done(
        "GET",
        "/api/v1/installer/system",
        "InstallerSystem",
        "route_get_system",
        &system,
    );
    assert!(
        !system.body.contains("wifi_psk\""),
        "the password is never returned"
    );
    let restart_required = exchange(|b| {
        render::json(
            200,
            &RestartRequired {
                restart_required: true,
            },
            b,
        )
    });
    done(
        "PUT",
        "/api/v1/installer/system",
        "RestartRequired",
        "route_put_system",
        &restart_required,
    );
    done(
        "POST",
        "/api/v1/installer/restart",
        "Empty",
        "route_restart",
        &accepted,
    );
    done(
        "POST",
        "/api/v1/installer/factory-reset",
        "Empty",
        "route_factory_reset",
        &accepted,
    );

    // The event stream answers with an upgrade, not a JSON body; its refusals are errors.
    let no_upgrade = route(&request("GET", "/api/v1/events", "")).expect_err("needs an upgrade");
    assert_eq!(no_upgrade.status, 426);
    let mut upgrade = request("GET", "/api/v1/events", "");
    upgrade.websocket_upgrade = true;
    assert!(route(&upgrade).is_ok());
    covered.insert(("GET".into(), "/api/v1/events".into()));

    assert_eq!(
        covered,
        contract_routes(&doc),
        "routes tested vs routes in the contract"
    );
}
