//! The writer gives what `serde-json-core` gave: the same bytes, and a failure in the same buffers.

use std::{any::type_name, cell::RefCell, collections::BTreeSet, string::String, vec, vec::Vec};

use config::clock::ClockStatus;
use config::{MqttSettings, Pages, PinStatus, SystemConfig, VehicleSettings, Warnings};
use evse_core::charger::{
    BoostView, ButtonAction, Charger, ChargerConfig, ControllerFault, ControllerHealth, Event,
    EventKind, LimitValue, LinkStatus, SessionLimit, SessionLimitView, TemporarySetting,
    UserSettings, Value, VehicleStatus, VehicleValue, Warning,
};
use evse_core::constraints::{CapSource, Gate, Gates};
use evse_core::energy::Meter;
use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::shedding::inputs::InputStatus;
use evse_core::shedding::shedder::InputView;
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings as Solar;
use proptest::prelude::*;
use rapi::link::{CheckState, ConsoleEffect, ConsoleOutcome, ConsoleResult, SafetyCheck};
use rapi::typed::FaultCounters;
use serde::Serialize;

use super::to_slice;
use crate::error::ApiError;
use crate::input_token::{self, TokenChange};
use crate::lockout::PinMatched;
use crate::mqtt::dispatch::{dispatch, ReadingCells, SessionRx};
use crate::mqtt::reconnect::ErrorKind;
use crate::mqtt::resource::{self, ConnectionState, MqttView, SessionStatus, VehicleResource};
use crate::render::{self, BufferFull, LoginResult};
use crate::state::{
    info_doc, state_doc, AccessPointLink, ControllerVersion, EnergyView, FirmwareProgress,
    FlashErases, InfoDoc, JoinReason, JoinView, NetworkView, ScheduleView, SettingsView,
    SheddingView, Snapshot, SolarView, StateContext, StationLink, VehicleView,
};
use crate::ws::{render_event, Session, FRAME_BUF};

std::thread_local! {
    /// The types compared by this test.
    static COMPARED: RefCell<BTreeSet<&'static str>> = const { RefCell::new(BTreeSet::new()) };
}

/// Called by [`to_slice`] in the unit tests of this crate, so on every document that they render; the
/// tests under `tests/` use the crate without it.
pub(super) fn assert_written_as_by_the_reference<T: Serialize>(
    value: &T,
    ours: &[u8],
    written: Result<usize, BufferFull>,
) {
    let mut theirs = vec![0; ours.len()];
    let expected = serde_json_core::to_slice(value, &mut theirs);
    assert_eq!(written.ok(), expected.ok(), "{}", type_name::<T>());
    if let Ok(len) = written {
        let text = String::from_utf8_lossy;
        assert_eq!(text(&ours[..len]), text(&theirs[..len]));
    }
    COMPARED.with_borrow_mut(|types| types.insert(type_name::<T>()));
}

/// Renders a document in every buffer from nothing to its own length.
fn at_every_length<R>(render: impl Fn(&mut [u8]) -> Result<R, BufferFull>) {
    let mut buf = [0; FRAME_BUF];
    let enough = (0..buf.len()).find(|&len| render(&mut buf[..len]).is_ok());
    assert!(enough.is_some_and(|len| len > 1));
}

/// The numbers at the width of their types and every optional member present, or all of them absent.
fn state(full: bool) -> (Snapshot, StateContext) {
    let config = ChargerConfig::new(32_000);
    let charger = Charger::new(config, UserSettings::defaults(&config));
    let mut snapshot = Snapshot::read(&charger, 0);
    let mut ctx = StateContext {
        clock: ClockStatus::Unset,
        clock_jumped: false,
        storage_read_only: false,
        last_update_failed: false,
        safety_check_disabled: false,
        pin_status: PinStatus::Claimed,
        commissioned: true,
        warnings: Warnings::default(),
        firmware_update: None,
        limits_rev: 0,
        system_rev: 0,
        shedding_rev: 0,
        shedding: SheddingView::EMPTY,
        solar_rev: 0,
        solar: SolarView::EMPTY,
        session_limit: None,
        schedule_enabled: false,
        schedule_rev: 0,
        schedule: ScheduleView::EMPTY,
        vehicle: VehicleView::EMPTY,
        energy: EnergyView::default(),
        rfid: crate::state::RfidView::FREE,
    };
    if full {
        let s = &mut snapshot.state;
        s.seq = u32::MAX;
        s.settings.temporary = Some(temporary());
        s.closed = every_gate();
        s.measured_current_ma = Some(value(i32::MIN));
        s.controller_max_ma = Some(value(u32::MAX));
        s.controller_capacity_ma = Some(value(u32::MAX));
        s.temperature_dc = Some(value(i16::MIN));
        s.power_w = Some(value(i32::MAX));
        s.vehicle_connected = Some(true);
        s.vehicle_fresh_until_ms = Some(u64::MAX);
        s.resume_at_ms = Some(u64::MAX);
        s.temperature_limited_a = Some(u8::MAX);
        ctx.safety_check_disabled = true;
        ctx.last_update_failed = true;
        ctx.storage_read_only = true;
        ctx.firmware_update = Some(FirmwareProgress {
            received_bytes: 1,
            total_bytes: u32::MAX,
        });
        ctx.shedding = SheddingView(core::array::from_fn(|i| {
            Some(InputView {
                status: InputStatus::Live,
                reading: Some((-1, 0)),
                retained: i % 2 == 0,
            })
        }));
        ctx.solar.0.grid_power_w = Some(-1);
        ctx.session_limit = Some(SessionLimitView {
            limit: SessionLimit {
                value: LimitValue::EnergyWh(u32::MAX),
                from: 0,
                reached: false,
            },
            used: 7,
        });
        ctx.schedule.status.in_slot = Some(true);
        ctx.schedule.status.now_minute = Some(u16::MAX);
        ctx.schedule.boost = Some(BoostView { until_ms: None });
        ctx.vehicle = VehicleView {
            sources: Quantity::VEHICLE_BITS,
            status: VehicleStatus {
                range_unit: RangeUnit::Mi,
                soc_pct: Some(VehicleValue {
                    value: 80,
                    received_at_ms: Some(0),
                }),
                range: None,
                charge_ends_at_ms: None,
                charge_limit_pct: None,
            },
        };
        ctx.energy.total_wh = u64::MAX;
    }
    (snapshot, ctx)
}

fn value<T>(value: T) -> Value<T> {
    Value {
        value,
        observed_at_ms: 0,
        stale: false,
    }
}

fn temporary() -> TemporarySetting {
    TemporarySetting {
        limit_ma: 10_000,
        set_at_unix_s: 1,
        until_unix_s: u64::MAX,
    }
}

fn every_gate() -> Gates {
    let mut gates = Gates::NONE;
    Gate::ALL.into_iter().for_each(|gate| gates.insert(gate));
    gates
}

/// Each text needs an escape or has a character of several bytes.
fn info(full: bool) -> InfoDoc<'static> {
    let network = NetworkView {
        station: Some(StationLink {
            ssid: "caf\u{e9} \"\\\u{1}\u{1f}\n",
            ipv4: [192, 168, 1, 50],
            rssi_dbm: -61,
        }),
        access_point: Some(AccessPointLink {
            ssid: "nova-a1b2c3",
            clients: 2,
        }),
        join: Some(JoinView::Failed {
            join: 3,
            reason: JoinReason::WrongPassword,
        }),
    };
    let controller = ControllerVersion {
        firmware: "8.2.3\t",
        rapi: "5.2.1",
        health: ControllerHealth {
            checks: SafetyCheck::ALL.map(|check| (check, CheckState::Off)),
            fault_counters: Some(FaultCounters {
                gfi_trips: u32::MAX,
                no_ground_trips: u32::MAX,
                stuck_relay_trips: u32::MAX,
            }),
        },
    };
    info_doc(
        "0.1.0",
        "main",
        [0, 1, 2, 0xfd, 0xfe, 0xff],
        SettingsView {
            hostname: "nova",
            open_pages: if full { Pages::ALL } else { Pages::NONE },
            phases: full.then_some(3),
        },
        FlashErases::default(),
        full.then_some(controller),
        if full {
            network
        } else {
            NetworkView::default()
        },
    )
}

fn events() -> Vec<EventKind> {
    let (snapshot, _) = state(true);
    vec![
        EventKind::Status(snapshot.state.status),
        EventKind::Limit {
            permitted_ma: 6000,
            binding: CapSource::User,
        },
        EventKind::Gates(Gates::NONE),
        EventKind::Gates(every_gate()),
        EventKind::Settings(snapshot.state.settings),
        EventKind::Link(LinkStatus::Up),
        EventKind::ControllerRebooted { lost_notice: true },
        EventKind::HeartbeatMissed { while_away: false },
        EventKind::ControllerFault(ControllerFault::State { state: 255 }),
        EventKind::Button {
            long_press: false,
            action: ButtonAction::ResumeRefused(every_gate()),
        },
        EventKind::Warning(Warning::SafetyCheckDisabled(SafetyCheck::Diode)),
        EventKind::Warning(Warning::TargetStale),
    ]
}

/// A schedule with everything it can hold.
const SCHEDULE: &[u8] = br#"{"enabled":true,"slots":[{"days":31,"start_minute":0,"end_minute":360},{"days":1,"start_minute":5,"end_minute":6}],"sun_outside":false,"goal_wh":7000,"random_start_min":0,"time_zone":{"name":"Europe/Paris","offset_min":60,"summer":{"offset_min":-120,"start":{"month":3,"week":5,"weekday":7,"minute":120},"end":{"month":10,"week":4,"weekday":1,"minute":180}}}}"#;

fn frames() {
    for full in [false, true] {
        let (snapshot, ctx) = state(full);
        at_every_length(|buf| render::json(200, &state_doc(&snapshot, 9, &ctx), buf));
        at_every_length(|buf| render::json(200, &info(full), buf));
        at_every_length(|buf| Session::new().poll(0, &snapshot, &ctx, || info(full), buf));
        // The first `info` follows the first state.
        at_every_length(|buf| {
            let mut session = Session::new();
            let mut first = [0; FRAME_BUF];
            session.poll(0, &snapshot, &ctx, || info(full), &mut first)?;
            session.poll(0, &snapshot, &ctx, || info(full), buf)
        });
    }
    for kind in events() {
        let event = Event {
            seq: 1,
            at_ms: 0,
            kind,
        };
        at_every_length(|buf| render_event(&event, u64::MAX, buf));
    }
}

fn answers() {
    use crate::{command, console, energy, firmware_update, installer, schedule, wifi_join};
    use crate::{reset, wifi_scan};
    use evse_core::charger::{Accepted, Mode};

    let accepted = Accepted { settings_rev: 7 };
    at_every_length(|buf| command::render_outcome(command::Outcome::Replied(Ok(accepted)), buf));
    at_every_length(|buf| wifi_join::render_reply(Ok(1), buf));
    at_every_length(|buf| firmware_update::render_accepted("nova", "v1\"", true, buf));
    at_every_length(reset::render_accepted);
    at_every_length(|buf| console::render_toggle(true, buf));
    let command = rapi::ConsoleCommand::parse(b"$GE").unwrap();
    let outcome = ConsoleOutcome {
        id: 1,
        result: ConsoleResult::Ok("16 \"\\".try_into().unwrap()),
        effect: ConsoleEffect::None,
    };
    at_every_length(|buf| console::render_answer(&command, &outcome, buf));
    let networks = wifi_scan::build_reply(&[wifi_scan::ScanRecord {
        ssid: b"home \"2\"",
        rssi_dbm: -127,
        open: false,
    }]);
    at_every_length(|buf| render::json(200, &networks, buf));

    at_every_length(|buf| energy::render_job(Ok(u64::MAX), buf));
    for read in [None, Some(u32::MAX)] {
        at_every_length(|buf| energy::render_energy(&Meter::default(), 3, read, buf));
    }
    for body in [
        SCHEDULE,
        br#"{"enabled":false,"slots":[],"sun_outside":true,"goal_wh":null,"random_start_min":0,"time_zone":null}"#,
    ] {
        let schedule = schedule::put(body, Mode::Normal).unwrap();
        at_every_length(|buf| schedule::render(&schedule, buf));
    }

    let login = LoginResult {
        token: "0123456789abcdef",
        idle_timeout_s: 1,
        expires_in_s: 2,
    };
    at_every_length(|buf| render::json(200, &login, buf));
    for max_current_ma in [None, Some(32_000)] {
        let limits = installer::LimitsView {
            max_current_ma,
            phases: 3,
            phases_defaulted: false,
            saved: true,
            apply_pending: false,
        };
        at_every_length(|buf| installer::render_limits(limits, buf));
    }
    at_every_length(|buf| installer::render_shedding(&Shedding::DISABLED, buf));
    at_every_length(|buf| installer::render_solar(&Solar::default(), 30, buf));
    at_every_length(|buf| installer::render_restart_required(Ok(()), buf));
    let mut system = SystemConfig::fail_safe([1, 2, 3]);
    at_every_length(|buf| installer::render_system(&system, buf));
    at_every_length(|buf| installer::render_voltage(&system, buf));
    at_every_length(|buf| installer::render_led(&system, buf));
    at_every_length(|buf| installer::render_wake(&system, buf));
    at_every_length(|buf| installer::render_display_text(&system, buf));
    at_every_length(|buf| installer::render_host_names(&system, buf));
    for name in ["nova.lan", "nova.fritz.box"] {
        system
            .extra_host_names
            .push(name.try_into().unwrap())
            .unwrap();
    }
    at_every_length(|buf| installer::render_host_names(&system, buf));
    at_every_length(|buf| input_token::render_status(true, buf));
    let change = TokenChange::issue([0x5a; 32]).approve(PinMatched::for_tests());
    at_every_length(|buf| change.render(buf));
}

fn mqtt() {
    let cells = ReadingCells::new();
    let connected = SessionStatus {
        state: ConnectionState::Connected,
        last_error: Some((ErrorKind::Dns, 0)),
        connected_since_ms: Some(1),
        commands_refused: true,
        vehicle_refused: Quantity::VEHICLE_BITS,
    };
    for session in [SessionStatus::new(), connected] {
        let view = MqttView {
            settings: &MqttSettings::fail_safe([1, 2, 3]),
            session,
            cells: &cells,
            now_ms: 9,
            certificate_set: false,
        };
        let vehicle = VehicleResource {
            settings: &VehicleSettings::default(),
            session,
            cells: &cells,
            now_ms: 9,
        };
        at_every_length(|buf| resource::render_mqtt(&view, buf));
        at_every_length(|buf| resource::render_measurements(&view, buf));
        at_every_length(|buf| resource::render_vehicle(&vehicle, buf));
        // The second time with a value and an error.
        for (topic, payload) in [("l1", "-7"), ("soc", "x")] {
            let topics = [
                ("l1", Quantity::GridCurrentL1),
                ("soc", Quantity::VehicleSoc),
            ];
            let mut rx = SessionRx::new(cells.rev(), true);
            dispatch(&cells, &mut rx, &topics, topic, payload.as_bytes(), true, 1);
        }
    }
}

fn errors() {
    for error in [
        ApiError::InvalidBody,
        ApiError::InvalidField {
            field: "port",
            min: Some(1),
            max: None,
        },
        ApiError::InvalidPhases,
        ApiError::GateClosed(every_gate()),
        ApiError::TextsTooLong { over_bytes: 9 },
        ApiError::LockedOut { retry_after_s: 30 },
    ] {
        at_every_length(|buf| render::error(error, buf));
    }
}

/// Every type given to [`to_slice`] outside the tests.
const DOCUMENTS: [&str; 32] = [
    "Accepted",
    "AcceptedDoc",
    "AnswerDoc",
    "CommandAccepted",
    "EmptyDoc",
    "EnergyDoc",
    "Envelope",
    "EventFrame",
    "InfoDoc",
    "InfoFrame",
    "InputTokenDoc",
    "InputTokenStatusDoc",
    "InstallerDisplayTextDoc",
    "InstallerHostNamesDoc",
    "InstallerLedDoc",
    "InstallerLimitsDoc",
    "InstallerSheddingDoc",
    "InstallerSolarDoc",
    "InstallerSystemDoc",
    "InstallerVoltageDoc",
    "InstallerWakeDoc",
    "LoginResult",
    "MeasurementsDoc",
    "MqttDoc",
    "RapiConsoleDoc",
    "RestartRequired",
    "ScanReply",
    "ScheduleDocument",
    "StateDoc",
    "StateFrame",
    "TotalDoc",
    "VehicleDoc",
];

#[test]
fn every_document_is_written_as_by_the_reference_at_every_length() {
    frames();
    answers();
    mqtt();
    errors();
    let compared = COMPARED.take();
    let last_name = |path: &str| {
        let path = path.split('<').next().unwrap();
        String::from(path.rsplit("::").next().unwrap())
    };
    let mut names: Vec<String> = compared.into_iter().map(last_name).collect();
    names.sort();
    assert_eq!(names, DOCUMENTS);
}

proptest! {
    #[test]
    fn any_text_and_number_is_written_as_by_the_reference(
        text in any::<String>(),
        ascii in "[\\x00-\\x7f]{0,12}",
        signed in any::<i64>(),
        unsigned in any::<u64>(),
        room in 0usize..300,
    ) {
        #[derive(Serialize)]
        struct Document<'a> {
            texts: &'a [&'a str],
            i8: i8,
            i16: i16,
            i32: i32,
            i64: i64,
            u8: u8,
            u16: u16,
            u32: u32,
            u64: u64,
        }
        let document = Document {
            texts: &[&text, &ascii],
            i8: signed as i8,
            i16: signed as i16,
            i32: signed as i32,
            i64: signed,
            u8: unsigned as u8,
            u16: unsigned as u16,
            u32: unsigned as u32,
            u64: unsigned,
        };
        let _ = to_slice(&document, &mut vec![0; room]);
    }
}
