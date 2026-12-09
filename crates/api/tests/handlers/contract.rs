//! Task 3.3: scenario "Response matches the contract". One sample per route and per error code
//! is written to `<target>/api-samples/`, and `api/check.sh` validates them against
//! `api/openapi.yaml` (the CI job `api-contract` runs both). This test also reads the contract
//! itself, per operation and status, and checks that the status and code of what the handlers
//! render are the ones the contract declares for that endpoint, and that the routes and the
//! error codes covered are exactly the ones it lists, so a new operation or code without a
//! sample fails here.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use api::error::ApiError;
use api::render::{
    self, EmptyDoc, InstallerLimitsDoc, InstallerSystemDoc, LoginResult, RestartRequired, ERROR_BUF,
};
use api::state::{info_doc, state_doc, Snapshot, StateContext};
use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::Rejected;
use evse_core::constraints::{Gate, Gates};

use crate::commands::{charging, post};
use crate::samples::{error_exchange, exchange, request, route, write, Exchange};

type Op = (String, String);

/// What the contract says, read from `api/openapi.yaml` by indentation (the file is
/// machine-formatted and the linter keeps it so).
pub struct Contract {
    /// Every operation (any HTTP method) with its declared statuses and, for each status, the
    /// error codes of its responses (empty for a success).
    ops: BTreeMap<Op, BTreeMap<u16, BTreeSet<String>>>,
    /// Codes of the schemas listed in `Error.anyOf`.
    error_codes: BTreeSet<String>,
    /// Every schema named `Error<Something>`.
    error_schemas: BTreeSet<String>,
    /// The schemas listed in `Error.anyOf`.
    error_union: BTreeSet<String>,
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Entries of a two-level section: name (4 spaces) and its body lines.
fn entries<'a>(lines: &[&'a str]) -> Vec<(&'a str, Vec<&'a str>)> {
    let mut out: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in lines {
        if indent(line) == 4 && line.trim_end().ends_with(':') {
            out.push((line.trim().trim_end_matches(':'), Vec::new()));
        } else if let Some((_, body)) = out.last_mut() {
            body.push(line);
        }
    }
    out
}

fn section<'a>(components: &'a str, name: &str) -> Vec<&'a str> {
    let header = format!("  {name}:");
    let mut lines = components.lines().skip_while(|l| *l != header);
    lines.next();
    lines
        .take_while(|l| indent(l) >= 4 || l.is_empty())
        .collect()
}

fn ref_name(line: &str, prefix: &str) -> Option<String> {
    let rest = line
        .trim()
        .trim_start_matches("- ")
        .strip_prefix("$ref: ")?;
    rest.trim_matches('"')
        .strip_prefix(prefix)
        .map(str::to_owned)
}

pub fn contract() -> Contract {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/openapi.yaml");
    let doc = fs::read_to_string(path).expect("api/openapi.yaml");
    let (paths, components) = doc.split_once("\ncomponents:").expect("components");

    let schemas = entries(&section(components, "schemas"));
    let mut code_of: BTreeMap<String, String> = BTreeMap::new();
    let mut error_schemas = BTreeSet::new();
    let mut error_union = BTreeSet::new();
    for (name, body) in &schemas {
        if *name == "Error" {
            error_union = body
                .iter()
                .filter_map(|l| ref_name(l, "#/components/schemas/"))
                .collect();
        } else if name.starts_with("Error") {
            error_schemas.insert((*name).to_owned());
            let code = body
                .iter()
                .find_map(|l| l.trim().strip_prefix("const: "))
                .unwrap_or_else(|| panic!("{name} has no code constant"));
            code_of.insert((*name).to_owned(), code.to_owned());
        }
    }
    let error_codes = error_union.iter().map(|n| code_of[n].clone()).collect();

    // Error codes of each reusable response, from the Error schemas its body refers to.
    let codes_in = |lines: &[&str]| -> BTreeSet<String> {
        lines
            .iter()
            .filter_map(|l| ref_name(l, "#/components/schemas/"))
            .filter_map(|n| code_of.get(&n).cloned())
            .collect()
    };
    let responses: BTreeMap<&str, BTreeSet<String>> = entries(&section(components, "responses"))
        .iter()
        .map(|(name, body)| (*name, codes_in(body)))
        .collect();

    let mut ops: BTreeMap<Op, BTreeMap<u16, BTreeSet<String>>> = BTreeMap::new();
    let (mut path, mut method, mut status): (Option<String>, Option<String>, Option<u16>) =
        (None, None, None);
    let mut in_responses = false;
    for line in paths.lines() {
        let trimmed = line.trim();
        match indent(line) {
            2 if trimmed.starts_with('/') => {
                path = Some(trimmed.trim_end_matches(':').to_owned());
                (method, status, in_responses) = (None, None, false);
            }
            4 if matches!(
                trimmed.trim_end_matches(':'),
                "get" | "put" | "post" | "delete" | "patch" | "head" | "options" | "trace"
            ) =>
            {
                let m = trimmed.trim_end_matches(':').to_uppercase();
                ops.entry((m.clone(), path.clone().expect("path")))
                    .or_default();
                (method, status, in_responses) = (Some(m), None, false);
            }
            6 if trimmed == "responses:" => in_responses = true,
            8 if in_responses => {
                let code: u16 = trimmed
                    .trim_end_matches(':')
                    .trim_matches(['"', '\''])
                    .parse()
                    .expect("a status code");
                status = Some(code);
                ops.get_mut(&(method.clone().unwrap(), path.clone().unwrap()))
                    .unwrap()
                    .entry(code)
                    .or_default();
            }
            n if n > 8 && in_responses => {
                let entry = ops
                    .get_mut(&(method.clone().unwrap(), path.clone().unwrap()))
                    .unwrap()
                    .get_mut(&status.unwrap())
                    .unwrap();
                if let Some(r) = ref_name(line, "#/components/responses/") {
                    entry.extend(responses[r.as_str()].iter().cloned());
                } else if let Some(n) = ref_name(line, "#/components/schemas/") {
                    entry.extend(code_of.get(&n).cloned());
                }
            }
            _ => {}
        }
        // A response given as a bare `$ref` sits at indent 10 under its status.
    }
    Contract {
        ops,
        error_codes,
        error_schemas,
        error_union,
    }
}

/// A rendered response must be one the contract declares for this operation: its status, and
/// for an error its code under that status.
pub fn assert_declared(method: &str, path: &str, ex: &Exchange) {
    // Parsed once: the installer proptest checks every response it renders.
    static CONTRACT: OnceLock<Contract> = OnceLock::new();
    let contract = CONTRACT.get_or_init(contract);
    let declared = contract
        .ops
        .get(&(method.to_owned(), path.to_owned()))
        .unwrap_or_else(|| panic!("{method} {path} is not in the contract"));
    let codes = declared.get(&ex.status).unwrap_or_else(|| {
        panic!(
            "{method} {path} does not declare {}: {}",
            ex.status, ex.body
        )
    });
    if ex.status >= 400 {
        let code = ex
            .body
            .split_once(r#""code":""#)
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(code, _)| code)
            .expect("an error body has a code");
        assert!(
            codes.contains(code),
            "{method} {path} does not declare {code} under {}",
            ex.status
        );
    }
}

fn gates(list: &[Gate]) -> Gates {
    let mut g = Gates::NONE;
    for gate in list {
        g.insert(*gate);
    }
    g
}

/// One value of every [`ApiError`] variant, by wire code.
fn every_error() -> Vec<(&'static str, ApiError)> {
    vec![
        ("invalid_body", ApiError::InvalidBody),
        ("not_found", ApiError::NotFound),
        ("method_not_allowed", ApiError::MethodNotAllowed),
        ("body_too_large", ApiError::BodyTooLarge),
        ("unsupported_media_type", ApiError::UnsupportedMediaType),
        ("origin_rejected", ApiError::OriginRejected),
        ("unauthorized", ApiError::Unauthorized),
        ("wrong_pin", ApiError::WrongPin),
        ("pin_not_set", ApiError::PinNotSet),
        ("pin_already_set", ApiError::PinAlreadySet),
        ("recovery_required", ApiError::RecoveryRequired),
        ("locked_out", ApiError::LockedOut { retry_after_s: 30 }),
        (
            "limit_out_of_range",
            Rejected::LimitOutOfRange {
                min_ma: 6000,
                max_ma: 32_000,
            }
            .into(),
        ),
        (
            "duration_out_of_range",
            Rejected::DurationOutOfRange {
                min_s: 60,
                max_s: 86_400,
            }
            .into(),
        ),
        (
            "invalid_field",
            ApiError::InvalidField {
                field: "max_current_ma",
                min: Some(6000),
                max: Some(80_000),
            },
        ),
        ("clock_not_set", Rejected::ClockNotSet.into()),
        ("mode_off", Rejected::ModeOff.into()),
        (
            "gate_closed",
            Rejected::GateClosed(gates(&[Gate::HeartbeatUnavailable, Gate::BelowMinimum])).into(),
        ),
        ("controller_disabled", Rejected::ControllerDisabled.into()),
        ("too_soon", Rejected::TooSoon { retry_after_s: 50 }.into()),
        ("busy", ApiError::Busy),
        ("outcome_unknown", ApiError::OutcomeUnknown),
        ("stored_apply_pending", ApiError::StoredApplyPending),
        ("storage_error", ApiError::StorageError),
        ("pause_not_confirmed", ApiError::PauseNotConfirmed),
        ("too_many_clients", ApiError::TooManyClients),
        ("upgrade_required", ApiError::UpgradeRequired),
    ]
}

#[test]
fn scenario_response_matches_the_contract_for_every_error() {
    let contract = contract();
    let errors: BTreeMap<_, _> = every_error().into_iter().collect();
    assert_eq!(
        errors
            .keys()
            .map(|c| (*c).to_owned())
            .collect::<BTreeSet<_>>(),
        contract.error_codes,
        "codes rendered vs `Error.anyOf` of the contract"
    );
    let unlisted: Vec<_> = contract
        .error_schemas
        .difference(&contract.error_union)
        .collect();
    assert!(
        unlisted.is_empty(),
        "Error schemas missing from `Error.anyOf`: {unlisted:?}"
    );

    // Per operation and status: what the handlers render is what the contract declares there.
    let mut covered = BTreeSet::new();
    for ((method, path), statuses) in &contract.ops {
        for (status, codes) in statuses {
            for code in codes {
                let e = errors
                    .get(code.as_str())
                    .unwrap_or_else(|| panic!("{method} {path} {status}: no error for {code}"));
                let ex = error_exchange(*e);
                assert_eq!(
                    ex.status, *status,
                    "{method} {path} declares {code} under {status}"
                );
                assert!(
                    ex.body
                        .starts_with(&format!(r#"{{"error":{{"code":"{code}""#)),
                    "{}",
                    ex.body
                );
                assert_eq!(ex.retry_after_s.is_some(), *status == 429);
                covered.insert(code.clone());
            }
        }
    }
    // Every code is declared by an operation, except the two that belong to no operation: an
    // unknown path or method is answered before any operation is known.
    covered.extend(["not_found".to_owned(), "method_not_allowed".to_owned()]);
    assert_eq!(
        covered, contract.error_codes,
        "codes declared by an operation"
    );
    for (code, e) in &errors {
        write("Error", code, &error_exchange(*e));
    }
    // A format rule has no bounds: the optional fields are absent.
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
}

#[test]
fn every_error_fits_the_error_buffer() {
    for (code, e) in every_error() {
        let mut buf = [0u8; ERROR_BUF];
        let reply = render::error(e, &mut buf).unwrap_or_else(|_| panic!("{code} fits"));
        assert!(reply.len < ERROR_BUF);
    }
    // The widest: every gate named.
    let all = gates(&Gate::ALL);
    let mut buf = [0u8; ERROR_BUF];
    render::error(ApiError::GateClosed(all), &mut buf).expect("all gates fit");
}

#[test]
fn errors_produced_by_the_router_are_declared_by_their_endpoint() {
    let contract = contract();
    let big = "x".repeat(1025);
    let mut bad_media = request("POST", "/api/v1/commands/pause", "{}");
    bad_media.content_type = Some(b"text/plain; application/json");
    let mut bad_host = request("POST", "/api/v1/commands/pause", "{}");
    bad_host.host = Some(b"evil.example");
    // (request, status, code, whether the contract ties it to the endpoint)
    let cases = [
        (
            request(
                "POST",
                "/api/v1/commands/permanent-limit",
                r#"{"limit_a":10}"#,
            ),
            400,
            "invalid_body",
            true,
        ),
        (request("GET", "/api/v1/nope", ""), 404, "not_found", false),
        (
            request("DELETE", "/api/v1/state", ""),
            405,
            "method_not_allowed",
            false,
        ),
        (
            request("POST", "/api/v1/commands/pause", &big),
            413,
            "body_too_large",
            true,
        ),
        (bad_media, 415, "unsupported_media_type", true),
        (bad_host, 403, "origin_rejected", true),
        (
            request("GET", "/api/v1/events", ""),
            426,
            "upgrade_required",
            true,
        ),
    ];
    for (req, status, code, declared) in cases {
        let ex = route(&req).expect_err("refused");
        assert_eq!(ex.status, status);
        assert_eq!(ex.body, format!(r#"{{"error":{{"code":"{code}"}}}}"#));
        if declared {
            let op = (
                std::str::from_utf8(req.method).unwrap().to_owned(),
                std::str::from_utf8(req.path).unwrap().to_owned(),
            );
            assert!(
                contract.ops[&op][&status].contains(code),
                "{op:?} does not declare {code} under {status}"
            );
        }
    }
}

#[test]
fn scenario_response_matches_the_contract_for_every_route() {
    let contract = contract();
    let mut covered: BTreeSet<Op> = BTreeSet::new();
    let mut done = |method: &str, path: &str, schema: &str, case: &str, ex: &Exchange| {
        let op = (method.to_owned(), path.to_owned());
        let declared = &contract.ops[&op];
        assert!(
            declared.get(&ex.status).is_some_and(BTreeSet::is_empty),
            "{method} {path}: the contract declares no success {} ({declared:?})",
            ex.status
        );
        write(schema, case, ex);
        covered.insert(op);
    };

    let mut h = charging(16_000);
    h.set_wall_clock(1_798_758_000);
    let ctx = StateContext {
        clock: ClockStatus::Synced { last_sync_age_s: 5 },
        clock_jumped: false,
        pin_status: PinStatus::Claimed,
        commissioned: true,
        warnings: Warnings::default(),
    };
    let ex = exchange(|b| {
        render::json(
            200,
            &state_doc(&Snapshot::read(&h.ch, h.now), h.now, &ctx),
            b,
        )
    });
    done("GET", "/api/v1/state", "State", "route_state", &ex);
    let ex = exchange(|b| {
        let mac = [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3];
        render::json(
            200,
            &info_doc("0.1.0", "2026-12-08.g1a2b3c4", mac, "nova-a1b2c3"),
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
        let case = format!("route{}", path.replace('/', "_"));
        let mut ex = post(&mut h, path, body, &case);
        if ex.status == 409 {
            // A resume right after the pause is `too_soon`; its 200 comes after the wait.
            h.advance(61_000);
            ex = post(&mut h, path, body, &case);
        }
        done("POST", path, "CommandAccepted", &case, &ex);
    }

    let empty = exchange(|b| render::json(200, &EmptyDoc {}, b));
    let accepted = exchange(|b| render::json(202, &EmptyDoc {}, b));
    let login = exchange(|b| {
        let result = LoginResult {
            token: "0123456789abcdef0123456789abcdef",
            idle_timeout_s: 600,
            expires_in_s: 3600,
        };
        render::json(200, &result, b)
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

    let limits = |max_current_ma, saved| {
        exchange(|b| {
            let doc = InstallerLimitsDoc {
                max_current_ma,
                saved,
                apply_pending: false,
            };
            render::json(200, &doc, b)
        })
    };
    let unsaved = limits(Some(16_000), false);
    done(
        "GET",
        "/api/v1/installer/limits",
        "InstallerLimits",
        "route_get_limits",
        &unsaved,
    );
    done(
        "PUT",
        "/api/v1/installer/limits",
        "InstallerLimits",
        "route_put_limits",
        &unsaved,
    );
    write("InstallerLimits", "uncommissioned", &limits(None, true));

    let system = exchange(|b| {
        let doc = InstallerSystemDoc {
            nominal_voltage_mv: 230_000,
            hostname: "nova-a1b2c3",
            extra_host_names: &["nova.lan", "evse.example.org"],
            dhcp_domain: Some("fritz.box"),
            wifi_ssid: "home",
            wifi_psk_set: true,
            sntp_server: "pool.ntp.org",
        };
        render::json(200, &doc, b)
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

    // The event stream answers with an upgrade (101), not a JSON body.
    let mut upgrade = request("GET", "/api/v1/events", "");
    upgrade.websocket_upgrade = true;
    assert!(route(&upgrade).is_ok());
    let events: Op = ("GET".into(), "/api/v1/events".into());
    assert!(contract.ops[&events].contains_key(&101));
    covered.insert(events);

    let in_contract: BTreeSet<Op> = contract.ops.keys().cloned().collect();
    assert_eq!(
        covered, in_contract,
        "operations tested vs operations in the contract"
    );
}
