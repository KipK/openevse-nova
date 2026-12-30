//! Scenarios of `specs/rapi-link/spec.md` (change `m1-rapi-link-and-constraints`), task
//! group 5: current and run-state reconciliation, polling and snapshot, controller
//! variants, feature requests. Every emitted frame is also checked against the spec's
//! safety invariants by the harness (`link_support::Harness::check_invariants`).
mod link_support;

use link_support::{line, FakeController, FrontButton, Harness, Override};
use rapi::link::variant::{auto_start_disabled, pp_auto_ampacity_active};
use rapi::link::{
    CheckState, Family, Fault, FeatureOutcome, Health, LinkConfig, LinkEvent, Rejected,
    SafetyCheck, Snapshot, Start, TargetKind,
};
use rapi::typed::Variant;
use rapi::Feature;

const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};

/// A run target that may release the boot lock but never resumes (the old plain run).
fn run(current_a: u8) -> TargetKind {
    TargetKind::Run {
        current_a,
        start: Start::Unlock,
    }
}

fn wake(current_a: u8) -> TargetKind {
    TargetKind::Run {
        current_a,
        start: Start::Wake,
    }
}

fn checks_off(h: &Harness) -> Vec<SafetyCheck> {
    SafetyCheck::ALL
        .into_iter()
        .filter(|c| h.link.snapshot().check_state(*c) == CheckState::Off)
        .collect()
}

fn index_of(h: &Harness, from: usize, body: &str) -> Option<usize> {
    h.sent[from..]
        .iter()
        .position(|s| s.body == body)
        .map(|i| i + from)
}

fn count(h: &Harness, from: usize, body: &str) -> usize {
    h.sent[from..].iter().filter(|s| s.body == body).count()
}

fn times(h: &Harness, from: usize, body: &str) -> Vec<u64> {
    h.sent[from..]
        .iter()
        .filter(|s| s.body == body)
        .map(|s| s.at_ms)
        .collect()
}

fn event_count(h: &Harness, event: LinkEvent) -> usize {
    h.events.iter().filter(|e| e.event == event).count()
}

/// Jump the virtual clock without waking the link, so that several polls become due.
fn jump(h: &mut Harness, ms: u64) {
    h.now += ms;
    h.ctl.tick(h.now);
}

// ---------------------------------------------------------------- 5.1 current

#[test]
fn scenario_user_lowers_the_limit_during_charge() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.core = None;
    jump(&mut h, 10_500); // `$GG` (1 s) is now due
    let from = h.sent.len();
    h.core = Some(run(10));
    h.set_target(run(10));
    let bodies = h.bodies_from(from);
    assert_eq!(bodies[0], "SC 10 V", "{bodies:?}");
    assert!(bodies.contains(&"GG"), "{bodies:?}");
    assert_eq!(h.ctl.capacity_a, 10);
}

#[test]
fn scenario_controller_capacity_above_target() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(run(10)));
    h.advance(3000);
    let from = h.sent.len();
    h.inject(&line("AT 03 01 16 0040"));
    assert_eq!(h.bodies_from(from)[0], "SC 10 V");
}

#[test]
fn scenario_controller_raises_its_own_maximum() {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 16;
    ctl.capacity_a = 16;
    let mut h = Harness::started(ctl, Some(run(20)));
    assert!(h.has_event(LinkEvent::CurrentApplied {
        requested_a: 20,
        applied_a: Some(16),
    }));
    h.advance(2000);
    assert_eq!(count(&h, 0, "SC 20 V"), 1, "clamp not chased");
    // Temperature restore: the controller is back at a 32 A maximum on its own.
    h.ctl.eeprom_max_a = 32;
    h.ctl.capacity_a = 32;
    let from = h.sent.len();
    h.advance(6000);
    let gc = index_of(&h, from, "GC").expect("GC polled");
    let sc = index_of(&h, gc, "SC 20 V").expect("corrected");
    assert!(h.sent[sc].at_ms <= h.sent[gc].at_ms + 1000);
    assert_eq!(h.ctl.capacity_a, 20);
}

#[test]
fn scenario_flood_of_mismatching_state_reports() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(run(10)));
    h.advance(3000);
    let from = h.sent.len();
    let t0 = h.now;
    // 50 reports within 1000 ms, then the flood goes on for 2 more seconds.
    for i in 0..150 {
        h.now = t0 + i * 20;
        h.inject(&line("AT 03 01 16 0040"));
    }
    let sc = times(&h, from, "SC 10 V");
    assert_eq!(sc.iter().filter(|&&t| t < t0 + 1000).count(), 1, "{sc:?}");
    assert!(sc.windows(2).all(|w| w[1] - w[0] >= 1000), "{sc:?}");
    assert!(sc.len() >= 2, "still corrected after the window: {sc:?}");
}

#[test]
fn scenario_request_above_the_controller_maximum() {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 20;
    ctl.capacity_a = 20;
    let mut h = Harness::started(ctl, Some(run(32)));
    assert!(h.has_event(LinkEvent::CurrentApplied {
        requested_a: 32,
        applied_a: Some(20),
    }));
    h.advance(30_000);
    assert_eq!(
        count(&h, 0, "SC 32 V"),
        1,
        "not re-sent while nothing changed"
    );
    // State change: one more attempt.
    h.ctl.state = 0x02;
    h.inject(&line("AT 02 01 20 0000"));
    h.advance(10_000);
    assert_eq!(count(&h, 0, "SC 32 V"), 2);
    // Controller maximum change: one more attempt.
    h.ctl.eeprom_max_a = 24;
    h.advance(10_000);
    assert_eq!(count(&h, 0, "SC 32 V"), 3);
    assert_eq!(h.ctl.capacity_a, 24);
    // Target change: sent at once.
    h.core = Some(run(30));
    h.advance(1000);
    assert_eq!(count(&h, 0, "SC 30 V"), 1);
}

#[test]
fn scenario_over_temperature_refusal_does_not_loop() {
    let mut ctl = FakeController::charging_v9();
    ctl.capacity_a = 10; // throttled
    ctl.override_next("SC", Override::Nk("10"));
    let mut h = Harness::started(ctl, Some(run(20)));
    assert!(h.has_event(LinkEvent::CurrentApplied {
        requested_a: 20,
        applied_a: Some(10),
    }));
    h.advance(60_000);
    assert_eq!(count(&h, 0, "SC 20 V"), 1);
    assert_eq!(h.ctl.capacity_a, 10);
}

/// Safety re-pass of `m1-debug-console` (2026-12-14, low item 1): paused at 10 A, a wake
/// target of 32 A whose `$SC` the controller ran with its reply lost, then the target back
/// to 10 A whose `$SC` is answered `$NK` without a value. Nova's current stays unknown, so
/// `$FE` waits for an `$SC 10 V` answered with a value (re-sent under the 1000 ms rate
/// limit): the controller never wakes at 32 A.
#[test]
fn refused_current_without_a_value_holds_the_resume() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(wake(10)));
    h.advance(3000);
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    h.advance(3000);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 10));
    let from = h.sent.len();
    h.ctl.override_next("SC", Override::ReplyLost);
    h.core = Some(wake(32));
    h.set_target(wake(32));
    assert_eq!(h.bodies_from(from), ["SC 32 V"]);
    assert_eq!(h.ctl.capacity_a, 32, "the controller ran it");
    h.advance(100);
    h.ctl.override_next("SC", Override::Nk(""));
    h.core = Some(wake(10));
    h.set_target(wake(10));
    let mut woke_above = None;
    for _ in 0..200 {
        h.advance(50);
        if matches!(h.ctl.state, 0x01..=0x03) && h.ctl.capacity_a > 10 {
            woke_above.get_or_insert(h.now);
        }
    }
    assert_eq!(woke_above, None, "{:?}", h.bodies_from(from));
    let sc10 = times(&h, from, "SC 10 V");
    assert!(sc10.len() >= 2, "re-sent after the refusal: {sc10:?}");
    assert!(sc10[1] >= sc10[0] + 1000, "rate-limited: {sc10:?}");
    let fe = index_of(&h, from, "FE").expect("resumed once the current is known");
    let second_sc10 = h.sent[from..]
        .iter()
        .enumerate()
        .filter(|(_, s)| s.body == "SC 10 V")
        .nth(1)
        .map(|(i, _)| i + from);
    assert!(
        second_sc10.is_some_and(|i| i < fe),
        "{:?}",
        h.bodies_from(from)
    );
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 10));
}

/// Change `m2-grid-voltage`: the known defaults are never sent, so the blind case is a build
/// default unknown to Nova (235000 mV) equal to the accepted `$SV`.
#[test]
fn scenario_voltage_check_is_blind_at_the_controller_default() {
    let cfg = LinkConfig {
        voltage_mv: 235_000,
        ..LinkConfig::default()
    };
    let mut ctl = FakeController::charging_v9();
    ctl.default_voltage_mv = 235_000;
    ctl.boot_lock_enabled = false;
    ctl.elapsed_s = 0; // the elapsed-time check cannot fire either
    let mut h = Harness::new(cfg, ctl);
    h.core = Some(RUN_16);
    h.start();
    assert!(h.bodies().contains(&"SV 235000"), "{:?}", h.bodies());
    h.advance(3000);
    let _lost = h.ctl.reboot(h.now, 0x03);
    assert_eq!(h.ctl.capacity_a, 32, "back at the EEPROM maximum");
    let rebooted_at = h.now;
    let from = h.sent.len();
    h.advance(7000);
    assert!(!h
        .events
        .iter()
        .any(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. })));
    let sc = index_of(&h, from, "SC 16 V").expect("corrected");
    assert_eq!(h.sent[sc - 1].body, "GC", "found by the GC poll");
    assert!(h.sent[sc].at_ms <= rebooted_at + 5000 + 1000);
    assert_eq!(h.ctl.capacity_a, 16);
}

// ---------------------------------------------------------------- 5.2 run state

#[test]
fn scenario_pause_requested() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    let from = h.sent.len();
    h.core = Some(TargetKind::Pause);
    h.set_target(TargetKind::Pause);
    assert_eq!(h.bodies_from(from)[0], "FS");
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(10_000);
    assert_eq!(count(&h, from, "FS"), 1, "not repeated while paused");
    // The controller resumed by itself (e.g. its button): corrected, rate-limited.
    h.ctl.state = 0x03;
    let t0 = h.now;
    for i in 0..10 {
        h.now = t0 + i * 50;
        h.inject(&line("AT 03 01 16 0040"));
        h.ctl.state = 0x03;
    }
    let fs = times(&h, from, "FS");
    assert_eq!(fs.len(), 2, "{fs:?}");
    assert!(fs[1] >= t0 && fs[1] < t0 + 1000);
    assert!(h.bodies().iter().all(|b| *b != "FD"));
}

#[test]
fn controller_sleeping_by_itself_is_not_resumed() {
    // Local stop (button) or controller limit: only a core target change resumes it.
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.state = 0xFE;
    h.inject(&line("AT fe 01 16 0000"));
    h.advance(10_000);
    assert_eq!(count(&h, 0, "FE"), 0);
    // Change `m1-charge-control` (D4): a pause → run change alone no longer resumes; only
    // a run target marked wake does.
    h.core = Some(TargetKind::Pause);
    h.advance(2000);
    h.core = Some(RUN_16);
    h.advance(2000);
    assert_eq!(count(&h, 0, "FE"), 0, "no implicit resume on pause → run");
    h.core = Some(wake(16));
    h.advance(2000);
    assert_eq!(count(&h, 0, "FE"), 1, "resumed by the wake target");
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_controller_fault() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.state = 0x07; // no ground
    let from = h.sent.len();
    h.advance(6000);
    let fault = LinkEvent::Fault(Fault::ControllerState { state: 0x07 });
    assert!(h.has_event(fault));
    // The core closes its fault gate: still nothing is sent to the controller to clear it.
    h.core = Some(TargetKind::Pause);
    h.advance(20_000);
    for b in h.bodies_from(from) {
        assert!(
            !matches!(b, "FS" | "FE" | "FD" | "SB" | "FR"),
            "{b} during fault"
        );
    }
    assert_eq!(event_count(&h, fault), 1, "reported once");
    assert_eq!(h.ctl.state, 0x07);
    // Fault gone (vehicle unplugged): the pause target applies again.
    h.ctl.state = 0x01;
    h.advance(6000);
    assert_eq!(count(&h, from, "FS"), 1);
}

// ---------------------------------------------------------------- 5.3 polling, snapshot

#[test]
fn scenario_vehicle_plugged_in() {
    let mut h = Harness::started(FakeController::idle_v9(), None);
    h.advance(3000);
    let scheduled = h.link.next_deadline_ms();
    let from = h.sent.len();
    h.ctl.state = 0x02;
    h.inject(&line("AT 02 01 32 0000"));
    assert_eq!(h.bodies_from(from)[0], "GC", "before the next scheduled GC");
    assert_eq!(h.sent[from].at_ms, 3000);
    assert!(scheduled.is_some());
    // Then the 5 s B/C period applies.
    h.advance(10_500);
    assert_eq!(count(&h, from, "GC"), 3);
}

fn observation_times(s: &Snapshot) -> Vec<Option<u64>> {
    vec![
        s.version.as_ref().map(|o| o.observed_at_ms),
        s.state.map(|o| o.observed_at_ms),
        s.vflags.map(|o| o.observed_at_ms),
        s.elapsed_s.map(|o| o.observed_at_ms),
        s.capacity_a.map(|o| o.observed_at_ms),
        s.current_range.map(|o| o.observed_at_ms),
        s.controller_max_a.map(|o| o.observed_at_ms),
        s.cable_cap_a.map(|o| o.observed_at_ms),
        s.settings.map(|o| o.observed_at_ms),
        s.meter.map(|o| o.observed_at_ms),
        s.temperatures.map(|o| o.observed_at_ms),
    ]
}

#[test]
fn scenario_value_ages_while_the_link_is_down() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(93_000);
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    let down_at = h.now;
    let at_down = h.link.snapshot().clone();
    h.advance(60_000);
    let s = h.link.snapshot();
    assert_eq!(*s, at_down, "values and times unchanged while down");
    for (i, t) in observation_times(s).into_iter().enumerate() {
        let t = t.unwrap_or_else(|| panic!("field {i} never observed"));
        assert!(t <= down_at, "field {i} observed at {t} > {down_at}");
    }
    assert!(!s.heartbeat_available);
    assert_eq!(s.sync_generation, 1);
}

fn pp_controller() -> FakeController {
    let mut ctl = FakeController::idle_v9();
    ctl.ge_flags = 0x0040; // v9 PP auto-ampacity enabled
    ctl.pp_cable_a = Some(20);
    ctl
}

#[test]
fn scenario_cable_cap_attribution() {
    let mut h = Harness::started(pp_controller(), None);
    h.advance(31_000); // one idle `$GC` poll in state A
    let s = h.link.snapshot();
    assert_eq!(s.controller_max_a.unwrap().value, 32);
    assert_eq!(s.cable_cap_a.unwrap().value, None);
    h.ctl.state = 0x02;
    h.inject(&line("AT 02 01 20 0000"));
    let s = h.link.snapshot();
    assert_eq!(s.current_range.unwrap().value.max_a, 20, "GC re-read");
    assert_eq!(s.controller_max_a.unwrap().value, 32);
    assert_eq!(s.cable_cap_a.unwrap().value, Some(20));
    assert_eq!(s.cable_cap_a.unwrap().observed_at_ms, h.now);
    // Unplugged again: no cable limit.
    h.ctl.state = 0x01;
    h.inject(&line("AT 01 01 32 0000"));
    let s = h.link.snapshot();
    assert_eq!(s.controller_max_a.unwrap().value, 32);
    assert_eq!(s.cable_cap_a.unwrap().value, None);
}

/// The controller lowers its maximum to a weaker cable only: what it leaves, the cable carries.
#[test]
fn a_cable_that_lowers_nothing_carries_at_least_the_maximum() {
    let mut ctl = pp_controller();
    ctl.pp_cable_a = Some(32);
    let mut h = Harness::started(ctl, None);
    h.advance(31_000);
    assert_eq!(h.link.snapshot().cable_at_least_a, None, "no cable");
    h.ctl.state = 0x02;
    h.inject(&line("AT 02 01 20 0100"));
    assert_eq!(h.link.snapshot().cable_at_least_a, Some(32));
    assert_eq!(h.link.snapshot().cable_cap_a.unwrap().value, None);
    // Asleep with the vehicle connected: the same cable.
    h.ctl.state = 0xFE;
    h.inject(&line("AT fe 02 20 0100"));
    assert_eq!(h.link.snapshot().cable_at_least_a, Some(32));
    // Unplugged asleep: the next cable is not known yet.
    h.inject(&line("AT fe 02 20 0000"));
    assert_eq!(h.link.snapshot().cable_at_least_a, None);
    // A weaker cable is a cap, and no lower bound.
    h.ctl.pp_cable_a = Some(20);
    h.ctl.state = 0x01;
    h.inject(&line("AT 01 01 32 0000"));
    h.ctl.state = 0x02;
    h.inject(&line("AT 02 01 20 0100"));
    assert_eq!(h.link.snapshot().cable_at_least_a, None);
    assert_eq!(h.link.snapshot().cable_cap_a.unwrap().value, Some(20));
}

/// Asleep, `$GC` gives the maximum of the controller again: after a pause that Nova did not see
/// begin, it says nothing of the 20 A cable.
#[test]
fn a_pause_seen_late_never_vouches_for_a_weaker_cable() {
    for link_lost in [false, true] {
        let mut h = Harness::started(pp_controller(), None);
        h.advance(31_000);
        h.ctl.state = 0x02;
        h.ctl.awake_state = 0x02;
        h.inject(&line("AT 02 02 20 0100"));
        assert_eq!(h.link.snapshot().cable_cap_a.unwrap().value, Some(20));
        // The `$AT` of the pause is lost, alone or with the link.
        h.ctl.state = 0xFE;
        if link_lost {
            h.ctl.mute = true;
            h.advance(60_000);
            h.ctl.mute = false;
        }
        let mut unlowered = false;
        for _ in 0..1_200 {
            h.advance(50);
            let s = h.link.snapshot();
            unlowered |= s.current_range.unwrap().value.max_a == 32;
            if s.state.unwrap().value == 0xFE {
                assert_eq!(s.cable_at_least_a, None, "link lost: {link_lost}");
            }
        }
        assert!(unlowered, "a `$GC` was read asleep");
        assert_eq!(h.link.snapshot().state.unwrap().value, 0xFE);
    }
}

/// Unseen, the cable may change: while the link is down, and while the controller is switched off
/// (0xFF), whose vehicle flag does not move.
#[test]
fn a_cable_is_forgotten_when_it_may_change_unseen() {
    let plugged = || {
        let mut ctl = pp_controller();
        ctl.pp_cable_a = Some(32);
        let mut h = Harness::started(ctl, None);
        h.advance(31_000);
        h.ctl.state = 0x02;
        h.ctl.awake_state = 0x02;
        h.inject(&line("AT 02 02 20 0100"));
        h.ctl.state = 0xFE;
        h.inject(&line("AT fe 02 20 0100"));
        assert_eq!(h.link.snapshot().cable_at_least_a, Some(32));
        h
    };
    let mut h = plugged();
    h.ctl.mute = true;
    h.advance(60_000);
    h.ctl.pp_cable_a = Some(20);
    h.ctl.mute = false;
    h.advance(60_000);
    assert_eq!(h.link.snapshot().state.unwrap().value, 0xFE);
    assert_eq!(h.link.snapshot().cable_at_least_a, None, "link lost");

    let mut h = plugged();
    h.inject(&line("AT ff 02 20 0100"));
    assert_eq!(h.link.snapshot().cable_at_least_a, None, "switched off");
    h.inject(&line("AT fe 02 20 0100"));
    assert_eq!(h.link.snapshot().cable_at_least_a, None, "asleep again");
}

#[test]
fn cable_cap_not_attributed_without_pp() {
    let mut ctl = pp_controller();
    ctl.ge_flags = 0; // PP compiled in but off: the controller does not clamp
    let mut h = Harness::started(ctl, None);
    h.advance(31_000);
    h.ctl.state = 0x02;
    h.ctl.eeprom_max_a = 20; // a lower maximum is the controller's, not a cable's
    h.inject(&line("AT 02 01 20 0000"));
    let s = h.link.snapshot();
    assert_eq!(s.controller_max_a.unwrap().value, 20);
    assert_eq!(s.cable_cap_a.unwrap().value, None);
}

#[test]
fn cable_cap_not_attributed_when_plugged_at_nova_start() {
    // Nova starts while plugged: no unplugged maximum is known, so the clamped value is
    // reported as the controller maximum (same min, label only).
    let mut ctl = pp_controller();
    ctl.state = 0x03;
    let h = Harness::started(ctl, None);
    let s = h.link.snapshot();
    assert_eq!(s.controller_max_a.unwrap().value, 20);
    assert_eq!(s.cable_cap_a.unwrap().value, None);
}

// ---------------------------------------------------------------- 5.4 variants

#[test]
fn scenario_bit_0x0040_on_each_generation() {
    let v8 = Variant::parse("8.2.3.T2");
    let v9 = Variant::parse("9.0.0.core");
    assert_eq!(Family::of(&v8), Family::V8);
    assert_eq!(Family::of(&v9), Family::V9);
    assert_eq!(auto_start_disabled(Family::V8, 0x0040), Some(true));
    assert_eq!(auto_start_disabled(Family::V8, 0x0000), Some(false));
    assert_eq!(auto_start_disabled(Family::V9, 0x0040), None);
    assert!(pp_auto_ampacity_active(&v9, 0x0040));
    assert!(!pp_auto_ampacity_active(&v9, 0x0000));
    let development = Variant::parse("D9.0.0.legacy");
    assert!(pp_auto_ampacity_active(&development, 0x0040));
    // v8.2: PP is a build property (`.T2`), never the bit.
    assert!(pp_auto_ampacity_active(&v8, 0x0000));
    assert!(!pp_auto_ampacity_active(&Variant::parse("8.2.3"), 0x0040));
    assert!(!pp_auto_ampacity_active(&Variant::Unknown, 0x0040));
    // Through the link: a non-T2 v8 with the bit set has no PP and no warning.
    let mut ctl = FakeController::idle_v9();
    ctl.version = "8.2.3";
    ctl.ge_flags = 0x0040;
    let h = Harness::started(ctl, None);
    assert_eq!(h.link.snapshot().family(), Family::V8);
    assert!(!h.link.snapshot().pp_auto_ampacity_active());
    assert!(checks_off(&h).is_empty());
}

#[test]
fn scenario_ground_check_disabled_on_the_controller() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x0008;
    let mut h = Harness::started(ctl, Some(RUN_16));
    let warning = LinkEvent::SafetyCheckDisabled(SafetyCheck::Ground);
    assert!(h.has_event(warning));
    assert_eq!(checks_off(&h), [SafetyCheck::Ground]);
    h.advance(30_000);
    assert!(h.bodies().iter().all(|b| !b.starts_with("FF")));
    assert_eq!(h.ctl.ge_flags, 0x0008, "left as is");
    // Reported again after every resync.
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert_eq!(event_count(&h, warning), 2);
}

#[test]
fn scenario_boot_lock_disabled_on_a_v9_controller() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    ctl.ge_flags = 0x2000;
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert!(h.has_event(LinkEvent::SafetyCheckDisabled(SafetyCheck::BootLock)));
    h.advance(20_000);
    // Warn only (owner decision Q2): charging goes on.
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x03, 16));
    assert_eq!(count(&h, 0, "FS"), 0);
    assert!(count(&h, 0, "SY") >= 1, "pulses go on");
}

/// A development build of generation 8 has the flag too: read as unknown, it keeps the v9 table.
#[test]
fn scenario_development_build_of_generation_8() {
    let mut ctl = FakeController::idle_v9();
    ctl.version = "D8.5.0";
    ctl.ge_flags = 0x2000;
    let h = Harness::started(ctl, None);
    assert_eq!(h.link.snapshot().variant(), Variant::Unknown);
    assert_eq!(checks_off(&h), [SafetyCheck::BootLock]);
}

#[test]
fn untested_controller_keeps_current_control() {
    let mut ctl = FakeController::charging_v9();
    ctl.version = "7.1.3";
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert!(h.has_event(LinkEvent::UntestedController));
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.ctl.capacity_a, 16);
    // D10: an old generation reads with the v8 table, which has the button.
    assert!(h.request_feature(Feature::ButtonEnable, true).is_ok());
}

#[test]
fn scenario_untested_generation_accepts_feature_change() {
    let mut ctl = FakeController::charging_v9();
    ctl.version = "10.0.0";
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert!(h.has_event(LinkEvent::UntestedController));
    assert_eq!(Family::of(&Variant::parse("10.0.0")), Family::V9);
    h.advance(2000);
    let id = h.request_feature(Feature::ButtonEnable, false).unwrap();
    h.advance(5000);
    assert_eq!(feature_done(&h), vec![FeatureOutcome::Applied]);
    let _ = id;
    // A safety check stays installer-only whatever the version.
    for on in [false, true] {
        assert_eq!(
            h.request_feature(Feature::GroundCheck, on),
            Err(Rejected::Forbidden)
        );
    }
}

#[test]
fn unparseable_version_reads_with_the_v9_table_and_accepts_features() {
    let mut ctl = FakeController::charging_v9();
    ctl.version = "banana";
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert!(h.has_event(LinkEvent::UntestedController));
    assert_eq!(h.link.snapshot().variant(), Variant::Unknown);
    assert_eq!(h.link.snapshot().family(), Family::V9);
    h.advance(2000);
    h.request_feature(Feature::ButtonEnable, false).unwrap();
    h.advance(5000);
    assert_eq!(feature_done(&h), vec![FeatureOutcome::Applied]);
}

#[test]
fn untested_version_still_reports_disabled_safety_checks() {
    let mut ctl = FakeController::charging_v9();
    ctl.version = "10.0.0";
    ctl.ge_flags = 0x0008;
    let h = Harness::started(ctl, Some(RUN_16));
    assert!(h.has_event(LinkEvent::UntestedController));
    assert!(h.has_event(LinkEvent::SafetyCheckDisabled(SafetyCheck::Ground)));
    assert_eq!(checks_off(&h), [SafetyCheck::Ground]);
}

#[test]
fn scenario_unknown_suffix_keeps_generation() {
    let mut ctl = FakeController::charging_v9();
    ctl.version = "9.0.0.weird";
    let h = Harness::started(ctl, Some(RUN_16));
    assert!(!h.has_event(LinkEvent::UntestedController));
    assert_eq!(h.link.snapshot().family(), Family::V9);
}

// ---------------------------------------------------------------- 5.5 features

fn feature_done(h: &Harness) -> Vec<FeatureOutcome> {
    h.events
        .iter()
        .filter_map(|e| match e.event {
            LinkEvent::FeatureDone { outcome, .. } => Some(outcome),
            _ => None,
        })
        .collect()
}

#[test]
fn scenario_feature_already_in_the_requested_state() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(2000);
    let from = h.sent.len();
    let id = h.request_feature(Feature::ButtonEnable, true).unwrap();
    assert_eq!(h.bodies_from(from)[0], "GE");
    assert!(h.bodies_from(from).iter().all(|b| !b.starts_with("FF")));
    assert!(h.has_event(LinkEvent::FeatureDone {
        id,
        outcome: FeatureOutcome::AlreadySet,
    }));
}

#[test]
fn scenario_feature_write_timed_out_but_was_applied() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x8000; // button disabled
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(2000);
    h.ctl.override_next("FF", Override::ReplyLost);
    let from = h.sent.len();
    let id = h.request_feature(Feature::ButtonEnable, true).unwrap();
    assert_eq!(h.bodies_from(from)[..2], ["GE", "FF B 1"]);
    h.advance(3000);
    assert_eq!(count(&h, from, "FF B 1"), 1, "not re-sent");
    let ff = index_of(&h, from, "FF B 1").unwrap();
    assert!(
        index_of(&h, ff, "GE").is_some(),
        "re-read after the timeout"
    );
    assert_eq!(feature_done(&h), [FeatureOutcome::Applied]);
    assert!(h.has_event(LinkEvent::FeatureDone {
        id,
        outcome: FeatureOutcome::Applied,
    }));
    assert_eq!(h.ctl.ge_flags, 0);
}

#[test]
fn scenario_link_down_rejects_a_feature_request() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    let sent = h.sent.len();
    assert_eq!(
        h.request_feature(Feature::ButtonEnable, true),
        Err(Rejected::LinkDown)
    );
    assert_eq!(h.sent.len(), sent, "no frame");
}

#[test]
fn feature_request_refusals() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(2000);
    let sent = h.sent.len();
    // "Safety check without an installer command": neither off nor on, nor the boot lock.
    for feature in [
        Feature::BootLock,
        Feature::DiodeCheck,
        Feature::GfiSelfTest,
        Feature::GroundCheck,
        Feature::StuckRelayCheck,
        Feature::TempCheck,
        Feature::VentRequired,
        Feature::OverCurrentCheck,
        Feature::ZeroCrossingRelay,
    ] {
        for on in [false, true] {
            assert_eq!(h.request_feature(feature, on), Err(Rejected::Forbidden));
        }
    }
    assert_eq!(h.sent.len(), sent);
    // One request at a time.
    h.ctl.override_next("GE", Override::Mute);
    h.request_feature(Feature::ButtonEnable, false).unwrap();
    assert_eq!(
        h.request_feature(Feature::ButtonEnable, true),
        Err(Rejected::Busy)
    );
    // While syncing.
    let ab = h.ctl.reboot(h.now, 0x03);
    h.ctl.override_next("GV", Override::Mute);
    h.inject(&ab);
    assert_eq!(
        feature_done(&h),
        [FeatureOutcome::Failed],
        "cancelled by $AB"
    );
    assert_eq!(
        h.request_feature(Feature::ButtonEnable, true),
        Err(Rejected::NotSynced)
    );
}

#[test]
fn feature_write_gives_up_after_three_attempts() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x8000; // button disabled
    for _ in 0..3 {
        ctl.override_next("FF", Override::Ok("")); // acknowledged, never applied
    }
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(2000);
    let from = h.sent.len();
    h.request_feature(Feature::ButtonEnable, true).unwrap();
    assert_eq!(count(&h, from, "FF B 1"), 3);
    assert_eq!(count(&h, from, "GE"), 4, "a GE before and after each FF");
    assert_eq!(feature_done(&h), [FeatureOutcome::NotFollowed]);
}

#[test]
fn feature_letter_not_compiled_in() {
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags = 0x8000; // button disabled
    ctl.absent = vec!["FF"];
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(2000);
    let from = h.sent.len();
    h.request_feature(Feature::ButtonEnable, true).unwrap();
    h.advance(5000);
    assert_eq!(count(&h, from, "FF B 1"), 2, "final at the second refusal");
    assert_eq!(count(&h, from, "GE"), 2, "a GE before each FF");
    assert_eq!(feature_done(&h), [FeatureOutcome::WriteRefused]);
    assert_eq!(h.link.health(), Health::Up);
}

// ---- how a refused, a lost and an unfollowed write end (change `m3-restart-without-button`)

/// `$FF B 0` on a controller that answers its `$FF` with `answers` first, then as `button` does.
/// Returns the outcomes and the number of `$FF` sent.
fn take_the_button(button: FrontButton, answers: &[Override]) -> (Vec<FeatureOutcome>, usize) {
    let mut ctl = FakeController::charging_v9();
    ctl.button = button;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(2000);
    for answer in answers {
        h.ctl.override_next("FF", answer.clone());
    }
    let from = h.sent.len();
    h.request_feature(Feature::ButtonEnable, false).unwrap();
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    (feature_done(&h), count(&h, from, "FF B 0"))
}

#[test]
fn scenario_write_refused() {
    let refused = (vec![FeatureOutcome::WriteRefused], 2);
    assert_eq!(take_the_button(FrontButton::Absent, &[]), refused);
}

#[test]
fn scenario_reading_refused() {
    let mut ctl = FakeController::charging_v9();
    ctl.button = FrontButton::Absent;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(2000);
    let from = h.sent.len();
    h.ctl.override_next("GE", Override::Nk(""));
    h.request_feature(Feature::ButtonEnable, false).unwrap();
    h.advance(20_000);
    assert_eq!(feature_done(&h), [FeatureOutcome::RejectedByController]);
    assert_eq!(count(&h, from, "FF B 0"), 0);
}

/// Neither silence nor an answer without its sequence id tells what the controller does.
#[test]
fn scenario_no_answer_to_any_write() {
    let failed = (vec![FeatureOutcome::Failed], 3);
    for lost in [Override::Mute, Override::BareNak, Override::Corrupt] {
        let answers = [lost.clone(), lost.clone(), lost];
        for button in [FrontButton::Kept, FrontButton::Absent] {
            assert_eq!(take_the_button(button, &answers), failed, "{answers:?}");
        }
    }
}

#[test]
fn scenario_refused_after_a_lost_answer() {
    for lost in [Override::Mute, Override::BareNak] {
        assert_eq!(
            take_the_button(FrontButton::Absent, std::slice::from_ref(&lost)),
            (vec![FeatureOutcome::WriteRefused], 3),
            "{lost:?}"
        );
    }
}

/// A damaged `$FF B 0` that passes the XOR, refused by a controller that has the button.
#[test]
fn scenario_one_false_refusal() {
    assert_eq!(
        take_the_button(FrontButton::Obeys, &[Override::Nk("")]),
        (vec![FeatureOutcome::Applied], 2)
    );
    assert_eq!(
        take_the_button(FrontButton::Kept, &[Override::Nk("")]),
        (vec![FeatureOutcome::NotFollowed], 3)
    );
    let mute = Override::Mute;
    assert_eq!(
        take_the_button(FrontButton::Kept, &[Override::Nk(""), mute.clone(), mute]),
        (vec![FeatureOutcome::Failed], 3)
    );
}

/// An `$OK` proves that the letter is compiled in, before or after a refusal.
#[test]
fn scenario_refused_and_acknowledged() {
    for acknowledged in 0..2 {
        let mut answers = [Override::Nk(""), Override::Nk(""), Override::Nk("")];
        answers[acknowledged] = Override::Ok("");
        assert_eq!(
            take_the_button(FrontButton::Kept, &answers),
            (vec![FeatureOutcome::NotFollowed], 3),
            "{answers:?}"
        );
    }
}

/// One `$OK` among the three is enough: the controller took the write and does not follow.
#[test]
fn one_acknowledged_write_that_is_not_followed_is_a_verdict() {
    for acknowledged in 0..3 {
        let mut answers = [Override::Mute, Override::Mute, Override::Mute];
        answers[acknowledged] = Override::Ok("");
        assert_eq!(
            take_the_button(FrontButton::Kept, &answers),
            (vec![FeatureOutcome::NotFollowed], 3),
            "{answers:?}"
        );
    }
}
