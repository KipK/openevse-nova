//! Task 3.3: scenario "Response matches the contract". One sample per route and per error code
//! is written to `<target>/api-samples/`, and `api/check.sh` validates them against
//! `api/openapi.yaml` (the CI job `api-contract` runs both). This test also reads the contract
//! itself, per operation and status, and checks that the status and code of what the handlers
//! render are the ones the contract declares for that endpoint, and that the routes and the
//! error codes covered are exactly the ones it lists, so a new operation or code without a
//! sample fails here.
use std::collections::{BTreeMap, BTreeSet};

use api::console::Refusal;
use api::controller::{ControllerView, Resource};
use api::error::ApiError;
use api::firmware_update::site::DownloadFailure;
use api::render::{
    self, EmptyDoc, InstallerLimitsDoc, InstallerSystemDoc, LoginResult, RestartRequired, ERROR_BUF,
};
use api::state::{
    info_doc, state_doc, AccessPointLink, ControllerVersion, FlashErases, NetworkView, Snapshot,
    StateContext, StationLink,
};
use api::wifi_scan::ScanRecord;
use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::Rejected;
use evse_core::constraints::{Gate, Gates};
use evse_core::language::PackCode;
use evse_core::measurement::RangeUnit;

use crate::commands::{charging, post};
// The other test modules reach `assert_declared` through this module.
pub use crate::contract_doc::assert_declared;
use crate::contract_doc::{contract, Op};
use crate::samples::{error_exchange, exchange, request, route, settings, write, Exchange};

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
        ("inputs_changed", ApiError::InputsChanged),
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
            "energy_out_of_range",
            Rejected::EnergyOutOfRange {
                min_wh: 1_000,
                max_wh: 200_000,
            }
            .into(),
        ),
        (
            "soc_out_of_range",
            Rejected::SocOutOfRange {
                min_pct: 1,
                max_pct: 100,
            }
            .into(),
        ),
        (
            "range_out_of_range",
            Rejected::RangeOutOfRange {
                unit: RangeUnit::Km,
                min: 10,
                max: 1_000,
            }
            .into(),
        ),
        (
            "range_out_of_range",
            Rejected::RangeOutOfRange {
                unit: RangeUnit::Mi,
                min: 10,
                max: 1_000,
            }
            .into(),
        ),
        (
            "vehicle_value_unavailable",
            Rejected::VehicleValueUnavailable.into(),
        ),
        ("schedule_off", ApiError::ScheduleOff),
        ("schedule_mode_active", ApiError::ScheduleModeActive),
        ("boost_not_needed", ApiError::BoostNotNeeded),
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
        ("solar_off", Rejected::SolarOff.into()),
        ("schedule_off", Rejected::ScheduleOff.into()),
        ("solar_mode_active", ApiError::SolarModeActive),
        (
            "gate_closed",
            Rejected::GateClosed(gates(&[Gate::HeartbeatUnavailable, Gate::BelowMinimum])).into(),
        ),
        ("controller_disabled", Rejected::ControllerDisabled.into()),
        ("too_soon", Rejected::TooSoon { retry_after_s: 20 }.into()),
        ("busy", ApiError::Busy),
        ("outcome_unknown", ApiError::OutcomeUnknown),
        ("stored_apply_pending", ApiError::StoredApplyPending),
        ("storage_error", ApiError::StorageError),
        ("pause_not_confirmed", ApiError::PauseNotConfirmed),
        ("too_many_clients", ApiError::TooManyClients),
        ("scan_failed", ApiError::ScanFailed),
        ("upgrade_required", ApiError::UpgradeRequired),
        ("length_required", ApiError::LengthRequired),
        (
            "image_too_large",
            ApiError::ImageTooLarge {
                max_bytes: 1_966_080,
            },
        ),
        ("pin_required", ApiError::PinRequired),
        ("ota_unavailable", ApiError::OtaUnavailable),
        ("update_in_progress", ApiError::UpdateInProgress),
        ("image_not_confirmed", ApiError::ImageNotConfirmed),
        ("limits_not_set", ApiError::LimitsNotSet),
        ("charge_in_progress", ApiError::ChargeInProgress),
        ("confirmation_required", ApiError::ConfirmationRequired),
        ("vehicle_connected", ApiError::VehicleConnected),
        ("controller_state_unknown", ApiError::ControllerStateUnknown),
        ("invalid_image", ApiError::InvalidImage { reason: "chip" }),
        ("download_failed", DownloadFailure::NotPublished.into()),
        ("download_failed", DownloadFailure::Memory.into()),
        ("console_disabled", ApiError::ConsoleDisabled),
        // One code under two statuses: 409 on the console route, 503 on an energy import.
        ("link_not_ready", ApiError::LinkNotReady),
        ("link_not_ready", ApiError::EnergyLinkNotReady),
        ("import_not_allowed", ApiError::ImportNotAllowed),
        ("controller_total_changed", ApiError::ControllerTotalChanged),
        ("session_changing", ApiError::SessionChanging),
        ("save_pending", ApiError::SavePending),
        // A value outside a fixed set renders as `invalid_field` with `allowed`.
        ("invalid_field", ApiError::InvalidPhases),
        ("texts_too_long", ApiError::TextsTooLong { over_bytes: 98 }),
        // One code under two statuses: 422 for a parse class, 409 for a state condition.
        (
            "command_refused",
            ApiError::CommandRefused(Refusal::Forbidden(None)),
        ),
        (
            "command_refused",
            ApiError::CommandRefused(Refusal::TooSoon { retry_after_s: 20 }),
        ),
        // Without a reason: a setting of the controller.
        ("command_refused", ApiError::SettingRefused),
        ("stuck_relay", ApiError::StuckRelay),
        ("reader_unavailable", ApiError::ReaderUnavailable),
        ("badge_required", ApiError::BadgeRequired),
        ("name_taken", ApiError::NameTaken),
        ("list_full", ApiError::ListFull),
        ("languages_full", ApiError::LanguagesFull),
        ("scan_running", ApiError::ScanRunning),
        ("settings_unreadable", ApiError::SettingsUnreadable),
        // One code under two statuses: 409 for a foreign image, 422 for a setting.
        ("confirmation_required", ApiError::SettingNotConfirmed),
    ]
}

#[test]
fn scenario_response_matches_the_contract_for_every_error() {
    let contract = contract();
    let mut errors: BTreeMap<&str, Vec<ApiError>> = BTreeMap::new();
    for (code, e) in every_error() {
        errors.entry(code).or_default().push(e);
    }
    let listed = errors
        .keys()
        .map(|c| (*c).to_owned())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        listed, contract.error_codes,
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
                let variants = errors
                    .get(code.as_str())
                    .unwrap_or_else(|| panic!("{method} {path} {status}: no error for {code}"));
                // A code may have a variant for each status it is declared under.
                let ex = variants
                    .iter()
                    .map(|e| error_exchange(*e))
                    .find(|ex| ex.status == *status)
                    .unwrap_or_else(|| {
                        panic!("{method} {path} declares {code} under {status}: no such error")
                    });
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
    for (code, variants) in &errors {
        for (i, e) in variants.iter().enumerate() {
            let case = if i == 0 {
                (*code).to_owned()
            } else {
                format!("{code}_{i}")
            };
            write("Error", &case, &error_exchange(*e));
        }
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
    let choice = error_exchange(ApiError::InvalidPhases);
    assert_eq!(
        choice.body,
        r#"{"error":{"code":"invalid_field","field":"phases","allowed":[1,3]}}"#
    );
}

#[test]
fn every_error_fits_the_error_buffer() {
    for (code, e) in every_error() {
        let mut buf = [0u8; ERROR_BUF];
        let reply = render::error(e, &mut buf).unwrap_or_else(|_| panic!("{code} fits"));
        assert!(reply.len < ERROR_BUF);
    }
    // The widest: every gate of each set that can be closed together.
    for set in crate::widest_gate_sets() {
        let mut buf = [0u8; ERROR_BUF];
        render::error(ApiError::GateClosed(set), &mut buf).expect("the gates fit");
    }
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
        storage_read_only: false,
        last_update_failed: false,
        safety_check_disabled: false,
        pin_status: PinStatus::Claimed,
        commissioned: true,
        firmware_update: None,
        warnings: Warnings::default(),
        limits_rev: 0,
        system_rev: 0,
        shedding_rev: 0,
        shedding: api::state::SheddingView::EMPTY,
        solar_rev: 0,
        solar: api::state::SolarView::EMPTY,
        session_limit: None,
        schedule_enabled: false,
        schedule_rev: 0,
        schedule: api::state::ScheduleView::EMPTY,
        vehicle: api::state::VehicleView::EMPTY,
        energy: Default::default(),
        rfid: api::state::RfidView::FREE,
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
            &info_doc(
                "0.1.0",
                "2026-12-08.g1a2b3c4",
                mac,
                settings("nova-a1b2c3"),
                FlashErases::default(),
                Some(ControllerVersion {
                    firmware: "8.2.3",
                    rapi: "5.1.0",
                    health: h.ch.controller_health(),
                }),
                NetworkView {
                    join: None,
                    station: Some(StationLink {
                        ssid: "home",
                        ipv4: [192, 168, 1, 42],
                        rssi_dbm: -61,
                    }),
                    access_point: Some(AccessPointLink {
                        ssid: "nova-a1b2c3",
                        clients: 1,
                    }),
                },
            ),
            b,
        )
    });
    done("GET", "/api/v1/info", "Info", "route_info", &ex);
    // With every language, of the longest version, as the page reads them.
    let build = "v99999.99999.99999-beta.99-99999-g1a2b3c4-dirty";
    let languages = PackCode::ALL.map(|pack| api::state::LanguageDoc {
        code: pack.code(),
        version: build,
    });
    let ex = exchange(|b| {
        let doc = info_doc(
            "0.1.0",
            build,
            [0; 6],
            settings("nova-a1b2c3"),
            FlashErases::default(),
            None,
            NetworkView::default(),
        );
        render::json(200, &doc.with_languages(Some(&languages)), b)
    });
    assert!(ex.body.contains(r#""languages":[{"code":"fr","version":""#));
    write("Info", "route_info_languages", &ex);
    let pack = Exchange {
        status: 200,
        retry_after_s: None,
        body: r#"{"nav.charge":"Charge"}"#.into(),
    };
    let language = "/api/v1/languages/{code}";
    done("GET", language, "LanguagePack", "route_get_language", &pack);
    done(
        "PUT",
        language,
        "Empty",
        "route_put_language",
        &exchange(|b| render::json(200, &EmptyDoc {}, b)),
    );
    let ex = exchange(|b| api::history::render(&[], b));
    done(
        "GET",
        "/api/v1/history",
        "SessionHistory",
        "route_history",
        &ex,
    );

    let commands = [
        ("/api/v1/commands/mode", r#"{"mode":"normal"}"#),
        ("/api/v1/commands/permanent-limit", r#"{"limit_ma":12000}"#),
        (
            "/api/v1/commands/temporary-limit",
            r#"{"limit_ma":9000,"duration_s":600}"#,
        ),
        ("/api/v1/commands/clear-temporary-limit", "{}"),
        ("/api/v1/commands/session-limit", r#"{"energy_wh":10000}"#),
        ("/api/v1/commands/clear-session-limit", "{}"),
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

    // A Boost is refused in mode Normal: in mode Solar.
    h.ch.set_solar(evse_core::solar::Settings {
        enabled: true,
        ..evse_core::solar::Settings::DEFAULT
    });
    h.command(evse_core::charger::Command::SetMode(
        evse_core::charger::Mode::Solar,
    ))
    .unwrap();
    for (path, body) in [
        ("/api/v1/commands/boost", r#"{"duration_s":7200}"#),
        ("/api/v1/commands/stop-boost", "{}"),
    ] {
        let case = format!("route{}", path.replace('/', "_"));
        let ex = post(&mut h, path, body, &case);
        done("POST", path, "CommandAccepted", &case, &ex);
    }

    let schedule =
        exchange(|b| api::schedule::render(&evse_core::schedule::Schedule::default(), b));
    done(
        "GET",
        "/api/v1/schedule",
        "Schedule",
        "route_get_schedule",
        &schedule,
    );
    done(
        "PUT",
        "/api/v1/schedule",
        "Schedule",
        "route_put_schedule",
        &schedule,
    );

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
                phases: 1,
                phases_defaulted: false,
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

    let energy = exchange(|b| {
        api::energy::render_energy(
            &evse_core::energy::Meter::restore(evse_core::energy::Saved::FRESH),
            3,
            Some(400_000),
            b,
        )
    });
    done(
        "GET",
        "/api/v1/installer/energy",
        "InstallerEnergy",
        "route_get_energy",
        &energy,
    );
    let total = exchange(|b| api::energy::render_job(Ok(0), b));
    done(
        "POST",
        "/api/v1/installer/energy/import",
        "EnergyTotal",
        "route_import_energy",
        &total,
    );
    done(
        "POST",
        "/api/v1/installer/energy/reset",
        "EnergyTotal",
        "route_reset_energy",
        &total,
    );

    let system = exchange(|b| {
        let doc = InstallerSystemDoc {
            hostname: "nova-a1b2c3",
            wifi_ssid: "home",
            wifi_psk_set: true,
            sntp_server: "pool.ntp.org",
        };
        render::json(200, &doc, b)
    });
    let solar =
        exchange(|b| api::installer::render_solar(&evse_core::solar::Settings::DEFAULT, 90, b));
    done(
        "GET",
        "/api/v1/installer/solar",
        "InstallerSolar",
        "route_get_solar",
        &solar,
    );
    done(
        "PUT",
        "/api/v1/installer/solar",
        "InstallerSolar",
        "route_put_solar",
        &solar,
    );
    let controller = ControllerView::of(&h.ch);
    for (path, resource, schema, case) in [
        ("", Resource::Settings, "ControllerSettings", "settings"),
        (
            "/calibration",
            Resource::Calibration,
            "ControllerCalibration",
            "calibration",
        ),
        (
            "/display",
            Resource::Display,
            "ControllerDisplay",
            "display",
        ),
        ("/restart", Resource::Restart, "Empty", "controller"),
    ] {
        let path = format!("/api/v1/installer/controller{path}");
        let ex = exchange(|b| api::controller::render(resource, &controller, b));
        let methods: &[&str] = match resource {
            Resource::Restart => &["POST"],
            _ => &["GET", "PUT"],
        };
        for method in methods {
            done(method, &path, schema, &format!("route_{case}"), &ex);
        }
    }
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
    let cells = api::mqtt::dispatch::ReadingCells::new();
    let mqtt_settings = config::MqttSettings::fail_safe([0xa1, 0xb2, 0xc3]);
    let mqtt = exchange(|b| {
        api::mqtt::resource::render_mqtt(
            &api::mqtt::resource::MqttView {
                settings: &mqtt_settings,
                session: api::mqtt::resource::SessionStatus::new(),
                cells: &cells,
                now_ms: 0,
                certificate_set: false,
            },
            b,
        )
    });
    done(
        "GET",
        "/api/v1/installer/mqtt",
        "InstallerMqtt",
        "route_get_mqtt",
        &mqtt,
    );
    done(
        "PUT",
        "/api/v1/installer/mqtt",
        "InstallerMqtt",
        "route_put_mqtt",
        &mqtt,
    );
    let measurements = exchange(|b| {
        api::mqtt::resource::render_measurements(
            &api::mqtt::resource::MqttView {
                settings: &mqtt_settings,
                session: api::mqtt::resource::SessionStatus::new(),
                cells: &cells,
                now_ms: 0,
                certificate_set: false,
            },
            b,
        )
    });
    done(
        "GET",
        "/api/v1/installer/measurements",
        "InstallerMeasurements",
        "route_get_measurements",
        &measurements,
    );
    done(
        "PUT",
        "/api/v1/installer/measurements",
        "InstallerMeasurements",
        "route_put_measurements",
        &measurements,
    );
    let vehicle_settings = config::VehicleSettings::default();
    let vehicle = exchange(|b| {
        api::mqtt::resource::render_vehicle(
            &api::mqtt::resource::VehicleResource {
                settings: &vehicle_settings,
                session: api::mqtt::resource::SessionStatus::new(),
                cells: &cells,
                now_ms: 0,
            },
            b,
        )
    });
    done(
        "GET",
        "/api/v1/installer/vehicle",
        "InstallerVehicle",
        "route_get_vehicle",
        &vehicle,
    );
    done(
        "PUT",
        "/api/v1/installer/vehicle",
        "InstallerVehicle",
        "route_put_vehicle",
        &vehicle,
    );
    let shedding =
        exchange(|b| api::installer::render_shedding(&evse_core::shedding::Settings::DISABLED, b));
    done(
        "GET",
        "/api/v1/installer/shedding",
        "InstallerShedding",
        "route_get_shedding",
        &shedding,
    );
    done(
        "PUT",
        "/api/v1/installer/shedding",
        "InstallerShedding",
        "route_put_shedding",
        &shedding,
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
    for (route, case) in [
        ("/api/v1/installer/system", "route_put_system"),
        ("/api/v1/installer/voltage", "route_put_voltage"),
        ("/api/v1/installer/host-names", "route_put_host_names"),
    ] {
        done("PUT", route, "RestartRequired", case, &restart_required);
    }
    let stored = config::SystemConfig::fail_safe([0xa1, 0xb2, 0xc3]);
    let voltage = exchange(|b| api::installer::render_voltage(&stored, b));
    done(
        "GET",
        "/api/v1/installer/voltage",
        "InstallerVoltage",
        "route_get_voltage",
        &voltage,
    );
    let names = exchange(|b| api::installer::render_host_names(&stored, b));
    done(
        "GET",
        "/api/v1/installer/host-names",
        "InstallerHostNames",
        "route_get_host_names",
        &names,
    );
    let led = exchange(|b| api::installer::render_led(&stored, b));
    for (method, case) in [("GET", "route_get_led"), ("PUT", "route_put_led")] {
        done(method, "/api/v1/installer/led", "InstallerLed", case, &led);
    }
    let wake = exchange(|b| api::installer::render_wake(&stored, b));
    for (method, case) in [("GET", "route_get_wake"), ("PUT", "route_put_wake")] {
        done(
            method,
            "/api/v1/installer/wake",
            "InstallerWake",
            case,
            &wake,
        );
    }
    let text = exchange(|b| api::installer::render_display_text(&stored, b));
    for (method, case) in [
        ("GET", "route_get_display_text"),
        ("PUT", "route_put_display_text"),
    ] {
        let path = "/api/v1/installer/display-text";
        done(method, path, "InstallerDisplayText", case, &text);
    }
    done(
        "PUT",
        "/api/v1/installer/access",
        "Empty",
        "route_put_access",
        &exchange(|b| render::json(200, &EmptyDoc {}, b)),
    );
    let token = exchange(|b| api::input_token::render_status(false, b));
    for (method, case) in [
        ("GET", "route_get_input_token"),
        ("POST", "route_revoke_input_token"),
    ] {
        let path = "/api/v1/installer/input-token";
        done(method, path, "InputTokenStatus", case, &token);
    }
    done(
        "PUT",
        "/api/v1/installer/ap-password",
        "RestartRequired",
        "route_put_ap_password",
        &restart_required,
    );
    let toggle = exchange(|b| api::console::render_toggle(true, b));
    done(
        "PUT",
        "/api/v1/installer/console",
        "ConsoleToggle",
        "route_put_console",
        &toggle,
    );
    let answer = exchange(|b| {
        let command = rapi::ConsoleCommand::parse(b"$GE").unwrap();
        let mut reply = heapless::String::new();
        reply.push_str("16 0x2").unwrap();
        api::console::render_answer(
            &command,
            &rapi::link::ConsoleOutcome {
                id: 7,
                result: rapi::link::ConsoleResult::Ok(reply),
                effect: rapi::link::ConsoleEffect::None,
            },
            b,
        )
    });
    done(
        "POST",
        "/api/v1/installer/console/rapi",
        "ConsoleAnswer",
        "route_console_rapi",
        &answer,
    );
    done(
        "POST",
        "/api/v1/installer/restart",
        "Empty",
        "route_restart",
        &accepted,
    );
    let scan = exchange(|b| {
        let reply = api::wifi_scan::build_reply(&[
            ScanRecord {
                ssid: b"home",
                rssi_dbm: -52,
                open: false,
            },
            ScanRecord {
                ssid: b"cafe-guest",
                rssi_dbm: -83,
                open: true,
            },
        ]);
        render::json(200, &reply, b)
    });
    done(
        "POST",
        "/api/v1/installer/wifi-scan",
        "WifiScanReply",
        "route_wifi_scan",
        &scan,
    );
    let join = exchange(|b| api::wifi_join::render_reply(Ok(1), b));
    done(
        "POST",
        "/api/v1/installer/wifi-join",
        "WifiJoinAccepted",
        "route_wifi_join",
        &join,
    );
    let firmware = exchange(|b| {
        api::firmware_update::render_accepted("openevse-nova", "0.2.0+1a2b3c4", false, b)
    });
    done(
        "POST",
        "/api/v1/installer/firmware",
        "FirmwareAccepted",
        "route_firmware",
        &firmware,
    );
    let downloaded =
        exchange(|b| api::firmware_update::render_accepted("nova-esp32", "0.0.0+v1.2.0", false, b));
    done(
        "POST",
        "/api/v1/installer/firmware/download",
        "FirmwareAccepted",
        "route_firmware_download",
        &downloaded,
    );
    // A foreign image: the same schema with `foreign` set.
    write(
        "FirmwareAccepted",
        "route_firmware_foreign",
        &exchange(|b| api::firmware_update::render_accepted("openevse_wifi_v1", "6.0.0", true, b)),
    );
    // While an update runs the state carries its progress (schema `State`).
    let mut updating = ctx;
    updating.firmware_update = Some(api::state::FirmwareProgress {
        received_bytes: 400_000,
        total_bytes: 935_312,
    });
    write(
        "State",
        "firmware_update_running",
        &exchange(|b| {
            render::json(
                200,
                &state_doc(&Snapshot::read(&h.ch, h.now), h.now, &updating),
                b,
            )
        }),
    );
    done(
        "POST",
        "/api/v1/installer/factory-reset",
        "Empty",
        "route_factory_reset",
        &accepted,
    );

    let settings = config::RfidSettings::default();
    let access = api::rfid::AccessView {
        settings: &settings,
        record_ok: true,
        reader_ready: true,
        scan: api::rfid::Enrollment::new().status(0),
    };
    for (method, path) in [
        ("GET", "/api/v1/installer/rfid"),
        ("PUT", "/api/v1/installer/rfid"),
        ("POST", "/api/v1/installer/rfid/remove"),
        ("POST", "/api/v1/installer/rfid/scan"),
        ("POST", "/api/v1/installer/rfid/cancel"),
    ] {
        let ex = exchange(|b| api::rfid::render(&access, b));
        done(method, path, "InstallerRfid", "route_rfid", &ex);
    }

    for path in ["/api/v1/inputs/measurements", "/api/v1/inputs/vehicle"] {
        let ex = exchange(api::input_report::render_accepted);
        done("POST", path, "InputAccepted", "route_report", &ex);
    }

    for (method, set) in [("PUT", true), ("DELETE", false)] {
        let ex = exchange(|b| api::mqtt::resource::render_certificate(Ok(()), set, b));
        done(
            method,
            "/api/v1/installer/mqtt/certificate",
            "InstallerMqttCertificate",
            "route_certificate",
            &ex,
        );
    }

    // The event stream answers with an upgrade (101), not a JSON body.
    let mut upgrade = request("GET", "/api/v1/events", "");
    upgrade.websocket_upgrade = true;
    assert!(route(&upgrade).is_ok());
    let events: Op = ("GET".into(), "/api/v1/events".into());
    assert!(contract.ops[&events].contains_key(&101));
    covered.insert(events);

    // A removal answers 204, without a body.
    let removal: Op = ("DELETE".into(), "/api/v1/languages/{code}".into());
    assert!(contract.ops[&removal].contains_key(&204));
    covered.insert(removal);

    let in_contract: BTreeSet<Op> = contract.ops.keys().cloned().collect();
    assert_eq!(
        covered, in_contract,
        "operations tested vs operations in the contract"
    );
}
