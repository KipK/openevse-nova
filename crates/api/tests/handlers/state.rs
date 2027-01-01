//! Task 3.2: the state and info documents (D5, D6), from a real `Charger`.
use api::render::{self, STATE_BUF};
use api::route::Call;
use api::state::{
    info_doc, state_doc, ControllerVersion, EnergyView, FlashErases, InfoDoc, LanguageDoc,
    NetworkView, ScheduleView, SheddingView, Snapshot, SolarView, StateContext, StationLink,
    VehicleView,
};
use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::{
    BoostView, ChargeStatus, ChargerState, Command, EnergyCounters, LinkStatus, Mode, PauseCause,
    UserSettings, Value, VehicleStatus, VehicleValue, VehicleWake, MIN_OFF_MS,
};
use evse_core::charger::{ChargerConfig, ControllerHealth, TemporarySetting, UpdateHold};
use evse_core::charger::{LimitValue, ScheduleStatus, SessionLimit, SessionLimitView};
use evse_core::constraints::{CapSource, CapState, CapStatus, ControllerTarget};
use evse_core::energy::{Meter, Saved};
use evse_core::grid::{EffectiveVoltage, VoltageSource};
use evse_core::measurement::{Quantity, RangeUnit, RawReading, Received};
use evse_core::shedding::inputs::InputStatus;
use evse_core::shedding::shedder::{InputView, Reason, SheddingState, SheddingStatus, INPUTS};
use evse_core::shedding::{Fallback, Settings};
use evse_core::solar::{self, SolarStatus};
use rapi::link::{CheckState, SafetyCheck};

use crate::charger_support::house::{option_on, House, Sun};
use crate::charger_support::{config, normal, ChargerHarness, Grid};
use crate::commands::post;
use crate::link_support::{FakeController, Override};
use crate::samples::{exchange, request, route, sample, settings, write, Exchange};
use api::ws::FRAME_BUF;

/// The information document of a unit with nothing known about its controller or network.
pub fn info() -> InfoDoc<'static> {
    info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        settings("nova-a1b2c3"),
        FlashErases::default(),
        None,
        NetworkView::default(),
    )
}

/// The health before anything was read.
pub fn unread_health() -> ControllerHealth {
    ControllerHealth {
        checks: SafetyCheck::ALL.map(|check| (check, CheckState::NotReported)),
        fault_counters: None,
    }
}

pub fn context() -> StateContext {
    StateContext {
        clock: ClockStatus::Synced {
            last_sync_age_s: 812,
        },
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
        vehicle: VehicleView::EMPTY,
        energy: Default::default(),
        rfid: api::state::RfidView::FREE,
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

/// [`get_state`] with the session limit the glue would publish.
pub fn get_state_with_limit(h: &ChargerHarness, case: &str) -> Exchange {
    let ctx = StateContext {
        session_limit: h.ch.session_limit(),
        ..context()
    };
    get_state(h, h.now, &ctx, case)
}

/// [`get_state`] with the session limit and the values of the car that the glue would publish, for
/// these topics.
pub fn get_state_with_car(h: &ChargerHarness, topics: &[Quantity], case: &str) -> Exchange {
    let configured = topics.iter().fold(0, |bits, q| bits | 1 << q.index());
    let ctx = StateContext {
        session_limit: h.ch.session_limit(),
        vehicle: VehicleView::read(&h.ch, configured, h.now),
        ..context()
    };
    get_state(h, h.now, &ctx, case)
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
    let limits = r#""limits":{"permanent_ma":16000,"temporary":null,"user_limit_ma":16000,"installer_max_ma":32000,"controller_max_ma":32000,"permitted_ma":16000,"binding":"user","caps":{"comms_loss":null,"cable":20000,"controller_max":32000,"installer":32000,"user":16000,"load_shedding":null,"solar":null},"temperature_ma":null}"#;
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
    assert!(ex.body.contains(r#""vehicle_wake":null"#));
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
        settings("nova-a1b2c3"),
        FlashErases {
            nvs: 12,
            otadata: 1,
            app: 0,
            other: 0,
        },
        Some(ControllerVersion {
            firmware: "8.2.3",
            rapi: "5.1.0",
            health: unread_health(),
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
        r#"{"api_version":"1.1","firmware_version":"0.1.0","build":"2026-12-08.g1a2b3c4","device_id":"24a1b2a1b2c3","hostname":"nova-a1b2c3","flash_erases":{"nvs":12,"otadata":1,"app":0,"other":0},"controller":{"firmware":"8.2.3","rapi":"5.1.0","health":{"fault_counts":null,"safety_checks":{"diode":null,"vent":null,"ground":null,"stuck_relay":null,"gfi_self_test":null,"temperature":null,"over_current":null,"boot_lock":null}}},"network":{"station":{"ssid":"home","ipv4":"192.168.1.42","rssi_dbm":-61},"access_point":null,"join":null},"open_pages":["schedule"],"phases":null}"#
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
    let [closed, _] = crate::widest_gate_sets();
    ChargerState {
        seq: u32::MAX,
        link: LinkStatus::Unsupported,
        status: ChargeStatus::Paused {
            cause: PauseCause::MinOffTime,
        },
        settings: UserSettings {
            mode: Mode::Scheduled,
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
            overrun_signal: false,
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
        cable_at_least_a: Some(u8::MAX),
        temperature_limited_a: Some(u8::MAX),
        measured_current_ma: Some(value(i32::MIN, 0)),
        voltage: EffectiveVoltage {
            value_mv: u32::MAX,
            source: VoltageSource::Measured { received_at_ms: 0 },
        },
        voltage_check_disabled: true,
        power_w: Some(value(i32::MIN, 0)),
        energy: EnergyCounters::default(),
        vehicle_connected: Some(true),
        vehicle_wake: Some(VehicleWake::NoAnswer),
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

/// The longest state and reason, the option off (`false`), a hold that ends at `u64::MAX` and
/// the widest readings in watts.
pub fn widest_solar() -> SolarView {
    let widest_w = Some(i32::MIN / 1000);
    SolarView(SolarStatus {
        enabled: false,
        state: solar::State::NoData(solar::Reason::Input(Reason::WaitingReadings)),
        hold_until_ms: Some(u64::MAX),
        grid_power_w: widest_w,
        battery_power_w: widest_w,
        solar_power_w: widest_w,
    })
}

/// Energy, the kind with the longer names, at the width of the type.
pub fn widest_session_limit() -> SessionLimitView {
    SessionLimitView {
        limit: SessionLimit {
            value: LimitValue::EnergyWh(u32::MAX),
            from: u32::MAX,
            reached: false,
        },
        used: u32::MAX,
    }
}

/// Off (`false` is the wider boolean), every number at the width of its type, a Boost that ends
/// at `u64::MAX`.
pub fn widest_schedule() -> ScheduleView {
    ScheduleView {
        status: ScheduleStatus {
            in_slot: Some(false),
            goal_reached: false,
            now_minute: Some(u16::MAX),
            next_minute: Some(u32::MAX),
        },
        boost: Some(BoostView {
            until_ms: Some(u64::MAX),
        }),
    }
}

/// Every topic set, the numbers at the width of their type, the ages at their bound; at `now_ms`.
pub fn widest_vehicle(now_ms: u64) -> VehicleView {
    let widest = Some(VehicleValue {
        value: u32::MAX,
        received_at_ms: Some(0),
    });
    VehicleView {
        sources: Quantity::VEHICLE_BITS,
        status: VehicleStatus {
            range_unit: RangeUnit::Km,
            soc_pct: widest,
            range: widest,
            charge_ends_at_ms: Some(now_ms.saturating_add(u64::from(u32::MAX) * 1000)),
            charge_limit_pct: widest,
        },
    }
}

/// Every input needed, retained, `waiting` (the longest status with `missing`), with the widest
/// value its type holds and received at 0.
pub fn widest_shedding() -> SheddingView {
    SheddingView(
        [Some(InputView {
            status: InputStatus::Waiting,
            reading: Some((i32::MIN, 0)),
            retained: true,
        }); INPUTS],
    )
}

#[test]
fn the_worst_case_state_serialises_within_the_state_buffer() {
    // Observations at 0 and a resume at u64::MAX: `now` near 10^19 makes every age and the
    // countdown 19 or 20 digits wide.
    let now_ms = 10_000_000_000_000_000_000;
    let ctx = StateContext {
        safety_check_disabled: true,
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
        shedding_rev: u32::MAX,
        shedding: widest_shedding(),
        solar_rev: u32::MAX,
        solar: widest_solar(),
        session_limit: Some(widest_session_limit()),
        schedule_enabled: false,
        schedule_rev: u32::MAX,
        schedule: widest_schedule(),
        vehicle: widest_vehicle(now_ms),
        energy: api::state::EnergyView {
            session_wh: u64::MAX,
            session_charge_time_s: u32::MAX,
            // `false` is one byte wider than `true`.
            session_open: false,
            total_wh: u64::MAX,
        },
        // The longest name; `false` is wider than `true`.
        rfid: api::state::RfidView {
            access: evse_core::charger::RfidAccess::SettingsError,
            remote_start: false,
            unknown_badge_at_ms: None,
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
    // The fixture is the true worst case (3,434 B with `cable_at_least_ma`): a shrinking one would hide
    // growth.
    assert!(reply.len >= 3434, "{} bytes", reply.len);
    let body = std::str::from_utf8(&buf[..reply.len]).unwrap();
    assert!(body.contains(r#""temperature_ma":255000"#), "{body}");
    assert!(body.contains(r#""vehicle_wake":"no_answer""#), "{body}");
    // First in the list: MQTT keeps only its first 255 bytes.
    assert!(body.contains(r#""warnings":["temperature_limited","safety_check_disabled","#));
    assert!(body.contains(
        r#""session_limit":{"target_wh":4294967295,"used_wh":4294967295,"reached":false}"#
    ));
    assert!(body.contains(
        r#""vehicle":{"soc_pct":4294967295,"range_km":4294967295,"charge_time_left_s":4294967295,"charge_limit_pct":4294967295,"soc_age_s":86400,"range_age_s":86400}"#
    ));
    for gate in [
        "mode_off",
        "below_minimum",
        "installer_config_invalid",
        "session_limit",
        "schedule",
    ] {
        assert!(body.contains(gate));
    }
    assert!(body.contains("reset_stalled") && body.contains("clock_jump"));
    assert!(body.contains("storage_read_only") && body.contains("last_update_failed"));
    assert!(body
        .contains(r#""firmware_update":{"received_bytes":4294967295,"total_bytes":4294967295}"#));
    assert!(body.contains(r#""controller_max_ma":4294967295"#));
    assert!(body.contains(r#""grid_current_l3":{"status":"waiting""#));
    // Scenario "Widest state": with the wait for a start, which is never closed beside the badge
    // or the schedule, nor in mode Scheduled.
    let [_, closed] = crate::widest_gate_sets();
    let waiting = ChargerState {
        closed,
        settings: UserSettings {
            mode: Mode::Normal,
            ..s.settings
        },
        ..s
    };
    let mut other = [0u8; STATE_BUF];
    let longest = reply.len;
    let snapshot = Snapshot {
        state: waiting,
        read_at_ms: now_ms,
        installer_max_ma: u32::MAX,
    };
    let reply_waiting =
        render::json(200, &state_doc(&snapshot, now_ms, &ctx), &mut other).expect("fits");
    assert!(reply_waiting.len < longest, "{} bytes", reply_waiting.len);
    let body = std::str::from_utf8(&other[..reply_waiting.len]).unwrap();
    assert!(body.contains(r#""manual_start""#), "{body}");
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
        safety_check_disabled: false,
        pin_status: PinStatus::Unclaimed,
        commissioned: false,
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
        vehicle: VehicleView::EMPTY,
        energy: Default::default(),
        rfid: api::state::RfidView::FREE,
    };
    let fresh = get_state(&h, 0, &ctx, "fresh_unit");
    assert!(fresh
        .body
        .contains(r#""clock":{"state":"unset","last_sync_age_s":null}"#));
    assert!(fresh
        .body
        .contains(r#""installer":{"pin_status":"unclaimed","commissioned":false,"limits_rev":0,"system_rev":0,"shedding_rev":0,"solar_rev":0}"#));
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
        safety_check_disabled: false,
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
        safety_check_disabled: false,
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
            session_started_at_s: 0,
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

// ---- m2-load-shedding 4.3: caps and the `shedding` object, from a real `Charger` ----

/// Charging with a `permanent_ma` user limit, `settings` in force and every topic configured.
fn shedding_charger(permanent_ma: u32, settings: Settings, ctl: FakeController) -> ChargerHarness {
    let mut h = ChargerHarness::new(config(), normal(permanent_ma), ctl);
    h.grid = Some(Grid::new(settings));
    h.start();
    h
}

fn shedding(power_limit_w: u32, current_limit_ma: u32) -> Settings {
    Settings {
        enabled: true,
        power_limit_w,
        current_limit_ma,
        refresh_delay_s: 60,
        rise_filter_s: 0,
        ..Settings::DISABLED
    }
}

/// One message of each value (mW or mA), received now.
fn put(h: &mut ChargerHarness, values: &[(Quantity, i32)]) {
    for &(q, value) in values {
        h.grid.as_mut().expect("grid").readings[q.index()] =
            Some(RawReading::live(Ok(value), h.now));
    }
}

/// Live values (mW or mA) received now and every 5 s until `ms` later, the last one at the end.
fn feed(h: &mut ChargerHarness, values: &[(Quantity, i32)], ms: u64) {
    let end = h.now + ms;
    loop {
        put(h, values);
        h.advance((end - h.now).min(5_000));
        if h.now >= end {
            break;
        }
    }
}

/// `GET /state` with the per-input view read as core 1 would, served at `now_ms`.
fn get_shedding(h: &ChargerHarness, now_ms: u64, case: &str) -> String {
    let ctx = StateContext {
        shedding: SheddingView::read(&h.ch),
        ..context()
    };
    let ex = exchange(|buf| {
        render::json(
            200,
            &state_doc(&Snapshot::read(&h.ch, h.now), now_ms, &ctx),
            buf,
        )
    });
    sample("State", case, &ex);
    ex.body
}

/// The number after the first `"name":`, `None` for `null`.
fn number(body: &str, name: &str) -> Option<u64> {
    let (_, rest) = body
        .split_once(&format!("\"{name}\":"))
        .unwrap_or_else(|| panic!("no {name}: {body}"));
    let end = rest.find([',', '}']).expect("end of the value");
    rest[..end].parse().ok()
}

#[test]
fn scenario_cable_below_the_user_limit() {
    let mut ctl = FakeController::charging_v9();
    ctl.pp_cable_a = Some(13);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active
    ctl.state = 0x01;
    ctl.awake_state = 0x03;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(31_000);
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    h.inject(&at);
    h.advance(10_000);
    let doc = get_shedding(&h, h.now, "cable_below_user");
    assert!(!doc.contains("cable_at_least_ma"), "{doc}");
    let caps = r#""permitted_ma":13000,"binding":"cable","caps":{"comms_loss":null,"cable":13000,"controller_max":32000,"installer":32000,"user":16000,"load_shedding":null,"solar":null}"#;
    assert!(doc.contains(caps), "{doc}");
}

#[test]
fn scenario_cable_that_limits_nothing() {
    let mut ctl = FakeController::charging_v9();
    ctl.pp_cable_a = Some(32);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active
    ctl.awake_state = 0x03;
    ctl.ev_flag = true;
    let mut h = shedding_charger(16_000, Settings::DISABLED, ctl);
    h.advance(10_000);
    let doc = get_shedding(&h, h.now, "cable_limits_nothing");
    assert!(
        doc.contains(r#""solar":null},"cable_at_least_ma":32000,"#),
        "{doc}"
    );
    assert_eq!(number(&doc, "cable"), None, "{doc}");
    // Paused with the vehicle connected, the cable is still the same.
    h.ctl.state = 0xFE;
    let at = h.ctl.at_line();
    h.inject(&at);
    let doc = get_shedding(&h, h.now, "cable_limits_nothing_paused");
    assert!(doc.contains(r#""cable_at_least_ma":32000,"#), "{doc}");
    // Unplugged.
    h.ctl.ev_flag = false;
    let at = h.ctl.at_line();
    h.inject(&at);
    let doc = get_shedding(&h, h.now, "cable_unplugged_asleep");
    assert!(!doc.contains("cable_at_least_ma"), "{doc}");
    // The controller does not read the cable: nothing is known.
    let mut h = shedding_charger(16_000, Settings::DISABLED, FakeController::charging_v9());
    h.advance(10_000);
    let doc = get_shedding(&h, h.now, "cable_not_read");
    assert!(!doc.contains("cable_at_least_ma"), "{doc}");
}

#[test]
fn scenario_load_shedding_binds() {
    // A current limit of 11 A and a house drawing nothing: the cap is the limit.
    let mut h = shedding_charger(32_000, shedding(0, 11_000), FakeController::charging_v9());
    feed(&mut h, &[(Quantity::GridCurrentL1, 0)], 20_000);
    let doc = get_shedding(&h, h.now, "shedding_binds");
    assert_eq!(number(&doc, "load_shedding"), Some(11_000), "{doc}");
    assert_eq!(number(&doc, "permitted_ma"), Some(11_000), "{doc}");
    assert!(doc.contains(r#""binding":"load_shedding""#), "{doc}");
}

/// The controller takes whole amperes: the state says what it is told.
#[test]
fn scenario_cap_between_two_amperes() {
    let mut h = shedding_charger(32_000, shedding(0, 19_921), FakeController::charging_v9());
    feed(&mut h, &[(Quantity::GridCurrentL1, 0)], 20_000);
    let state = h.ch.state(h.now);
    assert_eq!(state.permitted_ma, 19_921);
    assert_eq!(state.requested, ControllerTarget::Run { current_a: 19 });
    let doc = get_shedding(&h, h.now, "cap_between_two_amperes");
    assert_eq!(number(&doc, "load_shedding"), Some(19_000), "{doc}");
    assert_eq!(number(&doc, "permitted_ma"), Some(19_000), "{doc}");
    assert!(
        doc.contains(r#""requested":{"kind":"run","current_ma":19000}"#),
        "{doc}"
    );
}

#[test]
fn scenario_caps_agree_with_the_permitted_current() {
    for cable in [None, Some(13), Some(32)] {
        for user in [6_000, 16_000, 32_000] {
            for limit_ma in [None, Some(0), Some(8_000), Some(12_345), Some(50_000)] {
                let mut ctl = FakeController::charging_v9();
                if cable.is_some() {
                    ctl.pp_cable_a = cable;
                    ctl.ge_flags |= 0x0040;
                }
                let settings = limit_ma.map_or(Settings::DISABLED, |ma| shedding(0, ma));
                let mut h = shedding_charger(user, settings, ctl);
                // A house 2 A over the limit for the zero one: the cap goes to 0.
                feed(&mut h, &[(Quantity::GridCurrentL1, 2_000)], 20_000);
                let doc = get_shedding(&h, h.now, "caps_agree");
                let lowest = [
                    "comms_loss",
                    "cable",
                    "controller_max",
                    "installer",
                    "user",
                    "load_shedding",
                ]
                .into_iter()
                .filter_map(|cap| number(&doc, cap))
                .min();
                assert_eq!(
                    lowest,
                    number(&doc, "permitted_ma"),
                    "{cable:?} {user} {limit_ma:?}: {doc}"
                );
            }
        }
    }
}

#[test]
fn scenario_active_with_a_live_meter() {
    let mut h = shedding_charger(
        32_000,
        shedding(20_000, 25_000),
        FakeController::charging_v9(),
    );
    let meter = [
        (Quantity::GridPower, 3_000_000),
        (Quantity::GridCurrentL1, 0),
    ];
    feed(&mut h, &meter, 20_000);
    // The last message, served 2000 ms after its receipt.
    put(&mut h, &meter);
    h.advance(2_000);
    let doc = get_shedding(&h, h.now, "shedding_active");
    let shedding = r#""shedding":{"state":"active","fallback":null,"reason":null,"power_limit_w":20000,"inputs":{"grid_power":{"status":"live","value_milli":3000000,"age_ms":2000},"grid_current_l1":{"status":"live","value_milli":0,"age_ms":2000}}}"#;
    assert!(doc.contains(shedding), "{doc}");
    assert_eq!(number(&doc, "load_shedding"), Some(25_000), "{doc}");
}

#[test]
fn scenario_fallback_after_the_feed_stopped() {
    let mut h = shedding_charger(32_000, shedding(9_000, 0), FakeController::charging_v9());
    feed(&mut h, &[(Quantity::GridPower, 3_000_000)], 20_000);
    let last = h.grid.as_ref().expect("grid").readings[Quantity::GridPower.index()]
        .and_then(|r| match r.received() {
            Received::Live { at_ms } => Some(at_ms),
            Received::Retained { .. } => None,
        })
        .expect("a reading");
    h.advance(last + 70_000 - h.now);
    let doc = get_shedding(&h, h.now, "shedding_fallback_stale");
    let shedding = r#""shedding":{"state":"fallback","fallback":"stop","reason":"input_stale","power_limit_w":9000,"inputs":{"grid_power":{"status":"stale","value_milli":3000000,"age_ms":70000}}}"#;
    assert!(doc.contains(shedding), "{doc}");
    assert_eq!(number(&doc, "load_shedding"), Some(0), "{doc}");
    assert!(doc.contains(r#""binding":"load_shedding""#), "{doc}");
    let (_, gates) = doc.split_once(r#""closed_gates":["#).expect("gates");
    let (gates, _) = gates.split_once(']').expect("end");
    assert!(gates.contains("below_minimum"), "{doc}");
}

#[test]
fn scenario_shedding_disabled() {
    let mut h = shedding_charger(32_000, Settings::DISABLED, FakeController::charging_v9());
    feed(&mut h, &[(Quantity::GridPower, 3_000_000)], 20_000);
    let doc = get_shedding(&h, h.now, "shedding_off");
    let shedding = r#""shedding":{"state":"off","fallback":null,"reason":null,"power_limit_w":null,"inputs":{}}"#;
    assert!(doc.contains(shedding), "{doc}");
    assert_eq!(number(&doc, "load_shedding"), None, "{doc}");
}

#[test]
fn every_shedding_name_and_input_reaches_its_own_member() {
    const NOW_MS: u64 = 10_000;
    const MEMBERS: [&str; INPUTS] = [
        "grid_power",
        "grid_current_l1",
        "grid_current_l2",
        "grid_current_l3",
    ];
    let statuses = [
        (InputStatus::Missing, "missing"),
        (InputStatus::Waiting, "waiting"),
        (InputStatus::Live, "live"),
        (InputStatus::Stale, "stale"),
        (InputStatus::Error, "error"),
    ];
    let reasons = [
        (Reason::SettingsUnreadable, "settings_unreadable"),
        (Reason::NoSource, "no_source"),
        (Reason::InputMissing, "input_missing"),
        (Reason::InputError, "input_error"),
        (Reason::InputStale, "input_stale"),
        (Reason::WaitingReadings, "waiting_readings"),
    ];
    let mut states = vec![
        (
            SheddingState::Off,
            r#""off","fallback":null,"reason":null"#.to_string(),
        ),
        (
            SheddingState::Active,
            r#""active","fallback":null,"reason":null"#.to_string(),
        ),
    ];
    for (kind, kind_name) in [(Fallback::Stop, "stop"), (Fallback::Min, "min")] {
        for (reason, reason_name) in reasons {
            states.push((
                SheddingState::Fallback { kind, reason },
                format!(r#""fallback","fallback":"{kind_name}","reason":"{reason_name}""#),
            ));
        }
    }
    let mut states: Vec<(SheddingState, bool, String)> = states
        .into_iter()
        .map(|(state, names)| (state, false, names))
        .collect();
    // The overrun signal takes the place of any other reason (`m5-overrun-signal` D7).
    states.push((
        SheddingState::Active,
        true,
        r#""active","fallback":null,"reason":"overrun_signal""#.to_string(),
    ));
    states.push((
        SheddingState::Fallback {
            kind: Fallback::Min,
            reason: Reason::InputStale,
        },
        true,
        r#""fallback","fallback":"min","reason":"overrun_signal""#.to_string(),
    ));
    for (n, (state, overrun_signal, names)) in states.into_iter().enumerate() {
        let mut ctx = context();
        let mut members = Vec::new();
        for (i, member) in MEMBERS.into_iter().enumerate() {
            // Every input takes every status over the table, and no two share a value or age.
            let (status, status_name) = statuses[(n + i) % statuses.len()];
            let (value, age_ms) = (1_000 * (i as i32 + 1), 100 * (i as u64 + 1));
            ctx.shedding.0[i] = Some(InputView {
                status,
                reading: Some((value, NOW_MS - age_ms)),
                retained: true,
            });
            members.push(format!(
                r#""{member}":{{"status":"{status_name}","value_milli":{value},"age_ms":{age_ms},"retained":true}}"#
            ));
        }
        let mut s = full_state();
        s.shedding = SheddingStatus {
            state,
            power_limit_w: Some(9_000),
            overrun_signal,
        };
        let mut buf = [0u8; STATE_BUF];
        let snapshot = Snapshot {
            state: s,
            read_at_ms: NOW_MS,
            installer_max_ma: 32_000,
        };
        let reply = render::json(200, &state_doc(&snapshot, NOW_MS, &ctx), &mut buf).unwrap();
        let body = std::str::from_utf8(&buf[..reply.len]).unwrap();
        let expected = format!(
            r#""shedding":{{"state":{names},"power_limit_w":9000,"inputs":{{{}}}}}"#,
            members.join(",")
        );
        assert!(body.contains(&expected), "{expected}\n{body}");
    }
}

// ---- m2-solar-divert 5.3: the `solar` object, from a real `Charger` ----

const NIGHT: Sun = Sun::Spare(-300);

/// `GET /state` with the solar view read as core 1 would, checked against the contract by
/// `api/check.sh`.
fn get_solar(house: &House, case: &str) -> String {
    let ctx = StateContext {
        solar: SolarView::read(&house.h.ch),
        ..context()
    };
    let now_ms = house.h.now;
    let ex = exchange(|buf| {
        render::json(
            200,
            &state_doc(&Snapshot::read(&house.h.ch, now_ms), now_ms, &ctx),
            buf,
        )
    });
    sample("State", case, &ex);
    ex.body
}

/// The `solar` object of a state document, without the braces around it.
fn solar_object(body: &str) -> &str {
    let (_, rest) = body.split_once(r#""solar":{"#).expect("a solar object");
    rest.split_once('}').expect("closed").0
}

#[test]
fn scenario_holding() {
    let mut house = House::charging(option_on());
    house.sun(NIGHT);
    house.run(60_000);
    let body = get_solar(&house, "solar_holding");
    assert!(
        solar_object(&body).starts_with(r#""enabled":true,"state":"holding","reason":null,"#),
        "{body}"
    );
    let left_ms = number(solar_object(&body), "hold_left_ms").expect("a hold");
    assert!((239_000..=241_000).contains(&left_ms), "{left_ms}");
    assert_eq!(number(&body, "solar"), Some(6_000), "{body}");
}

#[test]
fn scenario_meter_lost_during_a_charge() {
    let mut house = House::charging(option_on());
    house.sun(Sun::Silent);
    while !matches!(house.state(), solar::State::NoData(_)) {
        house.run(500);
    }
    let body = get_solar(&house, "solar_meter_lost");
    let solar = solar_object(&body);
    assert!(
        solar.contains(r#""state":"no_data","reason":"input_stale""#),
        "{body}"
    );
    assert!(solar.contains(r#""grid_power_w":null"#), "{body}");
    let left_ms = number(solar, "hold_left_ms").expect("a hold");
    assert!((299_000..=300_000).contains(&left_ms), "{left_ms}");
    assert_eq!(number(&body, "solar"), Some(6_000), "{body}");
    house.run(10_000);
    let later = get_solar(&house, "solar_meter_lost_later");
    assert_eq!(
        number(solar_object(&later), "hold_left_ms"),
        Some(left_ms - 10_000),
        "{later}"
    );
}

#[test]
fn scenario_resume_at_night() {
    let mut house = House::at_night(option_on());
    house.command(Command::Pause);
    house.run(31_000);
    let ex = post(
        &mut house.h,
        "/api/v1/commands/resume",
        "{}",
        "resume_at_night",
    );
    assert_eq!(ex.status, 200);
    let body = get_solar(&house, "solar_resume_at_night");
    assert!(
        body.contains(r#""status":{"kind":"paused","paused_by":"gate""#),
        "{body}"
    );
    assert!(
        body.contains(r#""closed_gates":["below_minimum"]"#),
        "{body}"
    );
    assert!(
        solar_object(&body).contains(r#""state":"waiting""#),
        "{body}"
    );
    assert_eq!(number(&body, "solar"), Some(0), "{body}");
}

#[test]
fn scenario_waiting_for_sun() {
    let house = House::at_night(option_on());
    let body = get_solar(&house, "solar_waiting");
    assert_eq!(
        solar_object(&body),
        r#""enabled":true,"state":"waiting","reason":null,"hold_left_ms":null,"grid_power_w":300,"battery_power_w":null,"solar_power_w":null"#,
        "{body}"
    );
    assert_eq!(number(&body, "solar"), Some(0), "{body}");
    assert!(
        body.contains(r#""closed_gates":["below_minimum"]"#),
        "{body}"
    );
}

#[test]
fn scenario_check_of_the_sign_in_mode_normal() {
    let mut house = House::new(option_on(), Mode::Normal, Sun::Spare(1_200));
    house.car_max_ma = 0;
    house.start();
    house.run(30_000);
    let body = get_solar(&house, "solar_sign_check");
    assert_eq!(
        solar_object(&body),
        r#""enabled":true,"state":"off","reason":null,"hold_left_ms":null,"grid_power_w":-1200,"battery_power_w":null,"solar_power_w":null"#,
        "{body}"
    );
    assert!(body.contains(r#""solar":null}"#), "{body}");
    // A snapshot that core 1 stopped refreshing has no live reading.
    let ctx = StateContext {
        solar: SolarView::read(&house.h.ch),
        ..context()
    };
    let snap = Snapshot::read(&house.h.ch, house.h.now);
    let later_ms = house.h.now + api::state::SNAPSHOT_MAX_AGE_MS + 1;
    let ex = exchange(|buf| render::json(200, &state_doc(&snap, later_ms, &ctx), buf));
    assert!(
        solar_object(&ex.body).contains(r#""grid_power_w":null"#),
        "{}",
        ex.body
    );
}

/// The widest state that the contract allows in mode Solar.
#[test]
fn scenario_contract_carries_the_new_names() {
    let mut snap = crate::ws::snapshot(u32::MAX, 6_000, 0);
    snap.state.settings.mode = Mode::Solar;
    snap.state.binding = CapSource::Solar;
    snap.state.caps = CapSource::ALL.map(|source| CapStatus {
        source,
        state: CapState::Fresh { value_ma: u32::MAX },
    });
    let ctx = StateContext {
        limits_rev: u32::MAX,
        system_rev: u32::MAX,
        shedding_rev: u32::MAX,
        solar_rev: u32::MAX,
        solar: widest_solar(),
        ..context()
    };
    let ex = exchange(|buf| render::json(200, &state_doc(&snap, 0, &ctx), buf));
    sample("State", "solar_widest", &ex);
    for name in [
        r#""mode":"solar""#,
        r#""binding":"solar""#,
        r#""solar":4294967000}"#,
        r#""solar_rev":4294967295"#,
        r#""state":"no_data","reason":"waiting_readings""#,
        r#""solar_power_w":-2147483"#,
    ] {
        assert!(ex.body.contains(name), "{name}: {}", ex.body);
    }
}

// ---- m2-session-limits 3.2: "State reports the session limit" ----

#[test]
fn scenario_half_way() {
    let mut h = crate::commands::charging(16_000);
    h.command(Command::SetSessionLimit(LimitValue::DurationS(7_200)))
        .unwrap();
    h.advance_until(3_700_000, |h| {
        h.ch.session_limit().is_some_and(|v| v.used >= 3_600)
    });
    let body = get_state_with_limit(&h, "session_limit_half_way").body;
    assert!(
        body.contains(r#""session_limit":{"target_s":7200,"used_s":3600,"reached":false}"#),
        "{body}"
    );
}

#[test]
fn scenario_reached() {
    // The EV-connected flag keeps the vehicle seen once the controller sleeps.
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.ev_flag = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    h.command(Command::SetSessionLimit(LimitValue::DurationS(300)))
        .unwrap();
    h.advance_until(400_000, |h| {
        h.ch.session_limit().is_some_and(|v| v.limit.reached)
    });
    h.advance(5_000);
    let body = get_state_with_limit(&h, "session_limit_reached").body;
    for part in [
        r#""session_limit":{"target_s":300,"used_s":300,"reached":true}"#,
        r#""kind":"paused","paused_by":"gate""#,
        r#""closed_gates":["session_limit"]"#,
    ] {
        assert!(body.contains(part), "{part}: {body}");
    }
}

#[test]
fn used_is_never_shown_above_the_target() {
    let h = crate::commands::charging(16_000);
    for (value, shown) in [
        (
            LimitValue::DurationS(300),
            r#"{"target_s":300,"used_s":300,"reached":false}"#,
        ),
        (
            LimitValue::EnergyWh(1_000),
            r#"{"target_wh":1000,"used_wh":1000,"reached":false}"#,
        ),
    ] {
        let ctx = StateContext {
            session_limit: Some(SessionLimitView {
                limit: SessionLimit {
                    value,
                    from: 0,
                    reached: false,
                },
                used: u32::MAX,
            }),
            ..context()
        };
        let body = get_state(&h, h.now, &ctx, "session_limit_clamped").body;
        assert!(body.contains(shown), "{body}");
    }
}

/// The names of the members of the top-level object; no string of the state has a brace, a
/// bracket or a quote in it here.
fn top_level_names(body: &str) -> Vec<&str> {
    let (mut depth, mut names, mut start) = (0, Vec::new(), None);
    for (i, c) in body.char_indices() {
        match c {
            '"' => match start.take() {
                None => start = Some(i + 1),
                Some(from) if depth == 1 && body[i + 1..].starts_with(':') => {
                    names.push(&body[from..i]);
                }
                Some(_) => {}
            },
            '{' | '[' if start.is_none() => depth += 1,
            '}' | ']' if start.is_none() => depth -= 1,
            _ => {}
        }
    }
    names
}

#[test]
fn scenario_client_that_does_not_know_it() {
    let mut h = crate::commands::charging(16_000);
    let without = get_state_with_limit(&h, "session_limit_none").body;
    assert!(without.contains(r#""session_limit":null,"#), "{without}");
    let today = [
        "seq",
        "link",
        "status",
        "mode",
        "limits",
        "settings_rev",
        "closed_gates",
        "rfid",
        "remote_start",
        "requested",
        "measurements",
        "energy",
        "vehicle_connected",
        "vehicle_wake",
        "resume_in_ms",
        "button_owned",
        "events_dropped",
        "clock",
        "installer",
        "shedding",
        "solar",
        "warnings",
        "firmware_update",
    ];
    let mut names = top_level_names(&without);
    names.retain(|n| !["session_limit", "boost", "schedule", "vehicle"].contains(n));
    assert_eq!(names, today);
    // With a limit in force, the rest of the document is the same, byte for byte.
    h.command(Command::SetSessionLimit(LimitValue::EnergyWh(10_000)))
        .unwrap();
    let snapshot = Snapshot::read(&h.ch, h.now);
    let render_with = |session_limit| {
        let ctx = StateContext {
            session_limit,
            ..context()
        };
        exchange(|buf| render::json(200, &state_doc(&snapshot, h.now, &ctx), buf)).body
    };
    let limit = r#""session_limit":{"target_wh":10000,"used_wh":0,"reached":false},"#;
    assert_eq!(
        render_with(h.ch.session_limit()).replace(limit, r#""session_limit":null,"#),
        render_with(None)
    );
}

// ---- m3-vehicle-data 3.1: "State reports the vehicle values" ----

const SOC: Quantity = Quantity::VehicleSoc;
const RANGE: Quantity = Quantity::VehicleRange;

fn car_tells(h: &mut ChargerHarness, quantity: Quantity, payload: &str, retained: bool) {
    let now = h.now;
    h.vehicle.tells(quantity, payload, retained, now);
}

#[test]
fn scenario_two_topics() {
    let mut h = crate::commands::charging(16_000);
    car_tells(&mut h, SOC, "62.4", false);
    h.advance(30_000);
    let body = get_state_with_car(&h, &[SOC, RANGE], "vehicle_two_topics").body;
    let want = r#""vehicle":{"soc_pct":62,"range_km":null,"soc_age_s":30,"range_age_s":null},"#;
    assert!(body.contains(want), "{body}");
}

/// `vehicle-data` too: "State of charge only" and "No topic".
#[test]
fn scenario_no_topic() {
    let mut h = crate::commands::charging(16_000);
    car_tells(&mut h, SOC, "62.4", false);
    h.advance(1_000);
    let body = get_state_with_car(&h, &[], "vehicle_no_topic").body;
    assert!(body.contains(r#""vehicle":null,"#), "{body}");
    let body = get_state_with_car(&h, &[SOC], "vehicle_soc_only").body;
    let want = r#""vehicle":{"soc_pct":62,"soc_age_s":1},"#;
    assert!(body.contains(want), "{body}");
}

/// `vehicle-data`: "Range in miles", "Value kept by the broker" (no age) and "Two minutes later",
/// with the four topics.
#[test]
fn the_values_of_the_car_have_their_unit_and_a_retained_one_no_age() {
    let mut h = crate::commands::charging(16_000);
    h.vehicle.store(RangeUnit::Mi);
    car_tells(&mut h, SOC, "62", true);
    car_tells(&mut h, RANGE, "187.5", false);
    car_tells(&mut h, Quantity::VehicleChargeTimeLeft, "3600", false);
    car_tells(&mut h, Quantity::VehicleChargeLimit, "90", false);
    h.advance(120_000);
    let body = get_state_with_car(&h, &Quantity::VEHICLE, "vehicle_four_topics").body;
    let want = r#""vehicle":{"soc_pct":62,"range_mi":187,"charge_time_left_s":3480,"charge_limit_pct":90,"soc_age_s":null,"range_age_s":120},"#;
    assert!(body.contains(want), "{body}");
}

/// "State reports the session limit", scenario "State of charge", and the two units.
#[test]
fn scenario_state_of_charge() {
    let mut h = crate::commands::charging(16_000);
    for (value, unit, shown) in [
        (
            LimitValue::SocPct(80),
            RangeUnit::Km,
            r#"{"target_soc_pct":80,"reached":false}"#,
        ),
        (
            LimitValue::RangeKm(300),
            RangeUnit::Km,
            r#"{"target_range_km":300,"reached":false}"#,
        ),
        (
            LimitValue::RangeMi(300),
            RangeUnit::Mi,
            r#"{"target_range_mi":300,"reached":false}"#,
        ),
    ] {
        h.vehicle.store(unit);
        car_tells(&mut h, SOC, "62", false);
        car_tells(&mut h, RANGE, "200", false);
        h.advance(1_000);
        h.command(Command::SetSessionLimit(value)).unwrap();
        let body = get_state_with_car(&h, &[SOC, RANGE], "vehicle_limit").body;
        assert!(
            body.contains(&format!(r#""session_limit":{shown},"#)),
            "{body}"
        );
    }
}

/// "Client that does not know it": the values of the car change nothing else.
#[test]
fn the_rest_of_the_state_is_the_same_with_the_values_of_the_car() {
    let mut h = crate::commands::charging(16_000);
    car_tells(&mut h, SOC, "62", false);
    h.advance(1_000);
    let vehicle = r#""vehicle":{"soc_pct":62,"soc_age_s":1},"#;
    let with = get_state_with_car(&h, &[SOC], "vehicle_known").body;
    let without = get_state_with_car(&h, &[], "vehicle_unknown").body;
    assert_eq!(with.replace(vehicle, r#""vehicle":null,"#), without);
}

/// `local-api` "Packs are served to the page": `languages` is absent while the packs are not read,
/// empty when there is none, and a change sends a new `info` message.
#[test]
fn a_change_of_languages_sends_a_new_info_message() {
    let cfg = config();
    let charger = evse_core::charger::Charger::new(cfg, normal(16_000));
    let snapshot = Snapshot::read(&charger, 0);
    let ctx = context();
    let one = [LanguageDoc {
        code: "de",
        version: heapless::String::try_from("v1.2.0").unwrap(),
    }];
    let mut session = api::ws::Session::new();
    let mut buf = [0; FRAME_BUF];
    let mut infos = Vec::new();
    let steps: [Option<&[LanguageDoc]>; 5] = [None, Some(&[]), Some(&one), Some(&one), Some(&[])];
    for (i, languages) in (0..).zip(steps) {
        for tick in 0..12 {
            let now = i * 60_000 + tick * 500;
            let doc = || info().with_languages(languages);
            let sent = session.poll(now, &snapshot, &ctx, doc, &mut buf).unwrap();
            let Some(len) = sent else { continue };
            let text = core::str::from_utf8(&buf[..len]).unwrap();
            if text.starts_with(r#"{"type":"info""#) {
                infos.push(text.to_owned());
            }
        }
    }
    assert_eq!(infos.len(), 4, "one per change: {infos:?}");
    assert!(!infos[0].contains("languages"));
    assert!(infos[1].ends_with(r#""languages":[]}}"#), "{}", infos[1]);
    assert!(
        infos[2].contains(r#""languages":[{"code":"de","version":"v1.2.0"}]"#),
        "{}",
        infos[2]
    );
    assert!(infos[3].contains(r#""languages":[]"#));
}
