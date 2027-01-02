//! Task 6.1: the per-client WebSocket session (`api::ws`), L1. The session is driven with a
//! virtual clock and hand-made snapshots and events; no socket is involved.
use api::revision::{shedding_digest, solar_digest, RevisionObserver};
use evse_core::constraints::CapState;
use evse_core::shedding::inputs::InputStatus;
use evse_core::shedding::shedder::{InputView, Reason, SheddingState, SheddingStatus};
use evse_core::shedding::{Fallback, Settings};
use evse_core::solar::{self, SolarStatus};
use std::string::{String, ToString};
use std::vec::Vec;

use api::error::ApiError;
use api::render;
use api::render::BufferFull;
use api::state::{
    info_doc, state_doc, AccessPointLink, ControllerVersion, FlashErases, InfoDoc, JoinReason,
    JoinView, LanguageDoc, NetworkView, ScheduleView, SettingsView, Snapshot, StateContext,
    StationLink, VehicleView,
};
use api::ws::{
    client_frame, render_event, Client, ClientAction, Hub, Interface, Session, FRAME_BUF,
    INFO_MIN_INTERVAL_MS, MAX_AP_CLIENTS, MAX_CLIENTS, MAX_CLIENT_FRAME, POLL_PERIOD_MS, QUEUE_LEN,
    SLOT_BYTES, STATE_MAX_INTERVAL_MS, STATE_MIN_INTERVAL_MS,
};
use config::clock::ClockStatus;
use config::{Pages, PinStatus, Warnings};
use evse_core::charger::{
    BoostView, ButtonAction, ChargeStatus, ControllerFault, Event, EventKind, LinkStatus, Mode,
    PauseCause, UserSettings, Value, Warning,
};
use evse_core::charger::{ChargerState, ControllerHealth, TemporarySetting};
use evse_core::charger::{LimitValue, SessionLimit, SessionLimitView, VehicleValue, VehicleWake};
use evse_core::constraints::{CapSource, ControllerTarget, Gate, Gates};
use evse_core::grid::{EffectiveVoltage, VoltageSource};
use evse_core::language::PackCode;
use evse_core::measurement::{Quantity, RangeUnit};
use proptest::prelude::*;
use rapi::link::{CheckState, SafetyCheck};
use rapi::typed::FaultCounters;

use crate::charger_support::ChargerHarness;
use crate::samples::{error_exchange, settings, write, Exchange};
use crate::state::{context, full_state, info, unread_health};

pub(crate) fn snapshot(seq: u32, permitted_ma: u32, now_ms: u64) -> Snapshot {
    // A plausible charging state: the contract samples written from these frames are validated.
    fn at<T>(value: T, now_ms: u64) -> Value<T> {
        Value {
            value,
            observed_at_ms: now_ms,
            stale: false,
        }
    }
    let mut state: ChargerState = full_state();
    state.seq = seq;
    state.link = LinkStatus::Up;
    state.status = ChargeStatus::Charging;
    state.settings = UserSettings {
        mode: Mode::Normal,
        permanent_ma: 16_000,
        temporary: None,
    };
    // `full_state`'s is wider than the contract allows.
    state.shedding = SheddingStatus {
        state: SheddingState::Off,
        power_limit_w: None,
        overrun_signal: false,
    };
    state.settings_rev = 1;
    state.user_limit_ma = 16_000;
    state.permitted_ma = permitted_ma;
    state.binding = CapSource::User;
    state.closed = Gates::NONE;
    state.requested = ControllerTarget::Run { current_a: 16 };
    state.controller_capacity_ma = Some(at(32_000, now_ms));
    state.measured_current_ma = Some(at(15_800, now_ms));
    state.voltage = EffectiveVoltage {
        value_mv: 230_000,
        source: VoltageSource::Nominal,
    };
    state.power_w = Some(at(11_040, now_ms));
    state.vehicle_connected = Some(true);
    state.vehicle_wake = None;
    state.temperature_dc = Some(at(250, now_ms));
    state.resume_at_ms = None;
    state.button_owned = false;
    state.events_dropped = 0;
    state.voltage_check_disabled = false;
    Snapshot {
        state,
        read_at_ms: now_ms,
        installer_max_ma: 32_000,
    }
}

pub(crate) fn event(seq: u32, at_ms: u64) -> Event {
    Event {
        seq,
        at_ms,
        kind: EventKind::Limit {
            permitted_ma: 10_000,
            binding: CapSource::User,
        },
    }
}

type Polled = Result<Option<usize>, BufferFull>;

fn collect(mut poll: impl FnMut(&mut [u8]) -> Polled) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = [0u8; FRAME_BUF];
    while let Some(len) = poll(&mut buf).expect("frame fits") {
        out.push(String::from_utf8(buf[..len].to_vec()).expect("UTF-8"));
        assert!(out.len() < 64, "a poll loop must end");
    }
    out
}

fn is_info(f: &str) -> bool {
    f.starts_with("{\"type\":\"info\"")
}

/// The frames without the `info` messages, which the tests of states and events do not count
/// (`scenario_information_after_connecting` and the tests after it do).
fn without_info(frames: Vec<String>) -> Vec<String> {
    frames.into_iter().filter(|f| !is_info(f)).collect()
}

/// Everything the session has to send at `now_ms`, in order, `info` messages left out.
fn drain(s: &mut Session, now_ms: u64, snap: &Snapshot) -> Vec<String> {
    let ctx = context();
    without_info(collect(|buf| s.poll(now_ms, snap, &ctx, info, buf)))
}

/// The state that a new client is sent.
pub fn first_state(h: &ChargerHarness, ctx: &StateContext) -> String {
    let snap = Snapshot::read(&h.ch, h.now);
    let mut session = Session::new();
    let sent = without_info(collect(|buf| session.poll(h.now, &snap, ctx, info, buf)));
    sent.into_iter().next().expect("a state")
}

/// The same for a client of a hub.
fn drain_client(c: &Client<'_>, now_ms: u64, snap: &Snapshot) -> Vec<String> {
    let ctx = context();
    without_info(collect(|buf| c.poll(now_ms, snap, &ctx, info, buf)))
}

fn event_seq(f: &str) -> u32 {
    let rest = f
        .strip_prefix("{\"type\":\"event\",\"seq\":")
        .unwrap_or_else(|| panic!("not an event: {f}"));
    rest[..rest.find(',').expect("comma")].parse().expect("seq")
}

fn is_state(f: &str) -> bool {
    f.starts_with("{\"type\":\"state\"")
}

fn is_resync(f: &str) -> bool {
    f.starts_with("{\"type\":\"state\",") && f.contains("\"resync\":true")
}

fn ex(body: &str) -> Exchange {
    Exchange {
        status: 200,
        retry_after_s: None,
        body: body.to_string(),
    }
}

#[test]
fn scenario_client_connects() {
    let hub = Hub::new();
    let client = hub.admit(Interface::Station).expect("admitted");
    // 42 events were emitted before this client connected; the state carries the last seq.
    let snap = snapshot(42, 16_000, 5_000);
    let frames = drain_client(&client, 5_000, &snap);
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(
        frames[0]
            .starts_with("{\"type\":\"state\",\"seq\":42,\"resync\":false,\"state\":{\"seq\":42,"),
        "{}",
        frames[0]
    );
    write("WsState", "connect", &ex(&frames[0]));
}

#[test]
fn scenario_reconnect_starts_with_a_new_state_and_no_old_events() {
    let hub = Hub::new();
    let client = hub.admit(Interface::Station).expect("admitted");
    let slot = client.slot();
    drain_client(&client, 100, &snapshot(7, 16_000, 100));
    hub.push_event(event(8, 150));
    hub.push_event(event(9, 150));
    // The connection ends with events still queued; the same slot is taken again.
    drop(client);
    let client = hub.admit(Interface::Station).expect("admitted");
    assert_eq!(client.slot(), slot);
    let frames = drain_client(&client, 200, &snapshot(9, 16_000, 200));
    assert_eq!(frames.len(), 1, "the old queue must not leak: {frames:?}");
    assert!(frames[0].starts_with("{\"type\":\"state\",\"seq\":9,\"resync\":false,"));
    // After a Nova restart the sequence numbers start again, on a new hub.
    let hub = Hub::new();
    let client = hub.admit(Interface::Station).expect("admitted");
    let frames = drain_client(&client, 300, &snapshot(0, 16_000, 300));
    assert_eq!(frames.len(), 1);
    assert!(frames[0].starts_with("{\"type\":\"state\",\"seq\":0,\"resync\":false,"));
}

#[test]
fn scenario_slow_client_gets_a_resync_state_and_others_every_event() {
    let hub = Hub::new();
    let slow = hub.admit(Interface::Station).expect("admitted");
    let fast = hub.admit(Interface::Station).expect("admitted");
    let snap = snapshot(0, 16_000, 0);
    drain_client(&slow, 0, &snap);
    drain_client(&fast, 0, &snap);

    let mut fast_events = Vec::new();
    for seq in 1..=20u32 {
        let now = u64::from(seq) * 10;
        hub.push_event(event(seq, now));
        let snap = snapshot(seq, 16_000, now);
        // Within the minimum interval only events leave: a state would hide a lost event.
        for f in drain_client(&fast, now, &snap) {
            assert!(!is_state(&f), "unexpected state {f}");
            fast_events.push(f);
        }
    }
    assert_eq!(fast_events.len(), 20, "the fast client has every event");
    for (i, f) in fast_events.iter().enumerate() {
        assert_eq!(event_seq(f), i as u32 + 1);
    }

    let snap = snapshot(20, 16_000, 300);
    let frames = drain_client(&slow, 300, &snap);
    assert!(
        is_resync(&frames[0]),
        "first message of the slow client: {}",
        frames[0]
    );
    assert!(frames[0].contains("\"seq\":20,"), "{}", frames[0]);
    // Only events after the clearing may follow the resync state, never older ones.
    assert!(frames.len() <= 1 + QUEUE_LEN, "{frames:?}");
    write("WsState", "resync", &ex(&frames[0]));
}

#[test]
fn the_queue_holds_eight_and_the_ninth_message_overflows() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    drain(&mut s, 0, &snap);
    for seq in 1..=QUEUE_LEN as u32 {
        s.push_event(event(seq, 1));
    }
    let frames = drain(&mut s, 1, &snapshot(8, 16_000, 1));
    assert_eq!(frames.len(), 8);
    assert!(
        frames.iter().all(|f| !is_state(f)),
        "8 events fit without a resync"
    );

    for seq in 9..=17u32 {
        s.push_event(event(seq, 2)); // the ninth of these overflows
    }
    let frames = drain(&mut s, 2, &snapshot(17, 16_000, 2));
    assert!(is_resync(&frames[0]), "{frames:?}");
    assert!(!frames[1..].iter().any(|f| is_state(f)));
}

#[test]
fn a_lagging_fan_out_clears_the_queue_and_resyncs() {
    let mut s = Session::new();
    drain(&mut s, 0, &snapshot(0, 16_000, 0));
    s.push_event(event(1, 1));
    s.push_event(event(2, 1));
    s.lagged();
    let frames = drain(&mut s, 5, &snapshot(2, 16_000, 5));
    assert_eq!(frames.len(), 1, "queued events were dropped: {frames:?}");
    assert!(is_resync(&frames[0]));
}

#[test]
fn scenario_charger_queue_overflow_shows_a_gap_then_a_state_within_1000_ms() {
    let mut s = Session::new();
    drain(&mut s, 0, &snapshot(42, 16_000, 0));
    // Events 44 and 45 were dropped by the charger before the API drained its queue.
    s.push_event(event(43, 100));
    s.push_event(event(46, 100));
    let frames = drain(&mut s, 100, &snapshot(42, 16_000, 100));
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert_eq!(event_seq(&frames[0]), 43);
    assert_eq!(event_seq(&frames[1]), 46);

    // The published snapshot still lags at seq 42 and nothing else changed, so only the gap
    // can make a state due; the minimum interval holds it back until 1000 ms.
    assert!(drain(&mut s, 999, &snapshot(42, 16_000, 999)).is_empty());
    let frames = drain(&mut s, 1000, &snapshot(42, 16_000, 1000));
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(frames[0].starts_with("{\"type\":\"state\",\"seq\":42,\"resync\":false,"));
    // The gap is answered once.
    assert!(drain(&mut s, 2000, &snapshot(42, 16_000, 2000)).is_empty());
}

#[test]
fn scenario_fifth_client() {
    let hub = Hub::new();
    let clients: Vec<Client<'_>> = (0..MAX_CLIENTS)
        .map(|_| hub.admit(Interface::Station).expect("admitted"))
        .collect();
    let snap = snapshot(0, 16_000, 0);
    for c in &clients {
        drain_client(c, 0, &snap);
    }
    let refused = hub
        .admit(Interface::Station)
        .err()
        .expect("a fifth client is refused");
    assert_eq!(refused, ApiError::TooManyClients);
    let e = error_exchange(refused);
    assert_eq!(e.status, 503);
    assert!(e.body.contains("too_many_clients"));
    assert_eq!(hub.clients(), 4);
    assert_eq!(MAX_CLIENTS, 4);

    hub.push_event(event(1, 5));
    for c in &clients {
        let frames = drain_client(c, 5, &snapshot(1, 16_000, 5));
        assert_eq!(frames.len(), 1, "{frames:?}");
        assert_eq!(event_seq(&frames[0]), 1);
    }
}

#[test]
fn scenario_websocket_clients_over_the_access_point_and_a_pause() {
    // The access point keeps a connection for commands: one client through it, the next refused
    // before its upgrade; the station's clients still take the rest of the slots.
    let hub = Hub::new();
    let ap = hub.admit(Interface::AccessPoint).expect("first AP client");
    let refused = hub
        .admit(Interface::AccessPoint)
        .err()
        .expect("a second AP client is refused");
    assert_eq!(refused, ApiError::TooManyClients);
    assert_eq!(error_exchange(refused).status, 503);
    let station: Vec<Client<'_>> = (1..MAX_CLIENTS)
        .map(|_| hub.admit(Interface::Station).expect("station client"))
        .collect();
    assert_eq!(hub.clients(), MAX_CLIENTS);
    assert_eq!(
        hub.admit(Interface::Station).err(),
        Some(ApiError::TooManyClients)
    );

    // A refused AP upgrade took nothing; the AP client leaving frees the AP's place (and a slot).
    drop(ap);
    assert_eq!(hub.clients(), MAX_CLIENTS - 1);
    let again = hub
        .admit(Interface::AccessPoint)
        .expect("the AP's place is free");
    assert_eq!(
        hub.admit(Interface::AccessPoint).err(),
        Some(ApiError::TooManyClients)
    );
    drop(again);
    drop(station);

    // With every slot free, the AP still never takes more than its cap.
    let mut through_ap = Vec::new();
    while let Ok(c) = hub.admit(Interface::AccessPoint) {
        through_ap.push(c);
    }
    assert_eq!(through_ap.len(), MAX_AP_CLIENTS);
}

#[test]
fn a_dropped_client_frees_its_slot_on_every_exit_path() {
    let hub = Hub::new();
    let mut clients: Vec<Client<'_>> = (0..3)
        .map(|_| hub.admit(Interface::Station).expect("admitted"))
        .collect();
    let freed = clients.remove(1).slot();
    assert_eq!(hub.clients(), 2);
    assert_eq!(
        hub.admit(Interface::Station)
            .expect("the freed slot")
            .slot(),
        freed
    );

    // A connection task that ends early (an error, a cancellation) drops its guard.
    let early_exit = |fail: bool| -> Result<(), ()> {
        let _client = hub.admit(Interface::Station).map_err(|_| ())?;
        if fail {
            return Err(());
        }
        Ok(())
    };
    for i in 0..100 {
        let _ = early_exit(i % 2 == 0);
    }
    assert_eq!(hub.clients(), 2);
    drop(clients);
    assert_eq!(hub.clients(), 0);
    let all: Vec<Client<'_>> = (0..3)
        .map(|_| hub.admit(Interface::Station).expect("admitted"))
        .collect();
    assert_eq!(all.len(), 3);
}

#[test]
fn events_after_a_resync_follow_it_in_increasing_seq() {
    let mut s = Session::new();
    drain(&mut s, 0, &snapshot(0, 16_000, 0));
    for seq in 1..=9u32 {
        s.push_event(event(seq, 1)); // the ninth overflows and is covered by the resync
    }
    for seq in 10..=12u32 {
        s.push_event(event(seq, 2));
    }
    let frames = drain(&mut s, 3, &snapshot(12, 16_000, 3));
    assert_eq!(frames.len(), 4, "{frames:?}");
    assert!(is_resync(&frames[0]));
    let seqs: Vec<u32> = frames[1..].iter().map(|f| event_seq(f)).collect();
    assert_eq!(seqs, [10, 11, 12]);
}

#[test]
fn an_event_that_does_not_fit_the_buffer_is_not_lost_silently() {
    let mut s = Session::new();
    drain(&mut s, 0, &snapshot(0, 16_000, 0));
    s.push_event(event(1, 1));
    let ctx = context();
    let mut tiny = [0u8; 8];
    assert_eq!(
        s.poll(1, &snapshot(1, 16_000, 1), &ctx, info, &mut tiny),
        Err(BufferFull)
    );
    let frames = drain(&mut s, 2, &snapshot(1, 16_000, 2));
    assert!(
        is_resync(&frames[0]),
        "the client resyncs instead: {frames:?}"
    );
}

#[test]
fn scenario_client_frames_over_125_bytes_close() {
    assert_eq!(client_frame(0), ClientAction::Ignore);
    assert_eq!(client_frame(MAX_CLIENT_FRAME), ClientAction::Ignore);
    assert_eq!(client_frame(MAX_CLIENT_FRAME + 1), ClientAction::Close);
    assert_eq!(client_frame(usize::MAX), ClientAction::Close);
    assert_eq!(api::ws::CLOSE_TOO_BIG, 1009);
}

#[test]
fn a_changing_state_is_sent_at_most_once_per_1000_ms() {
    let mut s = Session::new();
    let mut sent_at = Vec::new();
    for t in (0..=5_000u64).step_by(100) {
        // The permitted current changes at every poll.
        let snap = snapshot(0, 6_000 + t as u32, t);
        for f in drain(&mut s, t, &snap) {
            assert!(is_state(&f));
            sent_at.push(t);
        }
    }
    assert_eq!(sent_at, [0, 1000, 2000, 3000, 4000, 5000]);
}

#[test]
fn scenario_idle_charger() {
    // Nothing changes for 20 s: every client still gets at least 4 states (`m1-web-ui` A7).
    let mut s = Session::new();
    let mut sent_at = Vec::new();
    for t in (0..=20_000u64).step_by(500) {
        // Core 1 keeps publishing; the state is the same, only the readings are re-read.
        let snap = snapshot(0, 16_000, t);
        if !drain(&mut s, t, &snap).is_empty() {
            sent_at.push(t);
        }
    }
    assert_eq!(sent_at, [0, 5_000, 10_000, 15_000, 20_000]);
    assert!(sent_at.len() >= 4);
    assert_eq!(STATE_MAX_INTERVAL_MS, 5_000);
}

#[test]
fn a_stalled_core_shows_as_unknown_over_the_stream_like_over_get() {
    let mut s = Session::new();
    let read_at = 10_000;
    let snap = snapshot(3, 16_000, read_at);
    let first = drain(&mut s, read_at, &snap);
    assert!(
        first[0].contains("\"status\":{\"kind\":\"charging\""),
        "{}",
        first[0]
    );
    // Core 1 stops publishing and emits no events. The glue still polls on its own tick with
    // the frozen snapshot, and the stream turns to unknown by read_at + 1000 + 1000 + tick.
    let mut shown_at = None;
    let mut last = Vec::new();
    for now in (read_at + POLL_PERIOD_MS..=read_at + 5_000).step_by(POLL_PERIOD_MS as usize) {
        let frames = drain(&mut s, now, &snap);
        if !frames.is_empty() {
            shown_at = Some(now);
            last = frames;
            break;
        }
    }
    let shown_at = shown_at.expect("the stalled core is shown");
    assert!(shown_at <= read_at + 1000 + STATE_MIN_INTERVAL_MS + POLL_PERIOD_MS);
    assert_eq!(shown_at, 11_500);
    assert_eq!(last.len(), 1, "{last:?}");
    assert!(
        last[0].contains("\"status\":{\"kind\":\"unknown\""),
        "{}",
        last[0]
    );
    assert!(last[0].contains("\"stale\":true"));

    // The frame embeds exactly what GET renders at that serve time.
    let mut buf = [0u8; render::STATE_BUF];
    let get = render::json(200, &state_doc(&snap, shown_at, &context()), &mut buf).expect("fits");
    let get = std::str::from_utf8(&buf[..get.len]).expect("UTF-8");
    assert!(
        last[0].ends_with(&std::format!("\"state\":{get}}}")),
        "{}",
        last[0]
    );
}

#[test]
fn the_worst_case_state_frame_fits_the_frame_buffer() {
    let snap = Snapshot {
        state: full_state(),
        read_at_ms: u64::MAX,
        installer_max_ma: u32::MAX,
    };
    let ctx = StateContext {
        clock: ClockStatus::Synced {
            last_sync_age_s: u32::MAX,
        },
        clock_jumped: true,
        storage_read_only: true,
        last_update_failed: false,
        safety_check_disabled: true,
        pin_status: PinStatus::RecoveryRequired,
        commissioned: true,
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
        shedding: crate::state::widest_shedding(),
        solar_rev: u32::MAX,
        solar: crate::state::widest_solar(),
        session_limit: Some(crate::state::widest_session_limit()),
        schedule_enabled: false,
        schedule_rev: u32::MAX,
        schedule: crate::state::widest_schedule(),
        vehicle: crate::state::widest_vehicle(u64::MAX),
        energy: api::state::EnergyView {
            session_wh: u64::MAX,
            session_charge_time_s: u32::MAX,
            session_open: false,
            total_wh: u64::MAX,
        },
        rfid: api::state::RfidView {
            access: evse_core::charger::RfidAccess::SettingsError,
            remote_start: false,
            unknown_badge_at_ms: None,
        },
    };
    let mut s = Session::new();
    let mut buf = [0u8; FRAME_BUF];
    let len = s
        .poll(u64::MAX, &snap, &ctx, info, &mut buf)
        .expect("fits")
        .expect("a state");
    assert!(len <= FRAME_BUF);
    // `m5-round-figures` D5: 3,436 B of state and its envelope.
    assert_eq!((render::STATE_BUF, FRAME_BUF), (3436, 3516));
}

fn all_event_kinds() -> Vec<(&'static str, EventKind)> {
    let [gates, _] = crate::widest_gate_sets();
    let mut one = Gates::NONE;
    one.insert(Gate::ModeOff);
    vec![
        (
            "status",
            EventKind::Status(ChargeStatus::Paused {
                cause: PauseCause::UserPause,
            }),
        ),
        (
            "limit",
            EventKind::Limit {
                permitted_ma: u32::MAX,
                binding: CapSource::Installer,
            },
        ),
        ("gates", EventKind::Gates(gates)),
        (
            "settings",
            EventKind::Settings(UserSettings {
                mode: Mode::Off,
                permanent_ma: 80_000,
                temporary: Some(TemporarySetting {
                    limit_ma: 80_000,
                    set_at_unix_s: u64::MAX,
                    until_unix_s: u64::MAX,
                }),
            }),
        ),
        (
            "settings_plain",
            EventKind::Settings(UserSettings {
                mode: Mode::Normal,
                permanent_ma: 6_000,
                temporary: None,
            }),
        ),
        ("link", EventKind::Link(LinkStatus::Unsupported)),
        (
            "controller_rebooted",
            EventKind::ControllerRebooted { lost_notice: true },
        ),
        (
            "heartbeat_missed",
            EventKind::HeartbeatMissed { while_away: true },
        ),
        (
            "controller_fault_post",
            EventKind::ControllerFault(ControllerFault::PostFailed { postcode: 255 }),
        ),
        (
            "controller_fault_state",
            EventKind::ControllerFault(ControllerFault::State { state: 4 }),
        ),
        (
            "button_refused",
            EventKind::Button {
                long_press: true,
                action: ButtonAction::ResumeRefused(gates),
            },
        ),
        (
            "button_paused",
            EventKind::Button {
                long_press: false,
                action: ButtonAction::Paused,
            },
        ),
        (
            "button_too_soon",
            EventKind::Button {
                long_press: false,
                action: ButtonAction::ResumeRefusedTooSoon,
            },
        ),
        (
            "button_held",
            EventKind::Button {
                long_press: false,
                action: ButtonAction::ResumeHeld,
            },
        ),
        (
            "button_cancelled",
            EventKind::Button {
                long_press: false,
                action: ButtonAction::ResumeCancelled,
            },
        ),
        (
            "warning_check",
            EventKind::Warning(Warning::SafetyCheckDisabled(SafetyCheck::GfiSelfTest)),
        ),
        ("warning_plain", EventKind::Warning(Warning::TargetStale)),
        (
            "fault_status",
            EventKind::Status(ChargeStatus::Fault { state: 5 }),
        ),
        (
            "button_one_gate",
            EventKind::Button {
                long_press: false,
                action: ButtonAction::ResumeRefused(one),
            },
        ),
    ]
}

#[test]
fn every_event_kind_renders_within_320_bytes_and_is_written_as_a_contract_sample() {
    for (case, kind) in all_event_kinds() {
        let ev = Event {
            seq: u32::MAX,
            at_ms: 0,
            kind,
        };
        let mut buf = [0u8; 384];
        let len = render_event(&ev, u64::MAX, &mut buf).expect("fits");
        assert!(len <= 320, "{case}: {len} bytes");
        let body = std::str::from_utf8(&buf[..len]).expect("UTF-8");
        write("WsEvent", case, &ex(body));
    }
    // The other set of gates that can be closed together, with the wait for a start.
    let [_, waiting] = crate::widest_gate_sets();
    for kind in [
        EventKind::Gates(waiting),
        EventKind::Button {
            long_press: true,
            action: ButtonAction::ResumeRefused(waiting),
        },
    ] {
        let ev = Event {
            seq: u32::MAX,
            at_ms: 0,
            kind,
        };
        let len = render_event(&ev, u64::MAX, &mut [0u8; 384]).expect("fits");
        assert!(len <= 320, "{len} bytes");
    }
}

#[test]
fn scenario_cap_between_two_amperes() {
    let ev = Event {
        seq: 1,
        at_ms: 0,
        kind: EventKind::Limit {
            permitted_ma: 19_921,
            binding: CapSource::LoadShedding,
        },
    };
    let mut buf = [0u8; 384];
    let len = render_event(&ev, 0, &mut buf).expect("fits");
    let body = std::str::from_utf8(&buf[..len]).expect("UTF-8");
    assert!(body.contains(r#""permitted_ma":19000"#), "{body}");
}

#[derive(Debug, Clone)]
enum Op {
    Event,
    Skip,
    Lag,
    Advance(u64),
    Change,
    Drain,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => Just(Op::Event),
        1 => Just(Op::Skip),
        1 => Just(Op::Lag),
        4 => (1u64..2_000).prop_map(Op::Advance),
        3 => Just(Op::Change),
        3 => Just(Op::Drain),
    ]
}

proptest! {
    /// Over any interleaving (the queue is drained only on `Drain`, so it does overflow):
    /// every frame fits; an overflow or lag is followed by a resync state before any event,
    /// and no event older than the clearing is delivered; events arrive in increasing seq;
    /// plain states are at least 1000 ms apart; and when polled, a state has gone out within
    /// 30 s, and within 1000 ms of any change.
    #[test]
    fn session_invariants(ops in proptest::collection::vec(op(), 0..300)) {
        let mut s = Session::new();
        let (mut now, mut seq, mut ma) = (0u64, 0u32, 6_000u32);
        let mut expect_resync = false;
        let mut queued = 0usize;
        // Events at or below this seq must not be delivered (cleared or already sent).
        let mut floor = 0u32;
        // The last state sent: when, and what it showed.
        let mut sent: Option<(u64, u32, u32)> = None;
        for op in ops {
            match op {
                Op::Event => {
                    seq += 1;
                    s.push_event(event(seq, now));
                    queued += 1;
                    if queued > QUEUE_LEN {
                        queued = 0;
                        expect_resync = true;
                        floor = seq;
                    }
                }
                Op::Skip => seq += 1,
                Op::Lag => {
                    s.lagged();
                    queued = 0;
                    expect_resync = true;
                    floor = seq;
                }
                Op::Advance(ms) => now += ms,
                Op::Change => ma += 1,
                Op::Drain => {
                    let frames = drain(&mut s, now, &snapshot(seq, ma, now));
                    if expect_resync || sent.is_none() {
                        prop_assert!(!frames.is_empty() && is_state(&frames[0]), "{:?}", frames);
                        prop_assert_eq!(is_resync(&frames[0]), expect_resync);
                    }
                    for f in &frames {
                        if is_state(f) {
                            if !is_resync(f) {
                                if let Some((at, _, _)) = sent {
                                    prop_assert!(now - at >= STATE_MIN_INTERVAL_MS, "{} then {}", at, now);
                                }
                            }
                            sent = Some((now, ma, seq));
                            expect_resync = false;
                        } else {
                            let e = event_seq(f);
                            prop_assert!(e > floor, "event {} after floor {}", e, floor);
                            floor = e;
                        }
                    }
                    queued = 0;
                    if let Some((at, shown_ma, shown_seq)) = sent {
                        prop_assert!(now - at < STATE_MAX_INTERVAL_MS);
                        if shown_ma != ma || shown_seq != seq {
                            prop_assert!(now - at < STATE_MIN_INTERVAL_MS, "a change waited since {}", at);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn scenario_vehicle_wake_changes_reach_the_stream() {
    let mut session = Session::new();
    let mut snap = snapshot(1, 16_000, 0);
    snap.state.vehicle_connected = None;
    for (i, (wake, value)) in [
        (None, "null"),
        (Some(VehicleWake::Waking), r#""waking""#),
        (Some(VehicleWake::NoAnswer), r#""no_answer""#),
        (Some(VehicleWake::Short), r#""short""#),
    ]
    .into_iter()
    .enumerate()
    {
        snap.state.vehicle_wake = wake;
        snap.read_at_ms = i as u64 * STATE_MIN_INTERVAL_MS;
        let frames = drain(&mut session, snap.read_at_ms, &snap);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].contains(&format!(r#""vehicle_wake":{value}"#)));
        assert!(frames[0].contains(r#""vehicle_connected":null"#));
    }
}

#[test]
fn nova_stalled_shows_on_the_stream_like_over_get() {
    // F45, F-I5 on the stream: the frame embeds the same document as `GET /state`.
    let mut s = Session::new();
    let snap = snapshot(3, 16_000, 10_000);
    let first = drain(&mut s, 10_000, &snap);
    assert!(
        first[0].contains(r#""vehicle_connected":true"#),
        "{}",
        first[0]
    );
    let later = drain(&mut s, 11_500, &snap);
    assert_eq!(later.len(), 1, "{later:?}");
    assert!(
        later[0].contains(r#""vehicle_connected":null"#),
        "{}",
        later[0]
    );
    assert!(
        later[0].contains(r#""power_w":{"value":11040,"age_ms":1500,"stale":true}"#),
        "{}",
        later[0]
    );
}

#[test]
fn only_values_of_the_new_fields_make_a_state_due_not_their_observation_times() {
    let mut s = Session::new();
    drain(&mut s, 0, &snapshot(0, 16_000, 0));
    // The same values read again later: the observation times move, nothing is shown to change.
    let mut again = snapshot(0, 16_000, 2_500);
    again.state.power_w.as_mut().unwrap().observed_at_ms = 2_400;
    assert!(drain(&mut s, 2_500, &again).is_empty());
    // A new value is a change, within the minimum interval after the previous state.
    let mut changed = again;
    changed.state.power_w.as_mut().unwrap().value += 1;
    let frames = drain(&mut s, 3_000, &changed);
    assert_eq!(frames.len(), 1, "{frames:?}");
    // Vehicle presence and the caps are shown values too.
    let mut gone = changed;
    gone.state.vehicle_connected = Some(false);
    assert_eq!(drain(&mut s, 4_100, &gone).len(), 1);
    let mut capped = gone;
    capped.state.caps[1].state = CapState::Fresh { value_ma: 13_000 };
    assert_eq!(drain(&mut s, 5_200, &capped).len(), 1);
}

#[test]
fn a_change_of_either_installer_revision_is_a_state_change() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    drain(&mut s, 0, &snap);
    let mut ctx = context();
    ctx.limits_rev = 1;
    let frames = without_info(collect(|buf| s.poll(1_500, &snap, &ctx, info, buf)));
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(
        frames[0].contains(r#""limits_rev":1,"system_rev":0"#),
        "{}",
        frames[0]
    );
    ctx.system_rev = 7;
    let frames = without_info(collect(|buf| s.poll(3_000, &snap, &ctx, info, buf)));
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(
        frames[0].contains(r#""limits_rev":1,"system_rev":7"#),
        "{}",
        frames[0]
    );
}

#[test]
fn scenario_shedding_stored_by_another_client() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let mut observer = RevisionObserver::new();
    let mut settings = Settings::DISABLED;
    let base = shedding_digest(&settings);
    let changes: [fn(&mut Settings); 6] = [
        |s| s.enabled = true,
        |s| s.power_limit_w = 9_000,
        |s| s.current_limit_ma = 32_000,
        |s| s.refresh_delay_s += 1,
        |s| s.fallback = Fallback::Min,
        |s| s.rise_filter_s += 1,
    ];
    assert_ne!(Fallback::Min, settings.fallback);
    for (field, change) in changes.into_iter().enumerate() {
        let mut one = settings;
        change(&mut one);
        assert_ne!(shedding_digest(&one), base, "field {field}");
    }
    let mut ctx = context();
    ctx.shedding_rev = observer.observe(shedding_digest(&settings));
    without_info(collect(|buf| s.poll(0, &snap, &ctx, info, buf)));
    settings.enabled = true;
    settings.power_limit_w = 9_000;
    ctx.shedding_rev = observer.observe(shedding_digest(&settings));
    let frames = without_info(collect(|buf| s.poll(1_000, &snap, &ctx, info, buf)));
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(frames[0].contains(r#""shedding_rev":1"#), "{}", frames[0]);
}

#[test]
fn a_new_meter_message_sends_nothing_a_status_value_reason_or_cap_change_does() {
    let mut s = Session::new();
    let mut snap = snapshot(0, 16_000, 0);
    snap.state.shedding = SheddingStatus {
        state: SheddingState::Active,
        power_limit_w: Some(9_000),
        overrun_signal: false,
    };
    let input = |status, value, at_ms| {
        Some(InputView {
            status,
            reading: Some((value, at_ms)),
            retained: false,
        })
    };
    let mut ctx = context();
    ctx.shedding.0[0] = input(InputStatus::Live, 3_000_000, 0);
    let mut sent = |now_ms, snap: &Snapshot, ctx: &StateContext| {
        let mut snap = *snap;
        snap.read_at_ms = now_ms;
        without_info(collect(|buf| s.poll(now_ms, &snap, ctx, info, buf))).len()
    };
    assert_eq!(sent(0, &snap, &ctx), 1);
    ctx.shedding.0[0] = input(InputStatus::Live, 3_000_000, 1_000);
    assert_eq!(
        sent(1_100, &snap, &ctx),
        0,
        "a receive time is not a change"
    );
    ctx.shedding.0[0] = input(InputStatus::Live, 3_100_000, 1_000);
    assert_eq!(sent(2_200, &snap, &ctx), 1, "value");
    ctx.shedding.0[0] = input(InputStatus::Stale, 3_100_000, 1_000);
    assert_eq!(sent(3_300, &snap, &ctx), 1, "status");
    snap.state.shedding.state = SheddingState::Fallback {
        kind: Fallback::Min,
        reason: Reason::InputStale,
    };
    assert_eq!(sent(4_400, &snap, &ctx), 1, "state");
    snap.state.shedding.state = SheddingState::Fallback {
        kind: Fallback::Min,
        reason: Reason::InputError,
    };
    assert_eq!(sent(5_500, &snap, &ctx), 1, "reason");
    snap.state.caps[5].state = CapState::Stale { value_ma: 6_000 };
    assert_eq!(sent(6_600, &snap, &ctx), 1, "cap");
    let mut now_ms = 6_600;
    for i in 0..ctx.shedding.0.len() {
        let mut view = InputView {
            status: InputStatus::Live,
            reading: Some((3_000, 1_000)),
            retained: false,
        };
        type Step = (&'static str, fn(&mut InputView));
        let steps: [Step; 4] = [
            ("needed", |_| {}),
            ("retained", |v| v.retained = true),
            ("value", |v| v.reading = Some((3_100, 1_000))),
            ("status", |v| v.status = InputStatus::Stale),
        ];
        for (what, step) in steps {
            // Input 0 is already needed: its first step is a change of value.
            step(&mut view);
            ctx.shedding.0[i] = Some(view);
            now_ms += 1_100;
            assert_eq!(sent(now_ms, &snap, &ctx), 1, "input {i} {what}");
        }
    }
}

/// Names of the fields of the installer documents (`installer/limits`, `installer/system`,
/// `installer/energy`) that must never reach the open stream (I14). `energy.total_wh` of the
/// state is not one: the state carries the meter, not the controller's total or the import.
const INSTALLER_FIELDS: [&str; 29] = [
    "max_current_ma",
    "phases",
    "phases_defaulted",
    "saved",
    "apply_pending",
    "nominal_voltage_mv",
    "extra_host_names",
    "wifi_psk_set",
    "sntp_server",
    "controller_total_wh",
    "import_wh",
    "import_allowed",
    "password_set",
    "base_topic",
    "grid_power_topic",
    "dropped",
    "current_limit_ma",
    "refresh_delay_s",
    "rise_filter_s",
    "accepted_grid_power_w",
    "hold_s",
    "brightness_pct",
    "rest_brightness_pct",
    "rest_delay_s",
    "display_text",
    "off_at_rest",
    "wake_vehicle",
    "short_charge",
    "manual_start\":",
];

#[test]
fn scenario_installer_data_stays_off_the_stream() {
    // Every kind of stream message, with every installer-controlled value at its widest: the
    // revisions, the installer maximum and the host name.
    let mut ctx = context();
    ctx.limits_rev = u32::MAX;
    ctx.system_rev = u32::MAX;
    ctx.shedding_rev = u32::MAX;
    ctx.shedding = crate::state::widest_shedding();
    ctx.solar_rev = u32::MAX;
    ctx.solar = crate::state::widest_solar();
    ctx.energy = api::state::EnergyView {
        session_wh: u64::MAX,
        session_charge_time_s: u32::MAX,
        session_open: true,
        total_wh: u64::MAX,
    };
    // Every warning set, so the frame is at its widest (`saved` is a substring of two names).
    ctx.warnings = Warnings {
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
    };
    let snap = Snapshot {
        state: full_state(),
        read_at_ms: u64::MAX,
        installer_max_ma: u32::MAX,
    };
    let mut s = Session::new();
    let mut buf = [0u8; FRAME_BUF];
    let len = s
        .poll(u64::MAX, &snap, &ctx, info, &mut buf)
        .expect("fits")
        .expect("a state");
    let mut frames = Vec::from([String::from_utf8(buf[..len].to_vec()).expect("UTF-8")]);
    // The `info` message, with the host name and the stored station SSID at their widest.
    let (host, ssid) = ("h".repeat(32), "s".repeat(32));
    let info = || {
        info_doc(
            "0.1.0",
            "build",
            [0xff; 6],
            settings(&host),
            FlashErases::default(),
            None,
            NetworkView {
                join: None,
                station: Some(StationLink {
                    ssid: &ssid,
                    ipv4: [10, 0, 0, 1],
                    rssi_dbm: -40,
                }),
                access_point: None,
            },
        )
    };
    let len = s
        .poll(u64::MAX, &snap, &ctx, info, &mut buf)
        .expect("fits")
        .expect("an info");
    frames.push(String::from_utf8(buf[..len].to_vec()).expect("UTF-8"));
    assert!(frames[1].starts_with(r#"{"type":"info""#));
    for (_, kind) in all_event_kinds() {
        let ev = Event {
            seq: 1,
            at_ms: 0,
            kind,
        };
        let len = render_event(&ev, u64::MAX, &mut buf).expect("fits");
        frames.push(String::from_utf8(buf[..len].to_vec()).expect("UTF-8"));
    }
    assert!(frames.len() > 10);
    for frame in &frames {
        for field in INSTALLER_FIELDS {
            // A JSON key, not a substring: warning names such as `settings_not_saved` contain
            // field names.
            let key = format!("\"{field}\":");
            // `info` keeps its own phase count, without `phases_defaulted`.
            let own = field == "phases" && frame.starts_with(r#"{"type":"info""#);
            assert!(own || !frame.contains(&key), "{field} in {frame}");
        }
    }
}

/// Every count at its widest and every check `false`.
fn widest_health() -> ControllerHealth {
    ControllerHealth {
        checks: SafetyCheck::ALL.map(|check| (check, CheckState::Off)),
        fault_counters: Some(FaultCounters {
            gfi_trips: u32::MAX,
            no_ground_trips: u32::MAX,
            stuck_relay_trips: u32::MAX,
        }),
    }
}

fn info_with(rssi_dbm: i8) -> InfoDoc<'static> {
    info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        settings("nova-a1b2c3"),
        FlashErases::default(),
        None,
        NetworkView {
            join: None,
            station: Some(StationLink {
                ssid: "home",
                ipv4: [192, 168, 1, 42],
                rssi_dbm,
            }),
            access_point: None,
        },
    )
}

/// Every frame the session has at `now_ms`, `info` included.
fn drain_all(
    s: &mut Session,
    now_ms: u64,
    snap: &Snapshot,
    info: impl Fn() -> InfoDoc<'static>,
) -> Vec<String> {
    let ctx = context();
    collect(|buf| s.poll(now_ms, snap, &ctx, &info, buf))
}

#[test]
fn scenario_information_after_connecting() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let frames = drain_all(&mut s, 0, &snap, || info_with(-61));
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert!(is_state(&frames[0]), "{}", frames[0]);
    assert!(
        frames[1].starts_with(r#"{"type":"info","info":{"api_version":"1.1","#),
        "{}",
        frames[1]
    );
    assert!(frames[1].contains(r#""rssi_dbm":-61"#), "{}", frames[1]);
    write("WsInfo", "connect", &ex(&frames[1]));
}

#[test]
fn the_first_info_follows_a_resync_state_only_once() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    assert_eq!(drain_all(&mut s, 0, &snap, || info_with(-61)).len(), 2);
    s.lagged();
    let frames = drain_all(&mut s, 100, &snap, || info_with(-61));
    assert_eq!(
        frames.len(),
        1,
        "a resync is a state, not a new info: {frames:?}"
    );
    assert!(is_resync(&frames[0]));
}

#[test]
fn scenario_station_signal_changes() {
    // F-I9: the RSSI changes every second for 20 s.
    let mut s = Session::new();
    let mut infos: Vec<(u64, String)> = Vec::new();
    for t in (0..=20_000u64).step_by(500) {
        let rssi = -90 + (t / 1000) as i8;
        let snap = snapshot(0, 16_000, t);
        for f in drain_all(&mut s, t, &snap, || info_with(rssi)) {
            if is_info(&f) {
                infos.push((t, f));
            }
        }
    }
    let times: Vec<u64> = infos.iter().map(|(t, _)| *t).collect();
    assert_eq!(times, [0, 5_000, 10_000, 15_000, 20_000]);
    assert!(times
        .windows(2)
        .all(|w| w[1] - w[0] >= INFO_MIN_INTERVAL_MS));
    // The last one holds a value read at most 5 s before it was sent.
    let last = &infos.last().expect("an info").1;
    assert!(last.contains(r#""rssi_dbm":-70"#), "{last}");
}

/// m3-settings-by-subject, scenario "Page opened by another client"; the same for the phase count.
#[test]
fn scenario_page_opened_by_another_client() {
    let info = |open_pages, phases| {
        let settings = SettingsView {
            open_pages,
            phases,
            ..settings("nova-a1b2c3")
        };
        let network = NetworkView::default();
        info_doc(
            "0.1.0",
            "build",
            [1; 6],
            settings,
            FlashErases::default(),
            None,
            network,
        )
    };
    let mut s = Session::new();
    drain_all(&mut s, 0, &snapshot(0, 16_000, 0), || {
        info(Pages::DEFAULT, None)
    });
    let opened = Pages::DEFAULT.with(Pages::SOLAR);
    for (at_ms, phases, shown) in [
        (
            5_000,
            None,
            r#""open_pages":["schedule","solar"],"phases":null"#,
        ),
        (
            10_000,
            Some(3),
            r#""open_pages":["schedule","solar"],"phases":3"#,
        ),
    ] {
        let snap = snapshot(0, 16_000, at_ms);
        let frames = drain_all(&mut s, at_ms, &snap, || info(opened, phases));
        let infos: Vec<_> = frames.iter().filter(|f| is_info(f)).collect();
        assert_eq!(infos.len(), 1, "{frames:?}");
        assert!(infos[0].contains(shown), "{}", infos[0]);
    }
}

#[test]
fn the_info_document_is_built_only_when_the_session_renders_it() {
    use std::cell::Cell;
    let built = Cell::new(0u32);
    let info = || {
        built.set(built.get() + 1);
        info_with(-61)
    };
    let mut s = Session::new();
    let ctx = context();
    // Polled twice a second for a minute: built for the first `info` and then once per 5 s.
    for t in (0..=60_000u64).step_by(500) {
        collect(|buf| s.poll(t, &snapshot(0, 16_000, t), &ctx, info, buf));
    }
    assert_eq!(built.get(), 1 + 60_000 / INFO_MIN_INTERVAL_MS as u32);
}

#[test]
fn a_first_info_that_does_not_fit_is_skipped_not_retried_forever() {
    let mut s = Session::new();
    let ctx = context();
    let mut buf = [0u8; FRAME_BUF];
    s.poll(
        0,
        &snapshot(0, 16_000, 0),
        &ctx,
        || info_with(-61),
        &mut buf,
    )
    .expect("fits")
    .expect("a state");
    let mut tiny = [0u8; 16];
    assert_eq!(
        s.poll(
            0,
            &snapshot(0, 16_000, 0),
            &ctx,
            || info_with(-61),
            &mut tiny
        ),
        Err(BufferFull)
    );
    // The next poll is not an error again: the info is checked again one interval later.
    assert_eq!(
        s.poll(
            1,
            &snapshot(0, 16_000, 1),
            &ctx,
            || info_with(-61),
            &mut buf
        ),
        Ok(None)
    );
    // One interval later the info is rendered again and, being unsent, goes out.
    let at = INFO_MIN_INTERVAL_MS;
    let frames = drain_all(&mut s, at, &snapshot(0, 16_000, at), || info_with(-61));
    assert!(frames.iter().any(|f| is_info(f)), "{frames:?}");
}

#[test]
fn an_info_that_did_not_change_is_not_sent_again() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let info = || info_with(-61);
    drain_all(&mut s, 0, &snap, info);
    let mut infos = 0;
    for t in (500..=60_000u64).step_by(500) {
        infos += drain_all(&mut s, t, &snapshot(0, 16_000, t), info)
            .iter()
            .filter(|f| is_info(f))
            .count();
    }
    assert_eq!(infos, 0);
}

#[test]
fn the_poll_order_puts_the_state_before_the_info() {
    // D16: first state, first info, queued events, due state, due info.
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let frames = drain_all(&mut s, 0, &snap, || info_with(-61));
    assert!(is_state(&frames[0]) && is_info(&frames[1]));
    // An event queued while the first info was still pending goes after it, before a state.
    let mut s = Session::new();
    s.push_event(event(1, 0));
    let first = collect(|buf| s.poll(0, &snap, &context(), || info_with(-61), buf));
    assert!(is_state(&first[0]) && is_info(&first[1]) && first[2].contains("\"type\":\"event\""));
    // At 5000 ms a state (keepalive) and a changed info are both due: state first.
    let frames = drain_all(&mut s, 5_000, &snapshot(0, 16_000, 5_000), || {
        info_with(-70)
    });
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert!(is_state(&frames[0]) && is_info(&frames[1]), "{frames:?}");
}

#[test]
fn the_worst_case_info_frame_fits_the_frame_buffer() {
    // A 32-byte SSID of quotes (64 B escaped) on both interfaces, the longest strings elsewhere.
    let quotes = "\"".repeat(32);
    let ctrl = "\u{1}".repeat(24);
    let (version, build, host) = ("v".repeat(32), "b".repeat(48), "h".repeat(32));
    let languages = PackCode::ALL.map(|pack| LanguageDoc {
        code: pack.code(),
        version: &build,
    });
    let info = || {
        info_doc(
            &version,
            &build,
            [0xff; 6],
            SettingsView {
                open_pages: Pages::ALL,
                phases: Some(3),
                ..settings(&host)
            },
            FlashErases {
                nvs: u32::MAX,
                otadata: u32::MAX,
                app: u32::MAX,
                other: u32::MAX,
            },
            Some(ControllerVersion {
                firmware: &ctrl,
                rapi: &ctrl[..16],
                health: widest_health(),
            }),
            NetworkView {
                join: Some(JoinView::Failed {
                    join: u32::MAX,
                    reason: JoinReason::WrongPassword,
                }),
                station: Some(StationLink {
                    ssid: &quotes,
                    ipv4: [255, 255, 255, 255],
                    rssi_dbm: i8::MIN,
                }),
                access_point: Some(AccessPointLink {
                    ssid: &quotes,
                    clients: u8::MAX,
                }),
            },
        )
        .with_languages(Some(&languages))
    };
    let mut s = Session::new();
    let mut buf = [0u8; FRAME_BUF];
    s.poll(0, &snapshot(0, 16_000, 0), &context(), info, &mut buf)
        .expect("state")
        .expect("a state");
    let len = s
        .poll(0, &snapshot(0, 16_000, 0), &context(), info, &mut buf)
        .expect("fits")
        .expect("an info");
    // Control characters are `\u0001` (6 B) in the controller strings: far inside the buffer. The worst join outcome (number 4294967295,
    // `wrong_password`) adds 70 B: 844 B before `m1-setup-network` 1.6, 914 B with it, 1,166 B with
    // the controller health (`m3-controller-health`), 1,284 B with every open page and the phases,
    // 2,133 B with every language (`m6-language-packs` D2).
    assert!(len <= 2150, "{len} bytes");
    assert!(len <= FRAME_BUF);
    println!("worst info frame: {len} bytes");
}

#[test]
fn scenario_station_connected_access_point_down() {
    let info = info_with(-61);
    let mut buf = [0u8; render::STATE_BUF];
    let reply = render::json(200, &info, &mut buf).expect("fits");
    let body = std::str::from_utf8(&buf[..reply.len]).expect("UTF-8");
    assert!(
        body.contains(
            r#""network":{"station":{"ssid":"home","ipv4":"192.168.1.42","rssi_dbm":-61},"access_point":null,"join":null}"#
        ),
        "{body}"
    );
    assert!(
        body.contains(r#""controller":null"#),
        "before a version reading: {body}"
    );
    write("Info", "station_connected", &ex(body));
}

#[test]
fn no_info_document_holds_a_stored_password() {
    // Neither the station's nor the access point's password has a place in the document: the
    // views carry an SSID, an address, a signal and a client count only.
    const STATION_PSK: &str = "correct-horse-battery";
    const AP_PSK: &str = "nova-ap-secret-1";
    let _stored = (STATION_PSK, AP_PSK);
    let info = info_doc(
        "0.1.0",
        "build",
        [1; 6],
        settings("nova-010101"),
        FlashErases::default(),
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
            access_point: Some(AccessPointLink {
                ssid: "nova-010101",
                clients: 2,
            }),
        },
    );
    let mut buf = [0u8; FRAME_BUF];
    let reply = render::json(200, &info, &mut buf).expect("fits");
    let body = std::str::from_utf8(&buf[..reply.len]).expect("UTF-8");
    for secret in [STATION_PSK, AP_PSK, "psk", "password"] {
        assert!(!body.contains(secret), "{secret} in {body}");
    }
}

#[test]
fn a_hub_slot_stays_within_its_budget() {
    // F41: the hub's slot array is one heap box of `MAX_CLIENTS` slots, allocated at boot. The
    // bound keeps the fourth slot's cost visible (design D19: expected under 1 KB).
    let bytes = std::hint::black_box(SLOT_BYTES);
    println!("size_of Option<(Interface, Occupant)> = {bytes} B");
    println!("slot array = {} B", bytes * MAX_CLIENTS);
    assert!(bytes <= 1024, "{bytes} B per slot");
}

// ---- m1-setup-network 1.6: `info.network.join` ----

fn info_with_join(join: Option<JoinView>) -> InfoDoc<'static> {
    info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        settings("nova-a1b2c3"),
        FlashErases::default(),
        None,
        NetworkView {
            station: None,
            access_point: Some(AccessPointLink {
                ssid: "nova-a1b2c3",
                clients: 1,
            }),
            join,
        },
    )
}

fn network_of(case: &str, join: Option<JoinView>) -> String {
    let info = info_with_join(join);
    let mut buf = [0u8; render::STATE_BUF];
    let reply = render::json(200, &info, &mut buf).expect("fits");
    let body = std::str::from_utf8(&buf[..reply.len]).expect("UTF-8");
    write("Info", case, &ex(body));
    body.to_string()
}

#[test]
fn scenario_outcome_of_a_wrong_password() {
    let body = network_of(
        "join_failed",
        Some(JoinView::Failed {
            join: 1,
            reason: JoinReason::WrongPassword,
        }),
    );
    assert!(
        body.contains(r#""join":{"join":1,"state":"failed","reason":"wrong_password"}"#),
        "{body}"
    );
}

#[test]
fn every_failure_reason_has_its_wire_name() {
    for (reason, name) in [
        (JoinReason::NotFound, "not_found"),
        (JoinReason::WrongPassword, "wrong_password"),
        (JoinReason::NoAddress, "no_address"),
        (JoinReason::NotSaved, "not_saved"),
        (JoinReason::Failed, "failed"),
    ] {
        let body = network_of("join_reason", Some(JoinView::Failed { join: 3, reason }));
        assert!(
            body.contains(&format!(
                r#""join":{{"join":3,"state":"failed","reason":"{name}"}}"#
            )),
            "{body}"
        );
    }
}

#[test]
fn scenario_join_succeeded() {
    let info = info_doc(
        "0.1.0",
        "2026-12-08.g1a2b3c4",
        [0x24, 0xa1, 0xb2, 0xa1, 0xb2, 0xc3],
        settings("nova-a1b2c3"),
        FlashErases::default(),
        None,
        NetworkView {
            station: Some(StationLink {
                ssid: "home",
                ipv4: [192, 168, 1, 42],
                rssi_dbm: -61,
            }),
            access_point: None,
            join: Some(JoinView::Joined { join: 2 }),
        },
    );
    let mut buf = [0u8; render::STATE_BUF];
    let reply = render::json(200, &info, &mut buf).expect("fits");
    let body = std::str::from_utf8(&buf[..reply.len]).expect("UTF-8");
    write("Info", "join_succeeded", &ex(body));
    assert!(
        body.contains(r#""station":{"ssid":"home","ipv4":"192.168.1.42","rssi_dbm":-61}"#),
        "{body}"
    );
    assert!(
        body.contains(r#""join":{"join":2,"state":"joined"}"#),
        "{body}"
    );
}

#[test]
fn scenario_a_later_join() {
    // Join 1 failed, then join 2 is accepted: the stream carries a new info with join 2 joining,
    // never join 2 with join 1's reason (I9).
    let infos = [
        Some(JoinView::Failed {
            join: 1,
            reason: JoinReason::WrongPassword,
        }),
        Some(JoinView::Joining { join: 2 }),
    ];
    let mut s = Session::new();
    let snap = |now| snapshot(0, 16_000, now);
    let first = drain_all(&mut s, 0, &snap(0), || info_with_join(infos[0]));
    assert!(first
        .iter()
        .any(|f| f.contains(r#""join":{"join":1,"state":"failed","reason":"wrong_password"}"#)));
    let later = drain_all(&mut s, 5_000, &snap(5_000), || info_with_join(infos[1]));
    let info = later.iter().find(|f| is_info(f)).expect("a changed info");
    assert!(
        info.contains(r#""join":{"join":2,"state":"joining"}"#),
        "{info}"
    );
    assert!(
        !info.contains("reason") && !info.contains("wrong_password"),
        "{info}"
    );
}

#[test]
fn no_join_is_reported_before_a_request() {
    let body = network_of("join_none", None);
    assert!(body.contains(r#""access_point":{"ssid":"nova-a1b2c3","clients":1},"join":null}"#));
}

proptest! {
    // I9: the number and the state of a view are one value on the wire, and only a failure has
    // a reason.
    #[test]
    fn a_join_document_carries_its_own_number_and_state(
        join in any::<u32>(),
        kind in 0usize..3,
        reason in 0usize..5,
    ) {
        let reasons = [
            JoinReason::NotFound,
            JoinReason::WrongPassword,
            JoinReason::NoAddress,
            JoinReason::NotSaved,
            JoinReason::Failed,
        ];
        let view = match kind {
            0 => JoinView::Joining { join },
            1 => JoinView::Joined { join },
            _ => JoinView::Failed { join, reason: reasons[reason] },
        };
        let info = info_with_join(Some(view));
        let mut buf = [0u8; render::STATE_BUF];
        let reply = render::json(200, &info, &mut buf).expect("fits");
        let body = std::str::from_utf8(&buf[..reply.len]).expect("UTF-8");
        let expected = format!(r#""join":{{"join":{join},"state":"{}""#, ["joining", "joined", "failed"][kind]);
        prop_assert!(body.contains(&expected), "{}", body);
        prop_assert_eq!(body.contains(r#""reason":"#), kind == 2);
    }
}

#[test]
fn energy_changes_in_whole_wh_make_a_state_due_not_the_seconds() {
    // m2-phases-energy-meter 4.1: the stream carries the meter at the granularity a client sees.
    let mut ctx = context();
    ctx.energy = api::state::EnergyView {
        session_wh: 100,
        session_charge_time_s: 600,
        session_open: true,
        total_wh: 5_000,
    };
    let poll = |s: &mut Session, now_ms: u64, ctx: &StateContext| {
        // A fresh snapshot each time, so only the meter differs.
        let snap = snapshot(0, 16_000, now_ms);
        without_info(collect(|buf| s.poll(now_ms, &snap, ctx, info, buf)))
    };
    let mut s = Session::new();
    assert_eq!(poll(&mut s, 0, &ctx).len(), 1);
    // The session time moves by seconds inside a minute: nothing to send.
    ctx.energy.session_charge_time_s += 30;
    assert!(poll(&mut s, 2_000, &ctx).is_empty());
    // A whole minute, a Wh, the total or the open flag each make a state due.
    ctx.energy.session_charge_time_s += 30;
    assert_eq!(poll(&mut s, 3_000, &ctx).len(), 1);
    ctx.energy.session_wh += 1;
    assert_eq!(poll(&mut s, 4_100, &ctx).len(), 1);
    ctx.energy.total_wh += 1;
    assert_eq!(poll(&mut s, 5_200, &ctx).len(), 1);
    ctx.energy.session_open = false;
    assert_eq!(poll(&mut s, 6_300, &ctx).len(), 1);
}

#[test]
fn a_new_voltage_reading_of_the_same_value_sends_nothing_a_new_value_or_source_does() {
    let measured = |value_mv, received_at_ms| EffectiveVoltage {
        value_mv,
        source: VoltageSource::Measured { received_at_ms },
    };
    let with = |v: EffectiveVoltage, now: u64| {
        let mut snap = snapshot(0, 16_000, now);
        snap.state.voltage = v;
        snap
    };
    let mut s = Session::new();
    assert_eq!(drain(&mut s, 0, &with(measured(236_400, 0), 0)).len(), 1);
    // Same value, received again: only the receive time moved.
    assert!(drain(&mut s, 1_500, &with(measured(236_400, 1_200), 1_500)).is_empty());
    // A new value is sent.
    assert_eq!(
        drain(&mut s, 3_000, &with(measured(236_500, 2_900), 3_000)).len(),
        1
    );
    // A new source is sent.
    let nominal = EffectiveVoltage {
        value_mv: 236_500,
        source: VoltageSource::Nominal,
    };
    assert_eq!(drain(&mut s, 4_500, &with(nominal, 4_500)).len(), 1);
}

// ---- m2-solar-divert 5.3 ----

#[test]
fn scenario_shared_refresh_delay() {
    let mut rig = crate::installer_solar::rig();
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let (mut shedding, mut solar) = (RevisionObserver::new(), RevisionObserver::new());
    let mut ctx = context();
    let mut revisions = |rig: &crate::installer::Rig, ctx: &mut StateContext| {
        let stored = rig.config.shedding();
        ctx.shedding_rev = shedding.observe(shedding_digest(&stored));
        ctx.solar_rev = solar.observe(solar_digest(&rig.config.solar(), stored.refresh_delay_s));
    };
    revisions(&rig, &mut ctx);
    without_info(collect(|buf| s.poll(0, &snap, &ctx, info, buf)));
    let other = crate::installer_solar::DOC.replace(":90}", ":120}");
    assert_eq!(
        crate::installer_solar::put(&mut rig, &other, true).status,
        200
    );
    revisions(&rig, &mut ctx);
    let frames = without_info(collect(|buf| s.poll(1_000, &snap, &ctx, info, buf)));
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(
        frames[0].contains(r#""shedding_rev":1,"solar_rev":1}"#),
        "{}",
        frames[0]
    );
}

/// The stream keeps the sum of the revisions: each of them alone must move it.
#[test]
fn a_change_of_one_installer_revision_is_sent() {
    let bumps: [fn(&mut StateContext); 4] = [
        |ctx| ctx.limits_rev += 1,
        |ctx| ctx.system_rev += 1,
        |ctx| ctx.shedding_rev += 1,
        |ctx| ctx.solar_rev += 1,
    ];
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let mut ctx = context();
    let mut sent = |now_ms, ctx: &StateContext| {
        without_info(collect(|buf| s.poll(now_ms, &snap, ctx, info, buf))).len()
    };
    assert_eq!(sent(0, &ctx), 1);
    for (n, bump) in bumps.into_iter().enumerate() {
        let now_ms = 1_000 + 2_000 * n as u64;
        assert_eq!(sent(now_ms, &ctx), 0, "nothing changed before {n}");
        bump(&mut ctx);
        assert_eq!(sent(now_ms + 1_000, &ctx), 1, "revision {n}");
    }
}

#[test]
fn a_change_of_the_solar_view_is_sent_and_its_countdown_is_not() {
    let mut s = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let mut ctx = context();
    let mut sent = |now_ms, ctx: &StateContext| {
        let mut snap = snap;
        snap.read_at_ms = now_ms;
        without_info(collect(|buf| s.poll(now_ms, &snap, ctx, info, buf))).len()
    };
    assert_eq!(sent(0, &ctx), 1);
    type Step = (&'static str, fn(&mut SolarStatus));
    let steps: [Step; 7] = [
        ("enabled", |v| v.enabled = true),
        ("state", |v| v.state = solar::State::Holding),
        ("reason", |v| {
            v.state = solar::State::NoData(solar::Reason::OptionOff);
        }),
        ("hold", |v| v.hold_until_ms = Some(300_000)),
        ("grid", |v| v.grid_power_w = Some(0)),
        ("battery", |v| v.battery_power_w = Some(0)),
        ("solar", |v| v.solar_power_w = Some(0)),
    ];
    let mut now_ms = 0;
    for (what, step) in steps {
        step(&mut ctx.solar.0);
        now_ms += 1_100;
        assert_eq!(sent(now_ms, &ctx), 1, "{what}");
    }
    // Less than the forced refresh later: only the time left has moved.
    assert_eq!(sent(now_ms + 2_000, &ctx), 0);
}

/// `m2-session-limits` 3.2: what is counted goes out like the meter's values (whole Wh; the time
/// in whole minutes, the forced refresh carrying the seconds); the target and `reached` like a
/// change of mode.
#[test]
fn the_session_limit_is_sent_at_the_rate_of_its_values() {
    let view = |value, reached, used| {
        Some(SessionLimitView {
            limit: SessionLimit {
                value,
                from: 0,
                reached,
            },
            used,
        })
    };
    let wh = LimitValue::EnergyWh(10_000);
    let s_7200 = LimitValue::DurationS(7_200);
    let mut session = Session::new();
    let snap = snapshot(0, 16_000, 0);
    let mut ctx = context();
    let mut sent = |now_ms, limit| {
        ctx.session_limit = limit;
        let mut snap = snap;
        snap.read_at_ms = now_ms;
        without_info(collect(|buf| session.poll(now_ms, &snap, &ctx, info, buf))).len()
    };
    assert_eq!(sent(0, None), 1);
    // Set, another target, another kind, reached, removed: each after the minimum interval.
    let changes = [
        view(wh, false, 0),
        view(LimitValue::EnergyWh(11_000), false, 0),
        view(LimitValue::SocPct(80), false, 0),
        view(LimitValue::SocPct(90), false, 0),
        view(LimitValue::RangeKm(90), false, 0),
        view(LimitValue::RangeMi(90), false, 0),
        view(s_7200, false, 0),
        view(s_7200, true, 0),
        None,
        view(wh, false, 0),
    ];
    let mut now_ms = 0;
    for limit in changes {
        assert_eq!(sent(now_ms + STATE_MIN_INTERVAL_MS - 1, limit), 0);
        now_ms += STATE_MIN_INTERVAL_MS;
        assert_eq!(sent(now_ms, limit), 1, "{limit:?}");
    }
    // One more Wh: not at once, then as the session energy does.
    assert_eq!(sent(now_ms + 999, view(wh, false, 1)), 0);
    now_ms += 1_000;
    assert_eq!(sent(now_ms, view(wh, false, 1)), 1);
    now_ms += 1_000;
    assert_eq!(sent(now_ms, view(s_7200, false, 60)), 1);
    // Seconds within the minute wait for the forced refresh.
    assert_eq!(sent(now_ms + 1_000, view(s_7200, false, 119)), 0);
    assert_eq!(
        sent(now_ms + STATE_MAX_INTERVAL_MS, view(s_7200, false, 119)),
        1
    );
    now_ms += STATE_MAX_INTERVAL_MS + 1_000;
    assert_eq!(sent(now_ms, view(s_7200, false, 120)), 1, "a new minute");
}

/// A Boost that starts or ends is sent like a change of mode; the time it has left and the
/// present minute are not.
#[test]
fn a_boost_start_is_sent_and_its_countdown_is_not() {
    let snap = snapshot(1, 16_000, 0);
    let mut s = Session::new();
    let mut buf = [0u8; FRAME_BUF];
    let mut due = |now_ms, view: ScheduleView| {
        let ctx = StateContext {
            schedule: view,
            ..context()
        };
        // A snapshot published now: an old one would be sent as outdated.
        let mut snap = snap;
        snap.read_at_ms = now_ms;
        let mut states = 0;
        while let Some(len) = s.poll(now_ms, &snap, &ctx, info, &mut buf).expect("fits") {
            states += usize::from(buf[..len].starts_with(br#"{"type":"state""#));
        }
        states
    };
    assert_eq!(due(0, ScheduleView::EMPTY), 1);
    let running = ScheduleView {
        boost: Some(BoostView {
            until_ms: Some(900_000),
        }),
        ..ScheduleView::EMPTY
    };
    assert_eq!(due(STATE_MIN_INTERVAL_MS, running), 1);
    let mut minute = running;
    minute.status.now_minute = Some(1);
    assert_eq!(due(2 * STATE_MIN_INTERVAL_MS, minute), 0);
    assert_eq!(due(3 * STATE_MIN_INTERVAL_MS, ScheduleView::EMPTY), 1);
}

/// `m4-rfid`: two pages get each change of the access, the end of the unknown badge included,
/// which no input marks.
#[test]
fn a_change_of_the_access_refreshes_every_page() {
    use api::state::{RfidView, UNKNOWN_BADGE_MS};
    use evse_core::charger::RfidAccess;
    let mut pages = [Session::new(), Session::new()];
    let mut sent = |now_ms: u64, rfid: RfidView| {
        let snap = snapshot(1, 16_000, now_ms);
        let ctx = StateContext { rfid, ..context() };
        let [first, second] = pages
            .each_mut()
            .map(|s| without_info(collect(|buf| s.poll(now_ms, &snap, &ctx, info, buf))));
        assert_eq!(first, second);
        first
    };
    let waiting = RfidView {
        access: RfidAccess::Waiting,
        ..RfidView::FREE
    };
    assert_eq!(sent(0, waiting).len(), 1);
    assert!(sent(2_000, waiting).is_empty());
    let refused = RfidView {
        unknown_badge_at_ms: Some(2_500),
        ..waiting
    };
    let frame = sent(2_500, refused).pop().expect("sent");
    assert!(frame.contains(r#""rfid":"unknown_badge""#), "{frame}");
    let frame = sent(2_500 + UNKNOWN_BADGE_MS, refused).pop().expect("sent");
    assert!(frame.contains(r#""rfid":"waiting""#), "{frame}");
    let option = RfidView {
        remote_start: true,
        ..waiting
    };
    let frame = sent(10_000, option).pop().expect("sent");
    assert!(frame.contains(r#""remote_start":true"#), "{frame}");
}

// ---- m3-vehicle-data 3.1: "Time alone sends no vehicle state" ----

/// The four topics set and told at `at_ms`, the charge to end an hour later.
fn car(at_ms: u64) -> VehicleView {
    let told = |value| {
        Some(VehicleValue {
            value,
            received_at_ms: Some(at_ms),
        })
    };
    let mut view = VehicleView::EMPTY;
    view.sources = Quantity::VEHICLE_BITS;
    view.status.soc_pct = told(62);
    view.status.range = told(312);
    view.status.charge_limit_pct = told(90);
    view.status.charge_ends_at_ms = Some(at_ms + 3_600_000);
    view
}

/// The states sent at `now_ms`, from a snapshot published then.
fn states_of(s: &mut Session, now_ms: u64, vehicle: VehicleView) -> Vec<String> {
    let snap = snapshot(1, 16_000, now_ms);
    let ctx = StateContext {
        vehicle,
        ..context()
    };
    without_info(collect(|buf| s.poll(now_ms, &snap, &ctx, info, buf)))
}

#[test]
fn scenario_charge_with_a_remaining_time() {
    // As many states as without a car: those of the forced refresh.
    let mut sent = [Session::new(), Session::new()].map(|s| (s, Vec::new()));
    for now_ms in (0..=60_000).step_by(100) {
        for ((s, frames), view) in sent.iter_mut().zip([VehicleView::EMPTY, car(0)]) {
            for frame in states_of(s, now_ms, view) {
                frames.push((now_ms, frame));
            }
        }
    }
    let at = |frames: &[(u64, String)]| frames.iter().map(|(at, _)| *at).collect::<Vec<_>>();
    assert_eq!(at(&sent[0].1), at(&sent[1].1));
    // Each holds the time left at its own moment.
    for (at_ms, frame) in &sent[1].1 {
        let left = 3_600 - at_ms.div_ceil(1000);
        let want = format!(r#""charge_time_left_s":{left},"#);
        assert!(frame.contains(&want), "{at_ms}: {frame}");
    }
}

#[test]
fn scenario_value_lost() {
    let mut s = Session::new();
    assert_eq!(states_of(&mut s, 0, car(0)).len(), 1);
    assert!(states_of(&mut s, 2_000, car(0)).is_empty());
    let mut lost = car(0);
    lost.status.soc_pct = None;
    // The next poll after core 1 published it: within `STATE_MIN_INTERVAL_MS`.
    let sent = states_of(&mut s, 2_000 + POLL_PERIOD_MS, lost);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains(r#""soc_pct":null,"#), "{}", sent[0]);
    assert!(sent[0].contains(r#""soc_age_s":null,"#), "{}", sent[0]);
}

#[test]
fn every_change_of_the_values_of_the_car_is_sent_and_their_ages_are_not() {
    type Step = (&'static str, fn(&mut VehicleView));
    let steps: [Step; 8] = [
        ("state of charge", |v| {
            v.status.soc_pct.as_mut().unwrap().value += 1
        }),
        ("range", |v| v.status.range.as_mut().unwrap().value += 1),
        ("charge limit", |v| {
            v.status.charge_limit_pct.as_mut().unwrap().value += 1;
        }),
        ("time left", |v| {
            *v.status.charge_ends_at_ms.as_mut().unwrap() += 60_000;
        }),
        ("no time left", |v| v.status.charge_ends_at_ms = None),
        ("retained", |v| {
            v.status.soc_pct.as_mut().unwrap().received_at_ms = None;
        }),
        ("unit", |v| v.status.range_unit = RangeUnit::Mi),
        ("sources", |v| v.sources = 1 << Quantity::VehicleSoc.index()),
    ];
    let mut s = Session::new();
    let mut view = car(0);
    let mut now_ms = 0;
    assert_eq!(states_of(&mut s, now_ms, view).len(), 1);
    for (what, step) in steps {
        step(&mut view);
        now_ms += STATE_MIN_INTERVAL_MS;
        assert_eq!(states_of(&mut s, now_ms, view).len(), 1, "{what}");
    }
    // The same value told again: only its age changes.
    let mut again = car(0);
    now_ms += STATE_MIN_INTERVAL_MS;
    assert_eq!(states_of(&mut s, now_ms, again).len(), 1);
    for value in [&mut again.status.soc_pct, &mut again.status.range] {
        value.as_mut().unwrap().received_at_ms = Some(now_ms);
    }
    now_ms += STATE_MIN_INTERVAL_MS;
    assert!(states_of(&mut s, now_ms, again).is_empty());
}
