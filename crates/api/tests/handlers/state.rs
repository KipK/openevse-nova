//! Task 3.2: the state and info documents (D5, D6), from a real `Charger`.
use api::render::{self, STATE_BUF};
use api::route::Call;
use api::state::{
    info_doc, state_doc, ControllerVersion, EnergyView, FlashErases, InfoDoc, NetworkView,
    Snapshot, StateContext, StationLink,
};
use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::{
    ChargeStatus, ChargerState, Command, EnergyCounters, LinkStatus, Mode, PauseCause, PausedBy,
    UserSettings, Value, MIN_OFF_MS,
};
use evse_core::charger::{ChargerConfig, TemporarySetting, UpdateHold};
use evse_core::constraints::{CapSource, CapState, CapStatus, ControllerTarget, Gate, Gates};
use evse_core::energy::{Meter, Saved};
use evse_core::grid::{EffectiveVoltage, VoltageSource};
use evse_core::shedding::shedder::{Reason, SheddingState, SheddingStatus};
use evse_core::shedding::Fallback;

use crate::charger_support::{config, normal, ChargerHarness};
use crate::link_support::{FakeController, Override};
use crate::samples::{exchange, request, route, sample, write, Exchange};

/// The information document of a unit with nothing known about its controller or network.
pub fn info() -> InfoDoc<'static> {
    info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        "nova-a1b2c3",
        FlashErases::default(),
        None,
        NetworkView::default(),
    )
}

pub fn context() -> StateContext {
    StateContext {
        clock: ClockStatus::Synced {
            last_sync_age_s: 812,
        },
        clock_jumped: false,
        storage_read_only: false,
        last_update_failed: false,
        pin_status: PinStatus::Claimed,
        commissioned: true,
        firmware_update: None,
        warnings: Warnings::default(),
        limits_rev: 0,
        system_rev: 0,
        energy: Default::default(),
    }
}

/// `GET /api/v1/state` as the firmware glue serves it: route, read the state, render.
pub fn get_state(h: &ChargerHarness, now_ms: u64, ctx: &StateContext, case: &str) -> Exchange {
    let call = route(&request("GET", "/api/v1/state", "")).expect("routed");
    assert!(matches!(call, Call::GetState));
    let ex = exchange(|buf| {
        render::json(
            200,
            &state_doc(&Snapshot::read(&h.ch, now_ms), now_ms, ctx),
            buf,
        )
    });
    sample("State", case, &ex);
    ex
}

#[test]
fn scenario_requested_effective_and_measured_current() {
    let mut ctl = FakeController::charging_v9();
    ctl.pp_cable_a = Some(20);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active: the cable caps at 20 A
    ctl.state = 0x01;
    ctl.awake_state = 0x03;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(31_000);
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    h.inject(&at);
    h.advance(10_000);
    h.ctl.override_next("GG", Override::Ok("15800 229999"));
    h.advance_until(5000, |h| h.ctl.pending_overrides() == 0);

    let ex = get_state(&h, h.now, &context(), "charging_user_limit");
    assert_eq!(ex.status, 200);
    let limits = r#""limits":{"permanent_ma":16000,"temporary":null,"user_limit_ma":16000,"installer_max_ma":32000,"controller_max_ma":32000,"permitted_ma":16000,"binding":"user","caps":{"comms_loss":null,"cable":20000,"controller_max":32000,"installer":32000,"user":16000}}"#;
    assert!(ex.body.contains(limits), "{}", ex.body);
    assert!(
        ex.body
            .contains(r#""current_ma":{"value":15800,"age_ms":0,"stale":false}"#),
        "{}",
        ex.body
    );
    assert!(ex
        .body
        .contains(r#""requested":{"kind":"run","current_ma":16000}"#));

    // The same reading, one second and a bit later, is older by exactly that much.
    let later = get_state(&h, h.now + 1200, &context(), "charging_user_limit_later");
    assert!(
        later
            .body
            .contains(r#""current_ma":{"value":15800,"age_ms":1200,"stale":false}"#),
        "{}",
        later.body
    );
}

#[test]
fn scenario_never_observed_measurement() {
    // No frame was ever exchanged: no reading of any kind exists yet.
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &context(), "never_observed");
    // The voltage is never null: the nominal one exists from boot (`m2-grid-voltage` D4).
    assert!(ex.body.contains(r#""voltage_mv":{"value":"#), "{}", ex.body);
    assert!(ex
        .body
        .contains(r#""status":{"kind":"unknown","paused_by":null,"fault_state":null}"#));
}

#[test]
fn scenario_version_reported() {
    let doc = info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        "nova-a1b2c3",
        FlashErases {
            nvs: 12,
            otadata: 1,
            app: 0,
            other: 0,
        },
        Some(ControllerVersion {
            firmware: "8.2.1",
            rapi: "5.1.0",
        }),
        NetworkView {
            join: None,
            station: Some(StationLink {
                ssid: "home",
                ipv4: [192, 168, 1, 42],
                rssi_dbm: -61,
            }),
            access_point: None,
        },
    );
    let call = route(&request("GET", "/api/v1/info", "")).expect("routed");
    assert!(matches!(call, Call::GetInfo));
    let ex = exchange(|buf| render::json(200, &doc, buf));
    write("Info", "version_reported", &ex);
    assert_eq!(
        ex.body,
        r#"{"api_version":"1.1","firmware_version":"0.1.0","build":"2026-12-08.g1a2b3c4","device_id":"24a1b2a1b2c3","hostname":"nova-a1b2c3","flash_erases":{"nvs":12,"otadata":1,"app":0,"other":0},"controller":{"firmware":"8.2.1","rapi":"5.1.0"},"network":{"station":{"ssid":"home","ipv4":"192.168.1.42","rssi_dbm":-61},"access_point":null,"join":null}}"#
    );
    assert!(api::state::API_VERSION.starts_with("1."));
}

#[test]
fn mode_off_and_the_minimum_off_time_show_in_the_state() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    let t0 = h.sent[h.index_of(from, "FS").expect("`$FS`")].at_ms;
    h.advance(t0 + 10_000 - h.now);
    let off = get_state(&h, h.now, &context(), "mode_off");
    assert!(off.body.contains(r#""mode":"off""#), "{}", off.body);
    assert!(off
        .body
        .contains(r#""kind":"paused","paused_by":"mode_off""#));
    assert!(off.body.contains(r#""closed_gates":["mode_off"]"#));
    assert!(off
        .body
        .contains(r#""requested":{"kind":"pause","current_ma":null}"#));
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(h.ch.state(h.now).resume_at_ms, Some(t0 + MIN_OFF_MS));
    let waiting = get_state(&h, h.now, &context(), "resume_countdown");
    assert!(
        waiting.body.contains(r#""resume_in_ms":20000"#),
        "{}",
        waiting.body
    );
}

fn value<T>(value: T, observed_at_ms: u64) -> Value<T> {
    Value {
        value,
        observed_at_ms,
        stale: true,
    }
}

pub fn full_state() -> ChargerState {
    let mut closed = Gates::NONE;
    for gate in Gate::ALL {
        closed.insert(gate);
    }
    ChargerState {
        seq: u32::MAX,
        link: LinkStatus::Unsupported,
        status: ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::UserPause),
        },
        settings: UserSettings {
            mode: Mode::Normal,
            permanent_ma: u32::MAX,
            temporary: Some(TemporarySetting {
                limit_ma: u32::MAX,
                set_at_unix_s: u64::MAX,
                until_unix_s: u64::MAX,
            }),
        },
        settings_rev: u32::MAX,
        shedding: SheddingStatus {
            state: SheddingState::Fallback {
                kind: Fallback::Stop,
                reason: Reason::SettingsUnreadable,
            },
            power_limit_w: Some(u32::MAX),
        },
        user_limit_ma: u32::MAX,
        permitted_ma: u32::MAX,
        binding: CapSource::ControllerMax,
        caps: CapSource::ALL.map(|source| CapStatus {
            source,
            state: CapState::Stale { value_ma: u32::MAX },
        }),
        closed,
        requested: ControllerTarget::Run { current_a: 255 },
        controller_capacity_ma: Some(value(u32::MAX, 0)),
        controller_max_ma: Some(value(u32::MAX, 0)),
        measured_current_ma: Some(value(i32::MIN, 0)),
        voltage: EffectiveVoltage {
            value_mv: u32::MAX,
            source: VoltageSource::Measured {
                received_at_ms: u64::MAX,
            },
        },
        voltage_check_disabled: true,
        power_w: Some(value(i32::MIN, 0)),
        energy: EnergyCounters::default(),
        vehicle_connected: Some(true),
        vehicle_fresh_until_ms: Some(u64::MAX),
        temperature_dc: Some(value(i16::MIN, 0)),
        resume_at_ms: Some(u64::MAX),
        button_owned: true,
        events_dropped: u32::MAX,
        pause_confirmed_at_ms: Some(u64::MAX),
        update_hold: Some(UpdateHold {
            upload: u32::MAX,
            since_ms: u64::MAX,
        }),
    }
}

#[test]
fn the_worst_case_state_serialises_within_the_state_buffer() {
    let ctx = StateContext {
        clock: ClockStatus::Synced {
            last_sync_age_s: u32::MAX,
        },
        clock_jumped: true,
        storage_read_only: true,
        last_update_failed: true,
        pin_status: PinStatus::RecoveryRequired,
        // `false` is one byte wider than `true` in every boolean below.
        commissioned: false,
        // An update under way, every field at its widest (`m1-ota` D2).
        firmware_update: Some(api::state::FirmwareProgress {
            received_bytes: u32::MAX,
            total_bytes: u32::MAX,
        }),
        warnings: Warnings {
            installer_unreadable: true,
            user_settings_lost: true,
            system_unreadable: true,
            extra_host_names_dropped: true,
            settings_not_saved: true,
            installer_not_saved: true,
            reset_stalled: true,
            ap_password_default: true,
            energy_meter_unreadable: true,
            mqtt_config_unreadable: true,
        },
        limits_rev: u32::MAX,
        system_rev: u32::MAX,
        energy: api::state::EnergyView {
            session_wh: u64::MAX,
            session_charge_time_s: u32::MAX,
            // `false` is one byte wider than `true`.
            session_open: false,
            total_wh: u64::MAX,
        },
    };
    let mut s = full_state();
    s.vehicle_connected = Some(false);
    s.button_owned = false;
    s.measured_current_ma.as_mut().unwrap().stale = false;
    s.temperature_dc.as_mut().unwrap().stale = false;
    s.controller_capacity_ma.as_mut().unwrap().stale = false;
    s.controller_max_ma.as_mut().unwrap().stale = false;
    s.power_w.as_mut().unwrap().stale = false;
    // Observations at 0 and a resume at u64::MAX: `now` near 10^19 makes every age and the
    // countdown 19 or 20 digits wide.
    let now_ms = 10_000_000_000_000_000_000;
    let mut buf = [0u8; STATE_BUF];
    let reply = render::json(
        200,
        &state_doc(
            &Snapshot {
                state: s,
                read_at_ms: now_ms,
                installer_max_ma: u32::MAX,
            },
            now_ms,
            &ctx,
        ),
        &mut buf,
    )
    .expect("fits");
    assert!(reply.len <= STATE_BUF, "{} bytes", reply.len);
    // The fixture is the true worst case (1,751 B measured, 1,922 B before the two `$GU` fields went; task 4.1 adds the meter's): a shrinking one would hide growth.
    assert!(reply.len >= 1751, "{} bytes", reply.len);
    let body = std::str::from_utf8(&buf[..reply.len]).unwrap();
    for gate in ["mode_off", "below_minimum", "installer_config_invalid"] {
        assert!(body.contains(gate));
    }
    assert!(body.contains("reset_stalled") && body.contains("clock_jump"));
    assert!(body.contains("storage_read_only") && body.contains("last_update_failed"));
    assert!(body
        .contains(r#""firmware_update":{"received_bytes":4294967295,"total_bytes":4294967295}"#));
    assert!(body.contains(r#""controller_max_ma":4294967295"#));
    // A buffer one byte short is an error, never a truncated document.
    let mut short = vec![0u8; reply.len - 1];
    assert!(render::json(
        200,
        &state_doc(
            &Snapshot {
                state: s,
                read_at_ms: now_ms,
                installer_max_ma: u32::MAX,
            },
            now_ms,
            &ctx,
        ),
        &mut short
    )
    .is_err());
}

#[test]
fn clock_pin_and_warnings_follow_the_config_layer() {
    let h = ChargerHarness::new(
        ChargerConfig::new(0),
        normal(6000),
        FakeController::idle_v9(),
    );
    let ctx = StateContext {
        clock: ClockStatus::Unset,
        clock_jumped: false,
        storage_read_only: false,
        last_update_failed: false,
        pin_status: PinStatus::Unclaimed,
        commissioned: false,
        firmware_update: None,
        warnings: Warnings::default(),
        limits_rev: 0,
        system_rev: 0,
        energy: Default::default(),
    };
    let fresh = get_state(&h, 0, &ctx, "fresh_unit");
    assert!(fresh
        .body
        .contains(r#""clock":{"state":"unset","last_sync_age_s":null}"#));
    assert!(fresh
        .body
        .contains(r#""installer":{"pin_status":"unclaimed","commissioned":false,"limits_rev":0,"system_rev":0}"#));
    assert!(
        fresh
            .body
            .ends_with(r#""warnings":[],"firmware_update":null}"#),
        "{}",
        fresh.body
    );

    let unsaved = StateContext {
        firmware_update: None,
        warnings: Warnings {
            installer_not_saved: true,
            ..Warnings::default()
        },
        clock_jumped: true,
        storage_read_only: false,
        last_update_failed: false,
        ..ctx
    };
    let ex = get_state(&h, 0, &unsaved, "unsaved_decrease");
    assert!(
        ex.body.ends_with(
            r#""warnings":["installer_config_not_saved","clock_jump"],"firmware_update":null}"#
        ),
        "{}",
        ex.body
    );

    // Design D17: a storage fault latched the map (or it was read-only from boot).
    let latched = StateContext {
        storage_read_only: true,
        last_update_failed: false,
        ..ctx
    };
    let ex = get_state(&h, 0, &latched, "storage_read_only");
    assert!(
        ex.body
            .ends_with(r#""warnings":["storage_read_only"],"firmware_update":null}"#),
        "{}",
        ex.body
    );
}

/// A snapshot read at `read_at_ms` that shows a charging vehicle on a fresh link.
fn charging_snapshot(read_at_ms: u64) -> Snapshot {
    let fresh = |v: i32| Value {
        value: v,
        observed_at_ms: read_at_ms,
        stale: false,
    };
    let mut state = full_state();
    state.link = LinkStatus::Up;
    state.power_w = Some(fresh(11_040));
    state.vehicle_connected = Some(true);
    Snapshot {
        state,
        read_at_ms,
        installer_max_ma: 32_000,
    }
}

#[test]
fn scenario_vehicle_reading_ages_out_between_snapshot_and_serve() {
    // F45 at serve time: the snapshot is fresh, but the reading behind `vehicle_connected` is
    // not, once the doc is served up to `SNAPSHOT_MAX_AGE_MS` after the snapshot.
    let mut snap = charging_snapshot(10_000);
    snap.state.vehicle_fresh_until_ms = Some(10_400);
    let mut buf = [0u8; STATE_BUF];
    let mut vehicle = |now_ms: u64| {
        let reply =
            render::json(200, &state_doc(&snap, now_ms, &context()), &mut buf).expect("fits");
        let doc = std::string::String::from_utf8(buf[..reply.len].to_vec()).expect("UTF-8");
        assert!(doc.contains(r#""status":{"#), "{doc}");
        if doc.contains(r#""vehicle_connected":true"#) {
            Some(true)
        } else {
            assert!(doc.contains(r#""vehicle_connected":null"#), "{doc}");
            None
        }
    };
    assert_eq!(vehicle(10_000), Some(true));
    assert_eq!(vehicle(10_400), Some(true), "the last instant of the bound");
    assert_eq!(vehicle(10_401), None, "one millisecond past it");
    assert_eq!(vehicle(10_000 + api::state::SNAPSHOT_MAX_AGE_MS), None);
    // A flag with no age bound fails closed.
    snap.state.vehicle_fresh_until_ms = None;
    let reply = render::json(200, &state_doc(&snap, 10_000, &context()), &mut buf).expect("fits");
    let doc = std::string::String::from_utf8(buf[..reply.len].to_vec()).expect("UTF-8");
    assert!(doc.contains(r#""vehicle_connected":null"#), "{doc}");
}

#[test]
fn scenario_nova_stalled() {
    // F45, F-I5: core 1 stopped publishing while the last snapshot showed a vehicle and link up.
    let snap = charging_snapshot(10_000);
    let now_ms = 10_000 + api::state::SNAPSHOT_MAX_AGE_MS;
    let mut buf = [0u8; STATE_BUF];
    let doc = |now_ms: u64, buf: &mut [u8]| {
        let reply = render::json(200, &state_doc(&snap, now_ms, &context()), buf).expect("fits");
        std::string::String::from_utf8(buf[..reply.len].to_vec()).expect("UTF-8")
    };
    // At the maximum age the snapshot still counts as current.
    let live = doc(now_ms, &mut buf);
    assert!(live.contains(r#""vehicle_connected":true"#), "{live}");
    assert!(
        live.contains(r#""power_w":{"value":11040,"age_ms":1000,"stale":false}"#),
        "{live}"
    );
    // One millisecond later it does not.
    let stalled = doc(now_ms + 1, &mut buf);
    assert!(stalled.contains(r#""vehicle_connected":null"#), "{stalled}");
    assert!(
        stalled.contains(r#""power_w":{"value":11040,"age_ms":1001,"stale":true}"#),
        "{stalled}"
    );
    assert!(
        stalled.contains(r#""link":"up""#),
        "link is as of the last snapshot: {stalled}"
    );
}

// ---- m2-phases-energy-meter 4.1: the energy meter and the power --------------------------

#[test]
fn scenario_three_phase_charge() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.set_installer(32_000, 3);
    h.advance(12_000);
    let at = h.ch.state(h.now).power_w.expect("a power").observed_at_ms;
    let ex = get_state(&h, at + 400, &context(), "three_phase_charge");
    assert!(
        ex.body
            .contains(r#""power_w":{"value":11040,"age_ms":400,"stale":false}"#),
        "{}",
        ex.body
    );
    // The old measurements of the controller's own energy are gone.
    for gone in [
        r#""charge_time_s":"#,
        "session_energy_wh",
        "lifetime_energy_wh",
    ] {
        assert!(!ex.body.contains(gone), "{gone} in {}", ex.body);
    }
}

#[test]
fn power_is_null_without_a_reading() {
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &context(), "no_power");
    assert!(ex.body.contains(r#""power_w":null"#), "{}", ex.body);
}

fn meter_view(saved: Saved) -> EnergyView {
    EnergyView::of(&Meter::restore(saved))
}

#[test]
fn scenario_after_unplug() {
    let ctx = StateContext {
        energy: meter_view(Saved {
            total_mwh: 1_235_000_000,
            session_mwh: 12_400_000,
            session_time_s: 7_380,
            session_open: false,
            importable: true,
        }),
        ..context()
    };
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &ctx, "after_unplug");
    assert!(
        ex.body.contains(
            r#""energy":{"session_wh":12400,"session_charge_time_s":7380,"session_open":false,"total_wh":1235000}"#
        ),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_fresh_unit() {
    let ctx = StateContext {
        energy: meter_view(Saved::FRESH),
        ..context()
    };
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &ctx, "fresh_meter");
    assert!(
        ex.body.contains(
            r#""energy":{"session_wh":0,"session_charge_time_s":0,"session_open":false,"total_wh":0}"#
        ),
        "{}",
        ex.body
    );
}

#[test]
fn the_unreadable_meter_warning_is_shown() {
    let ctx = StateContext {
        warnings: Warnings {
            energy_meter_unreadable: true,
            ..Warnings::default()
        },
        ..context()
    };
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &ctx, "energy_meter_unreadable");
    assert!(
        ex.body
            .ends_with(r#""warnings":["energy_meter_unreadable"],"firmware_update":null}"#),
        "{}",
        ex.body
    );
}

/// `m2-mqtt-client` D7: unreadable MQTT settings are a state warning with their own wire name.
#[test]
fn the_unreadable_mqtt_warning_is_shown() {
    let ctx = StateContext {
        warnings: Warnings {
            mqtt_config_unreadable: true,
            ..Warnings::default()
        },
        ..context()
    };
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &ctx, "mqtt_config_unreadable");
    assert!(
        ex.body
            .ends_with(r#""warnings":["mqtt_config_unreadable"],"firmware_update":null}"#),
        "{}",
        ex.body
    );
}

/// A snapshot of a fresh harness with the effective voltage replaced, read at `read_at_ms`.
fn voltage_snapshot(voltage: EffectiveVoltage, read_at_ms: u64) -> Snapshot {
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let mut snap = Snapshot::read(&h.ch, read_at_ms);
    snap.state.voltage = voltage;
    snap
}

fn state_json(snap: &Snapshot, now_ms: u64, ctx: &StateContext) -> std::string::String {
    exchange(|buf| render::json(200, &state_doc(snap, now_ms, ctx), buf)).body
}

#[test]
fn scenario_measured_voltage() {
    let measured = EffectiveVoltage {
        value_mv: 236_400,
        source: VoltageSource::Measured {
            received_at_ms: 8_000,
        },
    };
    let snap = voltage_snapshot(measured, 50_000);
    let body = state_json(&snap, 50_000, &context());
    assert!(
        body.contains(r#""voltage_mv":{"value":236400,"age_ms":42000,"stale":false},"voltage_source":"measured""#),
        "{body}"
    );
}

#[test]
fn scenario_nominal_voltage() {
    let nominal = EffectiveVoltage {
        value_mv: 230_000,
        source: VoltageSource::Nominal,
    };
    let snap = voltage_snapshot(nominal, 50_000);
    let body = state_json(&snap, 50_000, &context());
    assert!(
        body.contains(
            r#""voltage_mv":{"value":230000,"age_ms":0,"stale":false},"voltage_source":"nominal""#
        ),
        "{body}"
    );
}

#[test]
fn a_measured_voltage_never_goes_stale_with_its_age() {
    let measured = EffectiveVoltage {
        value_mv: 236_400,
        source: VoltageSource::Measured { received_at_ms: 0 },
    };
    let snap = voltage_snapshot(measured, 10_000_000);
    let body = state_json(&snap, 10_000_000, &context());
    assert!(
        body.contains(r#""voltage_mv":{"value":236400,"age_ms":10000000,"stale":false}"#),
        "{body}"
    );
}

#[test]
fn scenario_voltage_when_nova_is_stalled() {
    let measured = EffectiveVoltage {
        value_mv: 236_400,
        source: VoltageSource::Measured {
            received_at_ms: 8_000,
        },
    };
    let nominal = EffectiveVoltage {
        value_mv: 230_000,
        source: VoltageSource::Nominal,
    };
    let now = 50_000 + api::state::SNAPSHOT_MAX_AGE_MS + 1;
    let body = state_json(&voltage_snapshot(measured, 50_000), now, &context());
    assert!(
        body.contains(r#""voltage_mv":{"value":236400,"age_ms":"#)
            && body.contains(r#""stale":true},"voltage_source":"measured""#),
        "{body}"
    );
    let body = state_json(&voltage_snapshot(nominal, 50_000), now, &context());
    assert!(
        body.contains(
            r#""voltage_mv":{"value":230000,"age_ms":0,"stale":true},"voltage_source":"nominal""#
        ),
        "{body}"
    );
}

#[test]
fn scenario_never_observed_temperature_is_null() {
    let h = ChargerHarness::new(config(), normal(16_000), FakeController::idle_v9());
    let ex = get_state(&h, 0, &context(), "never_observed_temperature");
    assert!(
        ex.body.contains(r#""temperature_ddegc":null"#),
        "{}",
        ex.body
    );
}

#[test]
fn the_voltage_check_disabled_warning_follows_the_link_flag() {
    let mut snap = voltage_snapshot(
        EffectiveVoltage {
            value_mv: 230_000,
            source: VoltageSource::Nominal,
        },
        0,
    );
    let body = state_json(&snap, 0, &context());
    assert!(body.contains(r#""warnings":[]"#), "{body}");
    snap.state.voltage_check_disabled = true;
    let body = state_json(&snap, 0, &context());
    assert!(
        body.contains(r#""warnings":["voltage_check_disabled"]"#),
        "{body}"
    );
}
