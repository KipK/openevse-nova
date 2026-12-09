//! Task 6.1: the per-client WebSocket session (`api::ws`), L1. The session is driven with a
//! virtual clock and hand-made snapshots and events; no socket is involved.
use std::string::{String, ToString};
use std::vec::Vec;

use api::error::ApiError;
use api::render;
use api::state::{state_doc, Snapshot, StateContext};
use api::ws::{
    client_frame, render_event, ClientAction, Hub, Session, FRAME_BUF, MAX_CLIENT_FRAME, QUEUE_LEN,
    STATE_MAX_INTERVAL_MS, STATE_MIN_INTERVAL_MS,
};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ControllerFault, Event, EventKind, LinkStatus, Mode, PauseCause,
    PausedBy, UserSettings, Value, Warning,
};
use evse_core::charger::{ChargerState, TemporarySetting};
use evse_core::constraints::{CapSource, ControllerTarget, Gate, Gates};
use proptest::prelude::*;
use rapi::link::SafetyCheck;

use crate::samples::{error_exchange, write, Exchange};
use crate::state::{context, full_state};

fn snapshot(seq: u32, permitted_ma: u32, now_ms: u64) -> Snapshot {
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
    state.settings_rev = 1;
    state.user_limit_ma = 16_000;
    state.permitted_ma = permitted_ma;
    state.binding = CapSource::User;
    state.closed = Gates::NONE;
    state.requested = ControllerTarget::Run { current_a: 16 };
    state.controller_capacity_ma = Some(at(32_000, now_ms));
    state.measured_current_ma = Some(at(15_800, now_ms));
    state.voltage_mv = Some(at(230_000, now_ms));
    state.session_energy_wh = Some(at(1_200, now_ms));
    state.temperature_dc = Some(at(250, now_ms));
    state.resume_at_ms = None;
    state.button_owned = false;
    state.events_dropped = 0;
    Snapshot {
        state,
        read_at_ms: now_ms,
        installer_max_ma: 32_000,
    }
}

fn event(seq: u32, at_ms: u64) -> Event {
    Event {
        seq,
        at_ms,
        kind: EventKind::Limit {
            permitted_ma: 10_000,
            binding: CapSource::User,
        },
    }
}

/// Everything the session has to send at `now_ms`, in order.
fn drain(s: &mut Session, now_ms: u64, snap: &Snapshot) -> Vec<String> {
    let ctx = context();
    let mut out = Vec::new();
    let mut buf = [0u8; FRAME_BUF];
    while let Some(len) = s.poll(now_ms, snap, &ctx, &mut buf).expect("frame fits") {
        out.push(String::from_utf8(buf[..len].to_vec()).expect("UTF-8"));
        assert!(out.len() < 64, "a poll loop must end");
    }
    out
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
    let mut hub = Hub::new();
    let slot = hub.admit().expect("admitted");
    // 42 events were emitted before this client connected; the state carries the last seq.
    let snap = snapshot(42, 16_000, 5_000);
    let frames = drain(hub.session(slot).expect("session"), 5_000, &snap);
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
fn scenario_reconnect_after_a_restart_starts_with_a_new_state() {
    let mut hub = Hub::new();
    let slot = hub.admit().expect("admitted");
    let snap = snapshot(7, 16_000, 100);
    drain(hub.session(slot).expect("session"), 100, &snap);
    hub.push_event(event(8, 150));
    // Nova restarts: every session is gone and the sequence numbers start again.
    let mut hub = Hub::new();
    let slot = hub.admit().expect("admitted");
    let snap = snapshot(0, 16_000, 200);
    let frames = drain(hub.session(slot).expect("session"), 200, &snap);
    assert_eq!(frames.len(), 1);
    assert!(frames[0].starts_with("{\"type\":\"state\",\"seq\":0,\"resync\":false,"));
}

#[test]
fn scenario_slow_client_gets_a_resync_state_and_others_every_event() {
    let mut hub = Hub::new();
    let slow = hub.admit().expect("admitted");
    let fast = hub.admit().expect("admitted");
    let snap = snapshot(0, 16_000, 0);
    drain(hub.session(slow).expect("session"), 0, &snap);
    drain(hub.session(fast).expect("session"), 0, &snap);

    let mut fast_events = Vec::new();
    for seq in 1..=20u32 {
        let now = u64::from(seq) * 10;
        hub.push_event(event(seq, now));
        let snap = snapshot(seq, 16_000, now);
        // Within the minimum interval only events leave: a state would hide a lost event.
        for f in drain(hub.session(fast).expect("session"), now, &snap) {
            assert!(!is_state(&f), "unexpected state {f}");
            fast_events.push(f);
        }
    }
    assert_eq!(fast_events.len(), 20, "the fast client has every event");
    for (i, f) in fast_events.iter().enumerate() {
        assert!(f.starts_with(&std::format!("{{\"type\":\"event\",\"seq\":{},", i + 1)));
    }

    let snap = snapshot(20, 16_000, 300);
    let frames = drain(hub.session(slow).expect("session"), 300, &snap);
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
    // The permitted current did not change in the snapshot: only the gap makes a state due.
    let snap = snapshot(42, 16_000, 100);
    let frames = drain(&mut s, 100, &snap);
    assert_eq!(frames.len(), 2, "{frames:?}");
    assert!(frames[0].contains("\"type\":\"event\",\"seq\":43,"));
    assert!(frames[1].contains("\"type\":\"event\",\"seq\":46,"));

    let snap = snapshot(46, 16_000, 999);
    assert!(
        drain(&mut s, 999, &snap).is_empty(),
        "the minimum interval holds"
    );
    let frames = drain(&mut s, 1000, &snapshot(46, 16_000, 1000));
    assert_eq!(frames.len(), 1);
    assert!(frames[0].starts_with("{\"type\":\"state\",\"seq\":46,\"resync\":false,"));
}

#[test]
fn scenario_fourth_client_is_refused_and_the_others_are_unaffected() {
    let mut hub = Hub::new();
    let slots: Vec<usize> = (0..3).map(|_| hub.admit().expect("admitted")).collect();
    let snap = snapshot(0, 16_000, 0);
    for s in &slots {
        drain(hub.session(*s).expect("session"), 0, &snap);
    }
    let refused = hub.admit().expect_err("a fourth client is refused");
    assert_eq!(refused, ApiError::TooManyClients);
    let e = error_exchange(refused);
    assert_eq!(e.status, 503);
    assert!(e.body.contains("too_many_clients"));
    assert_eq!(hub.clients(), 3);

    hub.push_event(event(1, 5));
    for s in &slots {
        let frames = drain(
            hub.session(*s).expect("session"),
            5,
            &snapshot(1, 16_000, 5),
        );
        assert_eq!(frames.len(), 1, "{frames:?}");
        assert!(frames[0].contains("\"type\":\"event\",\"seq\":1,"));
    }
    // A closed connection frees its slot.
    hub.release(slots[1]);
    hub.release(slots[1]);
    hub.release(99);
    assert_eq!(hub.admit(), Ok(slots[1]));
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
fn an_unchanged_state_is_sent_every_30_s() {
    let mut s = Session::new();
    let mut sent_at = Vec::new();
    for t in (0..=65_000u64).step_by(500) {
        // Core 1 keeps publishing; the state is the same, only the readings are re-read.
        let snap = snapshot(0, 16_000, t);
        if !drain(&mut s, t, &snap).is_empty() {
            sent_at.push(t);
        }
    }
    assert_eq!(sent_at, [0, 30_000, 60_000]);
    assert_eq!(STATE_MAX_INTERVAL_MS, 30_000);
}

#[test]
fn a_stalled_core_shows_as_unknown_over_the_stream_like_over_get() {
    let mut s = Session::new();
    let snap = snapshot(3, 16_000, 10_000);
    let first = drain(&mut s, 10_000, &snap);
    assert!(
        first[0].contains("\"status\":{\"kind\":\"charging\""),
        "{}",
        first[0]
    );
    // Core 1 stops publishing: the same snapshot, 1500 ms later, changes what a client sees.
    assert!(drain(&mut s, 10_900, &snap).is_empty());
    let frames = drain(&mut s, 11_500, &snap);
    assert_eq!(frames.len(), 1, "{frames:?}");
    assert!(
        frames[0].contains("\"status\":{\"kind\":\"unknown\""),
        "{}",
        frames[0]
    );
    assert!(frames[0].contains("\"stale\":true"));

    // The frame embeds exactly what GET renders at that serve time.
    let mut buf = [0u8; render::STATE_BUF];
    let get = render::json(200, &state_doc(&snap, 11_500, &context()), &mut buf).expect("fits");
    let get = std::str::from_utf8(&buf[..get.len]).expect("UTF-8");
    assert!(
        frames[0].ends_with(&std::format!("\"state\":{get}}}")),
        "{}",
        frames[0]
    );
}

#[test]
fn the_worst_case_state_frame_fits_the_frame_buffer() {
    let snap = Snapshot {
        state: full_state(),
        read_at_ms: u64::MAX,
        installer_max_ma: u32::MAX,
    };
    let mut s = Session::new();
    let ctx = StateContext { ..context() };
    let mut buf = [0u8; FRAME_BUF];
    let len = s
        .poll(u64::MAX, &snap, &ctx, &mut buf)
        .expect("fits")
        .expect("a state");
    assert!(len <= FRAME_BUF);
}

fn all_event_kinds() -> Vec<(&'static str, EventKind)> {
    let mut gates = Gates::NONE;
    for g in Gate::ALL {
        gates.insert(g);
    }
    let mut one = Gates::NONE;
    one.insert(Gate::ModeOff);
    vec![
        (
            "status",
            EventKind::Status(ChargeStatus::Paused {
                by: PausedBy::Nova(PauseCause::UserPause),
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
}

#[derive(Debug, Clone)]
enum Op {
    Event,
    Skip,
    Lag,
    Advance(u64),
    Change,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => Just(Op::Event),
        1 => Just(Op::Skip),
        1 => Just(Op::Lag),
        4 => (1u64..2_000).prop_map(Op::Advance),
        3 => Just(Op::Change),
    ]
}

proptest! {
    /// Over any interleaving: every frame fits, an overflow or lag is followed by a resync
    /// state before any further event, and changed states are at least 1000 ms apart.
    #[test]
    fn session_invariants(ops in proptest::collection::vec(op(), 0..200)) {
        let mut s = Session::new();
        let (mut now, mut seq, mut ma) = (0u64, 0u32, 6_000u32);
        let mut expect_resync = false;
        let mut last_plain_state: Option<u64> = None;
        let mut queued = 0usize;
        for op in ops {
            match op {
                Op::Event => {
                    seq += 1;
                    s.push_event(event(seq, now));
                    queued += 1;
                    if queued > QUEUE_LEN { queued = 0; expect_resync = true; }
                }
                Op::Skip => seq += 1,
                Op::Lag => { s.lagged(); queued = 0; expect_resync = true; }
                Op::Advance(ms) => now += ms,
                Op::Change => ma += 1,
            }
            for f in drain(&mut s, now, &snapshot(seq, ma, now)) {
                if expect_resync {
                    prop_assert!(is_resync(&f), "{} after an overflow", f);
                    expect_resync = false;
                    last_plain_state = None;
                } else if is_state(&f) && !is_resync(&f) {
                    if let Some(prev) = last_plain_state {
                        prop_assert!(now - prev >= STATE_MIN_INTERVAL_MS, "{} then {}", prev, now);
                    }
                    last_plain_state = Some(now);
                }
                queued = 0;
            }
        }
    }
}
