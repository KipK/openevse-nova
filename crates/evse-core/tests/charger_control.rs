//! Spec `charge-control` scenarios of task group 3 (change `m1-charge-control`): the
//! control loop (D1), the canonical state (D9) and the event stream (D10). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, requested_run, ChargerHarness};
use evse_core::charger::{
    ChargeStatus, Command, EventKind, LinkStatus, Mode, UserSettings, Warning, EVENT_QUEUE_CAP,
    PLAUSIBLE_UNIX_S,
};
use evse_core::constraints::{CapSource, ControllerTarget};
use link_support::{FakeController, Override};
use rapi::link::{Health, TargetKind};

#[test]
fn scenario_target_refreshed_without_input() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    assert_eq!(h.ctl.capacity_a, 16);
    let generation = h.ch.link().snapshot().sync_generation;
    let from = h.sent.len();
    let events = h.events.len();
    // No command and no unsolicited byte for 30 s: only ticks and poll replies.
    let end = h.now + 30_000;
    while h.now < end {
        h.advance(250);
        let t = h.ch.link().target_in_force().expect("target");
        assert_eq!(t.generation, generation);
    }
    assert!(h.count(from, "SY") >= 2, "pulses continue: {:?}", h.sent);
    assert!(!h.events[events..]
        .iter()
        .any(|e| e.kind == EventKind::Warning(Warning::TargetStale)));
    assert_eq!(h.ctl.hb_trigger, 0, "no heartbeat fallback");
}

#[test]
fn scenario_fault_clears_without_a_pause() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    let from = h.sent.len();
    let fault = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&fault);
    assert_eq!(h.target(), Some(TargetKind::Pause));
    assert_eq!(h.status(), ChargeStatus::Fault { state: 0x06 });
    h.advance(3000);
    // The fault ends: the core's target is updated before the next frame is taken.
    let ok = h.ctl.recover(h.now);
    h.receive(&ok);
    assert!(matches!(
        h.target(),
        Some(TargetKind::Run { current_a: 16, .. })
    ));
    h.pump();
    h.advance(5000);
    assert_eq!(h.count(from, "FS"), 0, "{:?}", h.control_frames_from(from));
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

#[test]
fn scenario_cable_cap_below_the_user_limit() {
    let mut ctl = FakeController::idle_v9();
    ctl.pp_cable_a = Some(20);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 32_000);
    // The idle `$GC` poll (30 s) records the maximum seen unplugged (design D11).
    h.advance(31_000);
    // Vehicle plugged in, charging starts.
    h.ctl.awake_state = 0x03;
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    let plugged = h.sent.len();
    h.inject(&at);
    h.advance(10_000);
    assert_eq!(h.ch.state(h.now).binding, CapSource::Cable);
    assert_eq!(h.ch.state(h.now).permitted_ma, 20_000);
    assert!(h.ctl.capacity_a <= 20);
    assert!(h.index_of(plugged, "SC 20 V").is_some());
    for s in h.sent[plugged..]
        .iter()
        .filter(|s| s.body.starts_with("SC"))
    {
        let n: u32 = s.body.split(' ').nth(1).unwrap().parse().unwrap();
        assert!(n <= 20, "{} at {}", s.body, s.at_ms);
    }
}

#[test]
fn scenario_nova_restart_while_charging() {
    let mut h = ChargerHarness::new(config(), normal(16_000), FakeController::charging_v9());
    assert_eq!(h.status(), ChargeStatus::Unknown, "before the first resync");
    h.ch.handle_tick(0);
    assert_eq!(h.status(), ChargeStatus::Unknown, "resync in progress");
    h.pump();
    assert_eq!(h.health(), Health::Up);
    assert_eq!(h.status(), ChargeStatus::Charging);
    h.advance(20_000);
    assert_eq!(h.count(0, "FS"), 0);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

#[test]
fn scenario_link_down_hides_the_status() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.advance(100_000 - h.now);
    let measured = h.ch.state(h.now).measured_current_ma.expect("measured");
    assert!(!measured.stale);
    h.ctl.mute = true;
    let cut_at = h.now;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    let s = h.ch.state(h.now);
    assert_eq!(s.status, ChargeStatus::Unknown);
    assert_eq!(s.link, LinkStatus::Down);
    let measured = s.measured_current_ma.expect("kept");
    assert_eq!(measured.value, 16_000);
    assert!(measured.observed_at_ms <= cut_at);
    assert!(measured.stale);
}

#[test]
fn scenario_requested_effective_and_measured_current() {
    let mut ctl = FakeController::charging_v9();
    ctl.pp_cable_a = Some(20);
    ctl.ge_flags |= 0x0040; // PP auto-ampacity active
                            // The controller maximum is seen unplugged first, then the cable clamp in C.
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
    let snap = h.ch.link().snapshot();
    assert_eq!(snap.cable_cap_a.map(|o| o.value), Some(Some(20)));
    assert_eq!(snap.controller_max_a.map(|o| o.value), Some(32));
    let s = h.ch.state(h.now);
    // `m1-ota` "Controller maximum read": the stored maximum, not the cable clamp.
    assert_eq!(s.controller_max_ma.map(|v| v.value), Some(32_000));
    assert_eq!(s.user_limit_ma, 16_000);
    assert_eq!(s.permitted_ma, 16_000);
    assert_eq!(s.binding, CapSource::User);
    assert_eq!(s.requested, requested_run(16));
    let measured = s.measured_current_ma.expect("measured");
    assert_eq!(measured.value, 15_800);
    assert_eq!(measured.observed_at_ms, h.now);
    assert!(!measured.stale);
    // The effective voltage (nominal here), no longer the controller's `$GG` figure.
    assert_eq!(s.voltage.value_mv, 230_000);
}

#[test]
fn scenario_disabled_controller() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.advance(60_000);
    h.ctl.state = 0xFF;
    let at = h.ctl.at_line();
    h.inject(&at);
    assert_eq!(h.status(), ChargeStatus::Disabled);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(5000);
    h.command(Command::SetMode(Mode::Normal)).unwrap();
    assert_eq!(
        h.command(Command::Resume),
        Err(evse_core::charger::Rejected::ControllerDisabled)
    );
    h.advance(70_000);
    assert_eq!(h.count(from, "FS"), 0);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.ctl.state, 0xFF);
}

#[test]
fn scenario_consumer_reads_state_then_events() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    let seq = h.ch.state(h.now).seq;
    assert_eq!(
        h.events.last().map(|e| e.seq),
        Some(seq),
        "state carries the last seq"
    );
    let from = h.events.len();
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    assert_eq!(h.events[from].seq, seq + 1);
}

/// 40 events that change nothing else: a temporary limit binds, so each permanent-limit
/// change emits exactly one settings event.
fn emit_settings_events(h: &mut ChargerHarness, n: u32) {
    for i in 0..n {
        let limit_ma = 20_000 + (i % 2) * 1000;
        h.ch.command(h.now, Command::SetPermanentLimit { limit_ma })
            .unwrap();
    }
}

#[test]
fn scenario_event_overflow_leaves_a_gap() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    h.set_wall_clock(PLAUSIBLE_UNIX_S + 1000);
    h.command(Command::SetTemporaryLimit {
        limit_ma: 6000,
        duration_s: 3600,
    })
    .unwrap();
    h.drain = false;
    let first = h.ch.state(h.now).seq + 1;
    emit_settings_events(&mut h, 40);
    let s = h.ch.state(h.now);
    assert_eq!(s.seq, first + 39);
    assert_eq!(s.events_dropped, 8);
    let drained: Vec<_> = core::iter::from_fn(|| h.ch.poll_event()).collect();
    assert_eq!(drained.len(), EVENT_QUEUE_CAP);
    assert_eq!(drained[0].seq, first + 8);
    assert!(drained.windows(2).all(|w| w[1].seq == w[0].seq + 1));
}

#[test]
fn scenario_controller_reboot_is_reported() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    let seq = h.ch.state(h.now).seq;
    let from = h.events.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.receive(&ab);
    assert_eq!(
        h.events[from].kind,
        EventKind::ControllerRebooted { lost_notice: false }
    );
    assert_eq!(h.events[from].seq, seq + 1);
}

#[test]
fn settings_change_events_carry_the_settings() {
    let mut h = ChargerHarness::started(FakeController::charging_v9(), 16_000);
    let rev = h.command(Command::SetMode(Mode::Off)).unwrap();
    assert_eq!(rev, 1);
    assert!(h.has_event(EventKind::Settings(UserSettings {
        mode: Mode::Off,
        ..normal(16_000)
    })));
    assert_eq!(h.ch.state(h.now).requested, ControllerTarget::Pause);
    assert_eq!(h.target(), Some(TargetKind::Pause));
}

/// Review S4: times near the end of the monotonic clock never panic (saturating
/// deadlines), whatever the call.
#[test]
fn times_near_the_end_of_the_clock_do_not_panic() {
    use evse_core::charger::{Charger, Command, Mode, RfidPolicy};
    let mut ch = Charger::new(config(), normal(16_000));
    ch.restore_rfid(RfidPolicy::FREE);
    for now in [u64::MAX - 10, u64::MAX - 1, u64::MAX] {
        ch.handle_tick(now);
        // At `u64::MAX` every reply deadline saturates to "now": each frame times out at
        // once and the next one is due. Bounded here; the clock never gets there.
        for _ in 0..50 {
            if ch.poll_transmit(now).is_none() {
                break;
            }
        }
        ch.handle_bytes(now, b"$AT 03 03 16 0040^2C\r$AB 00 9.0.0.core^00\r");
        let _ = ch.command(now, Command::SetMode(Mode::Off));
        let _ = ch.command(now, Command::Resume);
        ch.set_wall_clock(now, u64::MAX);
        ch.set_installer(now, 16_000, 1);
        let _ = ch.next_deadline_ms();
        let s = ch.state(now);
        assert!(s.resume_at_ms.is_none_or(|t| t >= now));
        while ch.poll_event().is_some() {}
    }
}

/// `m1-ota` D5: the final check of a foreign switch asks the charger for a `$GS` now; the next
/// frame sent is that `$GS`, and its reply carries a send time at or after the request.
#[test]
fn request_status_now_sends_a_gs_next() {
    let mut h = ChargerHarness::started(FakeController::idle_v9(), 16_000);
    h.pump();
    let requested_at = h.now;
    h.ch.request_status_now(requested_at);
    let from = h.sent.len();
    assert!(h.step(), "a frame is due at once");
    assert_eq!(h.sent[from].body, "GS", "{:?}", &h.sent[from..]);
    let snapshot = h.ch.link().snapshot();
    assert!(snapshot
        .status_sent_at_ms
        .is_some_and(|t| t >= requested_at));
    assert!(snapshot
        .state
        .is_some_and(|s| s.observed_at_ms >= requested_at));
}
