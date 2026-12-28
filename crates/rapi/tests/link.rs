//! Scenarios of `specs/rapi-link/spec.md` (change `m1-rapi-link-and-constraints`), groups
//! 3 and 4 of its tasks. Every emitted frame is also checked against the spec's safety
//! invariants by the harness (`link_support::Harness::check_invariants`).
mod link_support;

use link_support::{
    hold_gg_then, line, without_boot_notice, FakeController, FrameHook, Harness, Override,
};
use rapi::link::{
    BootLockRefusal, CommandKind, ConsoleLimits, FailReason, Fault, Health, LinkConfig, LinkEvent,
    Start, TargetKind,
};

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

fn index_of(h: &Harness, from: usize, body: &str) -> Option<usize> {
    h.sent[from..]
        .iter()
        .position(|s| s.body == body)
        .map(|i| i + from)
}

fn count(h: &Harness, from: usize, body: &str) -> usize {
    h.sent[from..].iter().filter(|s| s.body == body).count()
}

fn next_seq(seq: u8) -> u8 {
    if seq == 0xFF {
        1
    } else {
        seq + 1
    }
}

/// The nominal 230000 mV is a controller default: sent as 229999 (change `m2-grid-voltage`).
const RESYNC: [&str; 6] = ["GV", "GY", "SV 229999", "GE", "GC", "GS"];

// ---------------------------------------------------------------- 3.1 harness

#[test]
fn harness_runs_a_full_resync_and_applies_the_target() {
    let h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    assert_eq!(h.bodies()[..6], RESYNC);
    assert_eq!(h.link.health(), Health::Up);
    assert!(h.has_event(LinkEvent::Synced { generation: 1 }));
    // The core answers `Synced` with its target; at most one poll goes first.
    assert!(h.bodies()[6..8].contains(&"SC 16 V"), "{:?}", h.bodies());
    assert_eq!(h.ctl.capacity_a, 16);
}

// ---------------------------------------------------------------- 3.2 transport

#[test]
fn scenario_second_command_waits() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.override_next("GS", Override::Mute);
    let from = h.sent.len();
    h.advance(6000);
    let gs = index_of(&h, from, "GS").expect("GS polled");
    let next = &h.sent[gs + 1];
    assert!(
        next.at_ms >= h.sent[gs].at_ms + 2000,
        "{} sent while GS was pending",
        next.body
    );
    // Meanwhile the 1 s `$GG` poll became due and waited.
    assert!(h.sent[gs + 1..].iter().any(|s| s.body == "GG"));
}

#[test]
fn scenario_retry_uses_a_new_sequence_id() {
    let mut ctl = FakeController::idle_v9();
    ctl.override_next("GS", Override::Mute);
    let mut h = Harness::started(ctl, None);
    let first = index_of(&h, 0, "GS").unwrap();
    assert_eq!(h.sent.len(), first + 1, "nothing sent while GS pending");
    h.advance(2000);
    let retry = &h.sent[first + 1];
    assert_eq!(retry.body, "GS");
    assert_eq!(retry.at_ms, 2000);
    assert_eq!(retry.seq, next_seq(h.sent[first].seq));
}

#[test]
fn scenario_late_reply_to_an_abandoned_attempt() {
    let mut ctl = FakeController::idle_v9();
    ctl.override_next("GS", Override::Mute);
    ctl.override_next("GS", Override::Mute);
    let mut h = Harness::started(ctl, None);
    h.advance(2000);
    let old = h.sent[h.sent.len() - 2].seq;
    let pending = h.sent.last().unwrap().clone();
    assert_eq!(pending.body, "GS");
    h.advance(100);
    let sent_before = h.sent.len();
    h.inject(&line(&format!("OK 01 0 01 0000 :{old:02X}")));
    assert_eq!(h.link.counters().stale_replies, 1);
    assert_eq!(h.sent.len(), sent_before, "GS stays pending");
    assert_eq!(h.link.health(), Health::Syncing);
    h.inject(&line(&format!("OK 01 0 01 0000 :{:02X}", pending.seq)));
    assert_eq!(h.link.health(), Health::Up);
}

#[test]
fn scenario_bare_nak_on_a_current_command() {
    let mut ctl = FakeController::charging_v9();
    ctl.override_next("SC", Override::BareNak);
    let h = Harness::started(ctl, Some(RUN_16));
    let first = index_of(&h, 0, "SC 16 V").unwrap();
    let second = &h.sent[first + 1];
    assert_eq!(second.body, "SC 16 V", "re-sent at once");
    assert_ne!(second.seq, h.sent[first].seq);
    assert_eq!(h.link.health(), Health::Up);
}

#[test]
fn scenario_decrease_during_a_retry_window() {
    let mut h = Harness::started(FakeController::charging_v9(), None);
    h.ctl.override_next("SC", Override::Mute);
    h.set_target(RUN_16);
    let first = h.sent.len() - 1;
    assert_eq!(h.sent[first].body, "SC 16 V");
    h.advance(1500);
    h.set_target(run(10));
    h.advance(600);
    assert_eq!(h.sent[first + 1].body, "SC 10 V");
    assert_eq!(h.sent[first + 1].at_ms, 2000);
    assert_eq!(count(&h, first + 1, "SC 16 V"), 0);
}

/// Safety re-pass of `m1-debug-console` (2026-12-14): the controller ran `$SC 32 V` but its
/// reply was lost, and the target returns to the 10 A applied before. Nova's own current
/// and the controller's capacity count as unknown after the failed attempt, so `$SC 10 V`
/// goes out at once as a decrease, before the pulse that fell due meanwhile, instead of
/// matching the old applied value and leaving the controller at 32 A until the next
/// capacity reading.
#[test]
fn scenario_decrease_during_a_retry_window_back_to_the_applied_value() {
    let mut h = Harness::started(FakeController::charging_v9(), None);
    h.set_target(run(10));
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 10);
    let exchange_ms = u64::from(h.link.config().reply_timeout_ms);
    let pulse_ms = u64::from(h.link.config().heartbeat_interval_s) * 1000 / 3;
    let last_pulse = h
        .sent
        .iter()
        .rev()
        .find(|s| s.body == "SY")
        .expect("pulsing");
    let pulse_due = last_pulse.at_ms + pulse_ms;
    h.advance((pulse_due - 1500).saturating_sub(h.now));
    h.ctl.override_next("SC", Override::ReplyLost);
    h.set_target(run(32));
    let first = h.sent.len() - 1;
    assert_eq!(h.sent[first].body, "SC 32 V");
    assert_eq!(h.ctl.capacity_a, 32, "the controller ran it");
    assert!(
        h.sent[first].at_ms + exchange_ms > pulse_due,
        "a pulse falls due before it times out"
    );
    h.advance(1000);
    let lowered_ms = h.now;
    h.set_target(run(10));
    let mut above_until = lowered_ms;
    for _ in 0..60 {
        h.advance(50);
        if h.ctl.capacity_a > 10 {
            above_until = h.now;
        }
    }
    let next = &h.sent[first + 1];
    assert_eq!(next.body, "SC 10 V", "the next frame, before the pulse");
    assert!(
        next.at_ms <= lowered_ms + exchange_ms,
        "$SC 10 V at {}",
        next.at_ms
    );
    assert!(
        above_until <= lowered_ms + exchange_ms,
        "above the lowered 10 A until {above_until}, lowered at {lowered_ms}"
    );
    assert_eq!(h.ctl.capacity_a, 10);
}

// ---------------------------------------------------------------- 3.3 link down

fn down_harness() -> (Harness, u64) {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.mute = true;
    let cut = h.now;
    h.advance(10_000);
    (h, cut)
}

#[test]
fn scenario_all_attempts_time_out() {
    let (h, cut) = down_harness();
    assert_eq!(h.link.health(), Health::Down);
    let down = h.event_index(LinkEvent::Down).unwrap();
    // One exchange more if a display command was among them (change `m4-controller-display`, D3).
    let display_ms = 2000 * u64::from(link_support::display_flood_binary());
    assert!(h.events[down].at_ms <= cut + 3 * 2000 + 1000 + display_ms);
    match h.events[down - 1].event {
        LinkEvent::CommandFailed { reason, .. } => assert_eq!(reason, FailReason::Timeout),
        ref other => panic!("expected CommandFailed, got {other:?}"),
    }
    // While down: only `$GV` probes, 5000 ms apart.
    let first_after = h.events[down].sent_before;
    let probes: Vec<u64> = h.sent[first_after..].iter().map(|s| s.at_ms).collect();
    assert!(h.bodies_from(first_after).iter().all(|b| *b == "GV"));
    assert!(probes.windows(2).all(|w| w[1] - w[0] == 5000), "{probes:?}");
    assert!(!h.link.snapshot().heartbeat_available);
}

#[test]
fn scenario_link_restored() {
    let (mut h, _) = down_harness();
    h.ctl.mute = false;
    h.ctl.override_next("GY", Override::Mute);
    let from = h.sent.len();
    h.advance_until(5000, |h| h.ctl.pending_overrides() == 0);
    assert_eq!(h.bodies_from(from), ["GV", "GY"]);
    assert_eq!(h.link.health(), Health::Syncing);
    h.advance(2000);
    assert_eq!(h.link.health(), Health::Up);
}

// ---------------------------------------------------------------- 4.1 resync

#[test]
fn scenario_heartbeat_already_configured() {
    let h = Harness::started(FakeController::charging_v9(), None);
    assert_eq!(h.bodies()[..6], RESYNC);
    assert_eq!(count(&h, 0, "SY 30 6"), 0);
    assert!(h.link.snapshot().heartbeat_available);
}

#[test]
fn scenario_heartbeat_configuration_differs() {
    let mut ctl = FakeController::idle_v9();
    ctl.hb_interval_s = 0;
    ctl.hb_fallback_a = 0;
    let h = Harness::started(ctl, None);
    assert_eq!(
        h.bodies()[..7],
        ["GV", "GY", "SY 30 6", "SV 229999", "GE", "GC", "GS"]
    );
    assert!(h.link.snapshot().heartbeat_available, "echo was 30 6");
}

#[test]
fn scenario_resync_step_fails() {
    let mut ctl = FakeController::idle_v9();
    for _ in 0..3 {
        ctl.override_next("GE", Override::Mute);
    }
    let mut h = Harness::started(ctl, None);
    h.advance(6000);
    assert_eq!(h.link.health(), Health::Down);
    assert_eq!(count(&h, 0, "GE"), 3);
    let from = h.sent.len();
    h.advance(5000);
    assert_eq!(h.bodies_from(from)[..6], RESYNC);
    assert!(h.has_event(LinkEvent::Synced { generation: 1 }));
}

#[test]
fn scenario_controller_without_heartbeat_supervision() {
    let mut ctl = FakeController::idle_v9();
    ctl.absent = vec!["GY", "SY"];
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert_eq!(h.bodies(), ["GV", "GY"]);
    assert!(!h.has_event(LinkEvent::HeartbeatUnavailable));
    h.advance(1000);
    assert_eq!(h.bodies()[2..7], ["GY", "SV 229999", "GE", "GC", "GS"]);
    assert_eq!(h.sent[2].seq, next_seq(h.sent[1].seq));
    assert!(h.has_event(LinkEvent::HeartbeatUnavailable));
    assert!(!h.has_event(LinkEvent::Down));
    assert!(!h.link.snapshot().heartbeat_available);
    h.advance(30_000);
    assert_eq!(count(&h, 0, "SY"), 0, "no pulse without heartbeat");
}

#[test]
fn scenario_controller_with_a_voltmeter_rejects_sv() {
    let mut ctl = FakeController::charging_v9();
    ctl.voltmeter = true;
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert_eq!(h.bodies()[2..4], ["SV 229999", "GE"]);
    // `$GG` reports a measured 238000 mV: not a reboot when `$SV` was rejected.
    h.advance(5000);
    assert!(count(&h, 0, "GG") >= 4);
    assert!(!h
        .events
        .iter()
        .any(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. })));
}

#[test]
fn scenario_unsupported_controller() {
    let mut ctl = FakeController::charging_v9();
    ctl.absent = vec!["GS"];
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert_eq!(h.link.health(), Health::Syncing);
    h.advance(1000);
    assert_eq!(count(&h, 0, "GS"), 2);
    assert!(h.has_event(LinkEvent::Unsupported));
    assert_eq!(h.link.health(), Health::Unsupported);
    let sent = h.sent.len();
    h.advance(60_000);
    assert_eq!(h.sent.len(), sent, "nothing sent until $AB");
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    // No target was ever accepted: the comms-loss value, then the resync.
    assert_eq!(
        h.bodies_from(sent)[..2],
        ["SC 6 V", "GV"],
        "resync restarts after $AB"
    );
}

// ---------------------------------------- A refusal during a resync is asked twice
// (change `m2-rapi-late-replies`, design D1)

/// The commands of a resync whose refusal is asked again, `$SY` after a `$GY` that differs.
const ASKED_TWICE: [&str; 6] = ["GV", "GY", "SY", "GE", "GC", "GS"];

fn is_named(body: &str, name: &str) -> bool {
    body.split(' ').next() == Some(name)
}

/// A started link whose resync command `name` gets these answers, in order. The heartbeat has to be
/// configured, so that `$SY <i> 6` is sent.
fn resync_with(name: &'static str, answers: &[Override]) -> Harness {
    let mut ctl = FakeController::idle_v9();
    ctl.hb_interval_s = 0;
    for answer in answers {
        ctl.override_next(name, answer.clone());
    }
    Harness::started(ctl, None)
}

/// The refusal of the last frame sent was a first one, received now: nothing is sent for 1000 ms
/// and the next deadline is the time of the repeat (a deadline of "now" with nothing to send would
/// make the runtime spin). Ends just after the repeat, whose index it returns.
fn assert_repeated_after_the_wait(h: &mut Harness) -> usize {
    let refused_ms = h.now;
    let refused = h.sent.last().expect("a frame").clone();
    let repeat = h.sent.len();
    for wait_ms in [0, 1, 499, 499] {
        h.advance(wait_ms);
        assert_eq!(h.sent.len(), repeat, "{} at {}", refused.body, h.now);
        assert_eq!(h.link.health(), Health::Syncing, "{}", refused.body);
        assert_eq!(h.link.next_deadline_ms(), Some(refused_ms + 1000));
    }
    h.advance(1);
    assert_eq!(h.now, refused_ms + 1000);
    let sent = &h.sent[repeat];
    assert_eq!((sent.at_ms, &sent.body), (h.now, &refused.body));
    assert_eq!(sent.seq, next_seq(refused.seq));
    repeat
}

#[test]
fn one_refusal_of_a_resync_command_is_asked_again_after_1000_ms() {
    for name in ASKED_TWICE {
        let mut h = resync_with(name, &[Override::Nk("")]);
        assert!(is_named(&h.sent.last().unwrap().body, name), "{name}");
        assert_repeated_after_the_wait(&mut h);
        assert_eq!(h.link.health(), Health::Up, "{name}");
        assert!(h.link.snapshot().heartbeat_available, "{name}");
        assert!(!h.has_event(LinkEvent::Unsupported), "{name}");
        assert!(!h.has_event(LinkEvent::HeartbeatUnavailable), "{name}");
    }
}

#[test]
fn two_refusals_of_a_resync_command_are_final() {
    for name in ASKED_TWICE {
        let mut h = resync_with(name, &[Override::Nk(""), Override::Nk("")]);
        let repeat = assert_repeated_after_the_wait(&mut h);
        if matches!(name, "GY" | "SY") {
            assert!(h.has_event(LinkEvent::HeartbeatUnavailable), "{name}");
            assert!(!h.link.snapshot().heartbeat_available, "{name}");
            assert_eq!(h.sent[repeat + 1].body, "SV 229999", "{name}");
            assert_eq!(h.link.health(), Health::Up, "{name}");
        } else {
            assert!(h.has_event(LinkEvent::Unsupported), "{name}");
            assert_eq!(h.link.health(), Health::Unsupported, "{name}");
            h.advance(60_000);
            assert_eq!(h.sent.len(), repeat + 1, "{name}: silent until $AB");
        }
    }
}

/// The first refusal belongs to its step only.
#[test]
fn a_refusal_of_the_next_resync_step_is_a_first_one() {
    for pair in ASKED_TWICE.windows(2) {
        let mut h = resync_with(pair[0], &[Override::Nk("")]);
        h.ctl.override_next(pair[1], Override::Nk(""));
        assert_repeated_after_the_wait(&mut h);
        assert!(is_named(&h.sent.last().unwrap().body, pair[1]), "{pair:?}");
        assert_repeated_after_the_wait(&mut h);
        assert_eq!(h.link.health(), Health::Up, "{pair:?}");
        assert!(h.link.snapshot().heartbeat_available, "{pair:?}");
    }
}

/// The refused `$SV` of the previous Nova has the id of the third `$GV` of the new one; the `$AB`
/// is lost, otherwise the resync starts again with other ids.
#[test]
fn scenario_late_refusal_of_the_previous_nova() {
    let mut ctl = FakeController::charging_v9();
    ctl.override_next("SV", Override::Nk(""));
    let mut h = Harness::new(LinkConfig::default(), ctl);
    h.before_frame = Some(("SV", FrameHook::PowerOn));
    h.start();
    let sv = h.sent.last().unwrap().clone();
    assert_eq!((sv.body.as_str(), sv.seq), ("SV 229999", 3));
    h.restart_nova();
    h.advance(4500);
    let gv = h.sent.last().unwrap().clone();
    assert_eq!((gv.body.as_str(), gv.seq), ("GV", sv.seq));
    let answers = h.ctl.finish_boot(h.now, false);
    for answer in without_boot_notice(&answers).split_inclusive(|b| *b == b'\r') {
        h.inject(answer);
    }
    assert_repeated_after_the_wait(&mut h);
    assert_eq!(h.link.health(), Health::Up);
    assert!(!h.has_event(LinkEvent::Unsupported));
}

/// One line at a time, the runtime taking its next frame after each: in one chunk, the link would
/// drop the last two without any wait.
#[test]
fn scenario_burst_of_late_refusals() {
    for name in ["GV", "GY"] {
        let mut h = resync_with(name, &[Override::Mute]);
        let first = h.sent.last().unwrap().clone();
        assert_eq!(first.body, name);
        h.advance(100);
        // The controller answers nothing of its own before the end of the burst.
        h.ctl.mute = true;
        let refused_ms = h.now;
        let sent = h.sent.len();
        for seq in first.seq..first.seq + 3 {
            h.inject(&line(&format!("NK :{seq:02X}")));
            assert_eq!(h.link.health(), Health::Syncing, "{name} {seq}");
            h.advance(200);
        }
        assert_eq!(h.sent.len(), sent, "{name}");
        assert_eq!(h.link.counters().unsolicited_replies, 2, "{name}");
        h.ctl.mute = false;
        h.advance(refused_ms + 1000 - h.now);
        let repeat = &h.sent[sent];
        assert_eq!((repeat.at_ms, repeat.body.as_str()), (h.now, name));
        assert_eq!(repeat.seq, next_seq(first.seq));
        assert_eq!(h.link.health(), Health::Up, "{name}");
        assert!(h.link.snapshot().heartbeat_available, "{name}");
        assert!(!h.has_event(LinkEvent::Unsupported), "{name}");
    }
}

#[test]
fn scenario_refusals_with_something_in_between() {
    let between = [Override::Mute, Override::BareNak, Override::Ok("garbage")];
    for (name, between) in ASKED_TWICE
        .iter()
        .flat_map(|name| between.iter().map(move |b| (*name, b)))
        // An unreadable `$OK` ends the `$SY` step.
        .filter(|(name, b)| !(*name == "SY" && matches!(b, Override::Ok(_))))
    {
        let mut h = resync_with(name, &[Override::Nk(""), between.clone(), Override::Nk("")]);
        let repeat = assert_repeated_after_the_wait(&mut h);
        // The usual retry, with no second wait.
        h.advance(2000);
        let again = &h.sent[repeat + 1];
        assert!(is_named(&again.body, name), "{name}, {between:?}");
        let retry_ms = if matches!(between, Override::Mute) {
            2000
        } else {
            0
        };
        assert_eq!(again.at_ms, h.sent[repeat].at_ms + retry_ms);
        let end = match name {
            "GY" | "SY" => LinkEvent::HeartbeatUnavailable,
            _ => LinkEvent::Unsupported,
        };
        assert!(h.has_event(end), "{name}, {between:?}");
    }
}

#[test]
fn scenario_refused_probe() {
    let (mut h, _) = down_harness();
    h.ctl.mute = false;
    h.ctl.override_next("GV", Override::Nk(""));
    h.advance_until(5000, |h| h.ctl.pending_overrides() == 0);
    assert_eq!(h.link.health(), Health::Syncing);
    let repeat = assert_repeated_after_the_wait(&mut h);
    assert_eq!(h.sent[repeat].body, "GV");
    assert_eq!(h.link.health(), Health::Up);
}

/// Design "Failure modes", "Refusal, then silence".
#[test]
fn a_link_down_forgets_the_first_refusal() {
    let mut h = resync_with("GE", &[Override::Nk("")]);
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    assert_eq!(count(&h, 0, "GE"), 4, "refused, then three without answer");
    h.ctl.mute = false;
    h.ctl.override_next("GV", Override::Nk(""));
    h.advance_until(6000, |h| h.ctl.pending_overrides() == 0);
    assert_repeated_after_the_wait(&mut h);
    assert_eq!(h.link.health(), Health::Up);
    assert!(!h.has_event(LinkEvent::Unsupported));
}

#[test]
fn scenario_reboot_while_the_repeat_waits() {
    for name in ASKED_TWICE {
        let mut h = resync_with(name, &[Override::Nk("")]);
        h.advance(300);
        let from = h.sent.len();
        h.ctl.override_next("GV", Override::Nk(""));
        let ab = h.ctl.reboot(h.now, 0x01);
        h.inject(&ab);
        assert_eq!(h.bodies_from(from), ["SC 6 V", "GV"], "{name}: at once");
        assert_repeated_after_the_wait(&mut h);
        assert_eq!(h.link.health(), Health::Up, "{name}");
        assert!(!h.has_event(LinkEvent::Unsupported), "{name}");
    }
}

/// Design "Failure modes", "`$AT 00` during the 1 s": the wait goes on, and the `$GS` answered after
/// that boot report shows a reboot whose `$AB` was lost.
#[test]
fn boot_report_while_the_repeat_waits() {
    let mut h = resync_with("GS", &[Override::Nk("")]);
    let refused = h.sent.len();
    h.advance(300);
    h.inject(&line("AT 00 01 16 4000"));
    assert_eq!(h.link.next_deadline_ms(), Some(1000));
    h.advance(699);
    assert_eq!(h.sent.len(), refused, "no frame before 1000 ms");
    h.ctl.override_next("GV", Override::Nk(""));
    h.advance(1);
    assert_eq!(h.bodies_from(refused), ["GS", "SC 6 V", "GV"]);
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
    assert_repeated_after_the_wait(&mut h);
    assert_eq!(h.link.health(), Health::Up);
    assert!(!h.has_event(LinkEvent::Unsupported));
}

// ---------------------------------------------------------------- 4.2 $AB

#[test]
fn scenario_reboot_while_a_command_is_pending() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(2000, |h| h.ctl.pending_overrides() == 0);
    assert_eq!(h.sent.last().unwrap().body, "GG");
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert!(h.has_event(LinkEvent::CommandFailed {
        command: CommandKind::GetMeter,
        reason: FailReason::ControllerRebooted,
    }));
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: false }));
    assert_eq!(h.bodies_from(from)[..2], ["SC 16 V", "GV"]);
}

#[test]
fn scenario_boot_lock_disabled_and_controller_reboots_during_charge() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(run(10)));
    h.advance(3000);
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    assert_eq!(
        h.ctl.capacity_a, 32,
        "controller back at its EEPROM maximum"
    );
    h.inject(&ab);
    assert_eq!(h.bodies_from(from)[..2], ["SC 10 V", "GV"]);
}

#[test]
fn scenario_controller_reboot_while_the_link_is_down() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(3000);
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    h.ctl.mute = false;
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    assert_eq!(h.ctl.capacity_a, 32);
    h.inject(&ab);
    // Nova cannot vouch for the 16 A target while down: comms-loss value only (D8).
    assert_eq!(h.bodies_from(from)[..2], ["SC 6 V", "GV"]);
    h.advance(3000);
    assert_eq!(h.link.health(), Health::Up);
    assert!(h.bodies_from(from).contains(&"SC 16 V"));
    assert_eq!(h.ctl.capacity_a, 16);
}

#[test]
fn controller_reboot_with_a_stale_target_resends_the_comms_loss_value() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(3000);
    // Core stalls: the 16 A target is older than the 10 s TTL.
    h.core = None;
    h.advance(11_000);
    assert_eq!(h.link.health(), Health::Up);
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    assert_eq!(h.bodies_from(from)[..2], ["SC 6 V", "GV"]);
}

/// Spec "Controller reboot is handled immediately" and "Retries of control commands use the current
/// target" (change `m2-session-limits`, task 1.10): the first re-send went out while the link was
/// synced, its retry does not.
#[test]
fn scenario_re_send_after_a_reboot_gets_no_answer() {
    let failures = [Override::Mute, Override::ReplyLost, Override::BareNak];
    for (failure, notified) in failures.iter().flat_map(|f| [(f, true), (f, false)]) {
        let mut ctl = FakeController::charging_v9();
        ctl.boot_lock_enabled = false;
        let mut h = Harness::started(ctl, Some(run(32)));
        h.advance(3000);
        for _ in 0..2 {
            h.ctl.override_next("SC", failure.clone());
        }
        let from = h.sent.len();
        let ab = h.ctl.reboot(h.now, 0x03);
        if notified {
            h.inject(&ab);
        }
        // The link takes the lower target of the core once synced again.
        h.core = Some(run(10));
        h.advance(6000);
        let at = index_of(&h, from, "SC 32 V").expect("re-sent");
        let after = h.bodies_from(at);
        assert_eq!(
            after[..4],
            ["SC 32 V", "SC 6 V", "SC 6 V", "GV"],
            "{failure:?}, notified: {notified}"
        );
        assert_eq!((h.link.health(), h.ctl.capacity_a), (Health::Up, 10));
    }
}

/// Nova runs at `target_a` within a cap of the same value. The controller reboots to its 32 A
/// maximum, and in the turn that learns of it, by `$AB` or by the voltage of a `$GG`, the permitted
/// current becomes `permitted_ma` and the core wants `core`. Returns the index of the first frame
/// after that.
fn cap_changes_as_nova_learns_of_a_reboot(
    notified: bool,
    target_a: u8,
    permitted_ma: u32,
    core: TargetKind,
) -> (Harness, usize) {
    let decide = |h: &mut Harness, permitted_ma, core| {
        h.set_console_limits(ConsoleLimits {
            permitted_ma,
            ..h.console_limits
        });
        h.core = Some(core);
    };
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::new(LinkConfig::default(), ctl);
    decide(&mut h, u32::from(target_a) * 1000, run(target_a));
    h.start();
    h.advance(3000);
    assert_eq!(h.ctl.capacity_a, target_a);
    if notified {
        let ab = h.ctl.reboot(h.now, 0x03);
        h.receive(&ab);
        decide(&mut h, permitted_ma, core);
        h.pump();
    } else {
        assert!(hold_gg_then(&mut h, |h| {
            let _lost = h.ctl.reboot(h.now, 0x03);
            decide(h, permitted_ma, core);
        }));
    }
    let lost_notice = !notified;
    let learned = h.event_index(LinkEvent::ControllerRebooted { lost_notice });
    let from = h.events[learned.expect("reboot detected")].sent_before;
    h.advance(1000);
    (h, from)
}

#[test]
fn scenario_permitted_current_falls_in_the_turn_that_learns_of_the_reboot() {
    for notified in [true, false] {
        let (h, from) = cap_changes_as_nova_learns_of_a_reboot(notified, 32, 20_000, run(20));
        assert_eq!(h.bodies_from(from)[..2], ["SC 20 V", "GV"], "{notified}");
        assert_eq!((h.link.health(), h.ctl.capacity_a), (Health::Up, 20));
    }
}

#[test]
fn scenario_permitted_current_falls_under_the_minimum_in_that_turn() {
    for notified in [true, false] {
        let (h, from) = cap_changes_as_nova_learns_of_a_reboot(notified, 32, 0, TargetKind::Pause);
        assert_eq!(h.bodies_from(from)[..2], ["SC 6 V", "GV"], "{notified}");
        let gs = index_of(&h, from, "GS").expect("the resync GS");
        let fs = index_of(&h, from, "FS").expect("the pause");
        assert!(gs < fs, "{:?}", h.bodies_from(from));
        assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 6));
    }
}

#[test]
fn scenario_permitted_current_rises_in_that_turn() {
    for notified in [true, false] {
        let (h, from) = cap_changes_as_nova_learns_of_a_reboot(notified, 16, 32_000, run(32));
        assert_eq!(h.bodies_from(from)[..2], ["SC 16 V", "GV"], "{notified}");
        let resynced = h.event_index(LinkEvent::Synced { generation: 2 });
        let resynced = h.events[resynced.expect("resynced")].sent_before;
        let raised = index_of(&h, from, "SC 32 V").expect("the new target");
        assert!(raised >= resynced, "{:?}", h.bodies_from(from));
        assert_eq!(h.ctl.capacity_a, 32);
    }
}

#[test]
fn a_failed_fs_after_a_reboot_is_retried() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    let from = h.sent.len();
    h.ctl.override_next("FS", Override::Mute);
    h.ctl.override_next("SC", Override::Mute);
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    h.advance(5000);
    let frames = ["FS", "FS", "SC 6 V", "SC 6 V", "GV"];
    assert_eq!(h.bodies_from(from)[..5], frames);
}

/// Scenario "Reboot with a pause target" (change `m1-charge-control`).
#[test]
fn scenario_reboot_with_a_pause_target() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    h.ctl.mute = false;
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    // Safety review 6.6 item 2: the reboot reset the current to the EEPROM maximum.
    assert_eq!(h.bodies_from(from)[..3], ["FS", "SC 6 V", "GV"]);
    assert_eq!(h.ctl.capacity_a, 6);
}

#[test]
fn scenario_post_failure_at_boot() {
    let mut h = Harness::started(FakeController::idle_v9(), None);
    let from = h.sent.len();
    h.ctl.override_next("GV", Override::Mute);
    h.inject(&line("AB 08 9.0.0.core"));
    assert!(h.has_event(LinkEvent::Fault(Fault::PostFailed { postcode: 0x08 })));
    // No target in force: the comms-loss value, never `$FS`/`$FE`.
    assert_eq!(h.bodies_from(from), ["SC 6 V", "GV"]);
    assert_eq!(h.link.health(), Health::Syncing);
}

/// Safety review of task 6.6: `$FS` would turn the POST failure (0x08, stuck relay) into
/// sleeping, i.e. clear the fault by RAPI.
#[test]
fn scenario_post_failure_with_a_pause_target() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE, "paused");
    let from = h.sent.len();
    let ab = h.ctl.reboot_with_postcode(h.now, 0x03, 0x08);
    h.inject(&ab);
    assert!(h.has_event(LinkEvent::Fault(Fault::PostFailed { postcode: 0x08 })));
    assert_eq!(h.bodies_from(from)[..2], ["SC 6 V", "GV"]);
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    let control = ["FS", "FE", "SB"];
    assert!(
        h.bodies_from(from).iter().all(|b| !control.contains(b)),
        "{:?}",
        h.bodies_from(from)
    );
    assert_eq!(h.ctl.state, 0x08, "fault not cleared");
}

#[test]
fn reboot_with_no_target_resends_the_comms_loss_current() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    // Nova just started: synced, no target from the core yet.
    let mut h = Harness::started(ctl, None);
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    assert_eq!(h.ctl.capacity_a, 32, "EEPROM maximum, boot lock off");
    h.inject(&ab);
    assert_eq!(h.bodies_from(from)[..2], ["SC 6 V", "GV"]);
    assert_eq!(h.ctl.capacity_a, 6);
}

/// Safety review of task 6.6 (F1): `$AB` proves the RX direction works, so failures
/// before it do not count against the re-send.
#[test]
fn reboot_notice_resets_the_failure_count() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.mute = true;
    let from = h.sent.len();
    // Two attempts timed out, the third is in flight: 2 consecutive failures.
    h.advance_until(10_000, |h| h.sent.len() == from + 3);
    let at_ab = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    // The re-send reached a controller that did not read it.
    assert_eq!(h.bodies_from(at_ab), ["SC 16 V"]);
    h.ctl.mute = false;
    h.advance(5000);
    assert!(!h.has_event(LinkEvent::Down));
    assert_eq!(h.bodies_from(at_ab)[..3], ["SC 16 V", "SC 6 V", "GV"]);
    assert_eq!(h.link.health(), Health::Up);
}

/// Design D8: a third failure (bare `$NK`) takes the link down, and the `$AB` in the same
/// chunk then finds it down: Nova no longer vouches for 16 A, the run target is re-sent
/// at the comms-loss value.
#[test]
fn ab_in_the_chunk_that_takes_the_link_down() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.mute = true;
    let from = h.sent.len();
    // Two attempts timed out, the third is in flight: 2 consecutive failures.
    h.advance_until(10_000, |h| h.sent.len() == from + 3);
    let at = h.sent.len();
    let mut rx = line("NK");
    rx.extend(h.ctl.reboot(h.now, 0x03));
    h.inject(&rx);
    let down = h.event_index(LinkEvent::Down).expect("third failure");
    let rebooted = h
        .event_index(LinkEvent::ControllerRebooted { lost_notice: false })
        .expect("AB handled");
    assert!(down < rebooted, "events in stream order");
    assert_eq!(h.bodies_from(at), ["SC 6 V"]);
    h.ctl.mute = false;
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.ctl.capacity_a, 16);
}

// ---------------------------------------------------------------- 4.3 lost reboot

/// A reboot detected without `$AB` leaves the post-reboot state unknown (a POST failure
/// maybe): the pause target is re-sent as `$SC 6 V`, and `$FS` waits for the resync `$GS`.
#[test]
fn scenario_reboot_notice_lost_with_a_pause_target() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(TargetKind::Pause));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE, "paused");
    let _lost = h.ctl.reboot(h.now, 0x03);
    h.advance(1500);
    let i = lost_reboot_event(&h).expect("reboot detected");
    let at = h.events[i].sent_before;
    assert_eq!(h.sent[at - 1].body, "GG", "detected by the GG voltage");
    assert_eq!(h.bodies_from(at)[..2], ["SC 6 V", "GV"]);
    h.advance(5000);
    let gs = index_of(&h, at, "GS").expect("resync reads the state");
    let fs = index_of(&h, at, "FS").expect("pause applied after the resync");
    assert!(gs < fs, "{:?}", h.bodies_from(at));
    assert_eq!(h.ctl.state, 0xFE);
}

/// Safety review of task 6.6: a lost reboot whose `$GS` shows a fault gets no `$FS`.
#[test]
fn lost_reboot_in_a_fault_state_resends_no_fs() {
    // Blind voltage check: the `$GS` boot-lock flag detects the reboot, with its state.
    let (cfg, ctl) = blind_voltage_check(FakeController::charging_v9());
    let mut h = Harness::new(cfg, ctl);
    h.core = Some(TargetKind::Pause);
    h.start();
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xFE, "paused");
    let _lost = h.ctl.reboot_with_postcode(h.now, 0x03, 0x08);
    h.advance(6000);
    let i = lost_reboot_event(&h).expect("reboot detected");
    let at = h.events[i].sent_before;
    assert_eq!(h.sent[at - 1].body, "GS", "detected by the GS vflag");
    assert_eq!(h.bodies_from(at)[..2], ["SC 6 V", "GV"]);
    h.advance(20_000);
    assert!(!h.bodies_from(at).contains(&"FS"));
    assert_eq!(h.ctl.state, 0x08, "fault not cleared");
}

/// Boot lock off, `core` in force for 3 s, then a `$GG` reply showing the reset voltage
/// (a lost reboot) and, in the same received chunk, the `$AB` of a later boot with
/// `postcode`. Returns the harness and the index of the first frame sent after the chunk.
fn ab_right_after_a_lost_reboot(core: TargetKind, postcode: u8) -> (Harness, usize) {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(core));
    h.advance(3000);
    let from = h.sent.len();
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(2000, |h| {
        h.sent.len() > from && h.sent.last().is_some_and(|s| s.body == "GG")
    });
    let seq = h.sent.last().map(|s| s.seq).expect("GG in flight");
    let mut rx = line(&format!("OK 0 240000 :{seq:02X}"));
    rx.extend(h.ctl.reboot_with_postcode(h.now, 0x03, postcode));
    let at = h.sent.len();
    h.inject(&rx);
    let lost = lost_reboot_event(&h).expect("lost reboot detected by the GG voltage");
    let notified = h
        .event_index(LinkEvent::ControllerRebooted { lost_notice: false })
        .expect("AB handled");
    assert!(lost < notified, "events in stream order");
    (h, at)
}

/// Design D8: `$FS` is withheld after a lost reboot only while the post-reboot state is
/// unknown. An `$AB 00` right after the detection reports the latest boot, POST passed
/// (v9 sends `$AB` from `Init()` after the POST loop exits, reporting the state at that
/// moment, so it is never older than the `$GG` reply ahead of it): the pause target is
/// re-sent as `$FS` like after any `$AB`.
/// Regression: proptest seed `2c1ae227…` (the harness judged the `$AB` before the lost
/// reboot drained after it).
#[test]
fn scenario_ab_right_after_a_lost_reboot_detection() {
    let (mut h, at) = ab_right_after_a_lost_reboot(TargetKind::Pause, 0x00);
    assert_eq!(h.bodies_from(at)[..3], ["FS", "SC 6 V", "GV"]);
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.ctl.state, 0xFE);
}

/// Same, the later boot reporting a POST failure: no `$FS` at all.
#[test]
fn post_failure_ab_right_after_a_lost_reboot_detection() {
    let (mut h, at) = ab_right_after_a_lost_reboot(TargetKind::Pause, 0x08);
    assert_eq!(h.bodies_from(at)[..2], ["SC 6 V", "GV"]);
    h.advance(20_000);
    assert!(!h.bodies_from(at).contains(&"FS"));
    assert_eq!(h.ctl.state, 0x08, "fault not cleared");
}

/// Same with a run target: the `$AB` finds the link resyncing after the lost reboot, so
/// Nova no longer vouches for 16 A and re-sends the comms-loss value (design D8).
#[test]
fn run_target_ab_right_after_a_lost_reboot_detection() {
    let (mut h, at) = ab_right_after_a_lost_reboot(RUN_16, 0x00);
    assert_eq!(h.bodies_from(at)[..2], ["SC 6 V", "GV"]);
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.ctl.capacity_a, 16);
}

/// A controller whose build default is a value unknown to Nova, 235000 mV, with Nova's
/// voltage equal to it: the `$GG` check cannot see a reboot (change `m2-grid-voltage`: the
/// known defaults are never sent, so they no longer blind it).
fn blind_voltage_check(mut ctl: FakeController) -> (LinkConfig, FakeController) {
    ctl.default_voltage_mv = 235_000;
    let cfg = LinkConfig {
        voltage_mv: 235_000,
        ..LinkConfig::default()
    };
    (cfg, ctl)
}

fn lost_reboot_event(h: &Harness) -> Option<usize> {
    h.event_index(LinkEvent::ControllerRebooted { lost_notice: true })
}

#[test]
fn scenario_reboot_notice_lost_with_boot_lock_enabled() {
    // At the controller default voltage the `$GG` check is blind: only the vflag can tell.
    let mut ctl = FakeController::charging_v9();
    ctl.boot_locked = true;
    let (cfg, ctl) = blind_voltage_check(ctl);
    let mut h = Harness::new(cfg, ctl);
    h.core = Some(RUN_16);
    h.start();
    h.advance(1_000);
    assert!(h.bodies().contains(&"SB"), "lock released");
    h.advance(6000);
    let _lost = h.ctl.reboot(h.now, 0x02);
    h.advance(6000);
    let i = lost_reboot_event(&h).expect("reboot detected");
    let at = h.events[i].sent_before;
    assert_eq!(h.sent[at - 1].body, "GS", "detected by the GS vflag");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
}

#[test]
fn scenario_reboot_notice_lost_with_boot_lock_disabled() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(3000);
    let _lost = h.ctl.reboot(h.now, 0x02);
    h.advance(1500);
    let i = lost_reboot_event(&h).expect("reboot detected");
    let at = h.events[i].sent_before;
    assert_eq!(h.sent[at - 1].body, "GG", "detected by the GG voltage");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
}

/// Boot lock disabled and blind voltage check, so only the elapsed time can tell.
fn elapsed_harness() -> Harness {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    ctl.elapsed_s = 1200;
    let (cfg, ctl) = blind_voltage_check(ctl);
    let mut h = Harness::new(cfg, ctl);
    h.core = Some(RUN_16);
    h.start();
    h
}

#[test]
fn scenario_elapsed_charge_time_resets() {
    let mut h = elapsed_harness();
    h.advance(5500); // one `$GS` poll in state 0x03 at 1200 s
    h.ctl.elapsed_s = 3;
    h.advance(5000);
    let i = lost_reboot_event(&h).expect("reboot detected");
    let at = h.events[i].sent_before;
    assert_eq!(h.sent[at - 1].body, "GS");
    assert_eq!(h.bodies_from(at)[..2], ["SC 16 V", "GV"]);
}

#[test]
fn scenario_unplug_and_replug_is_not_a_reboot() {
    let mut h = elapsed_harness();
    h.advance(5500);
    h.inject(&line("AT 01 01 16 0000"));
    h.inject(&line("AT 03 01 16 0040"));
    h.ctl.elapsed_s = 3;
    h.advance(10_000);
    assert_eq!(lost_reboot_event(&h), None);
    assert_eq!(h.link.health(), Health::Up);
}

// ---------------------------------------------------------------- 4.4 generations

#[test]
fn scenario_restart_while_charging_emits_no_fs() {
    let mut h = Harness::new(LinkConfig::default(), FakeController::charging_v9());
    // Pre-sync core output (generation 0) is "pause": derived from never-observed data.
    h.set_target_gen(0, TargetKind::Pause);
    h.pump();
    assert!(h.has_event(LinkEvent::Synced { generation: 1 }));
    h.core = Some(RUN_16);
    h.set_target(RUN_16);
    h.advance(20_000);
    assert_eq!(count(&h, 0, "FS"), 0);
    assert_eq!(count(&h, 0, "FE"), 0);
    assert_eq!(h.ctl.state, 0x03, "charge never interrupted");
}

#[test]
fn scenario_target_received_during_a_resync() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.core = None;
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.link.handle_bytes(h.now, &ab);
    // The core reacts to the reboot with "pause" before the resync completes.
    h.set_target_gen(1, TargetKind::Pause);
    h.pump();
    assert!(h.has_event(LinkEvent::Synced { generation: 2 }));
    assert_eq!(h.bodies_from(from)[0], "SC 16 V", "target in force re-sent");
    assert_eq!(count(&h, from, "FS"), 0);
    assert_eq!(h.link.target_in_force().unwrap().kind, RUN_16);
}

#[test]
fn scenario_target_from_a_previous_generation() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    for _ in 0..2 {
        let ab = h.ctl.reboot(h.now, 0x03);
        h.inject(&ab);
        h.advance(1000);
    }
    assert_eq!(h.link.snapshot().sync_generation, 3);
    h.core = None;
    h.advance(1000);
    let from = h.sent.len();
    let ignored = h.link.counters().ignored_targets;
    h.set_target_gen(2, run(8));
    h.advance(500);
    assert_eq!(h.link.counters().ignored_targets, ignored + 1);
    assert_eq!(h.link.target_in_force().unwrap().generation, 3);
    assert!(h
        .bodies_from(from)
        .iter()
        .all(|b| !b.starts_with("SC") && *b != "FS" && *b != "FE" && *b != "SB"));
}

#[test]
fn scenario_heartbeat_echo_mismatch() {
    let mut ctl = FakeController::idle_v9();
    ctl.hb_interval_s = 0;
    ctl.boot_locked = true;
    ctl.override_next("SY", Override::Ok("30 10 0"));
    let mut h = Harness::started(ctl, Some(RUN_16));
    assert!(h.bodies().contains(&"SY 30 6"));
    assert!(h.has_event(LinkEvent::HeartbeatUnavailable));
    assert!(!h.link.snapshot().heartbeat_available);
    h.advance(30_000);
    assert_eq!(count(&h, 0, "SB"), 0, "boot lock kept");
    assert!(h.ctl.boot_locked);
}

#[test]
fn scenario_controller_fell_back_while_nova_was_rebooting() {
    let mut ctl = FakeController::charging_v9();
    ctl.hb_trigger = 2;
    ctl.capacity_a = 6;
    let mut h = Harness::started(ctl, None);
    assert!(h.has_event(LinkEvent::HeartbeatMissed { while_away: true }));
    assert_eq!(h.bodies()[..6], RESYNC);
    assert!(
        h.bodies().iter().all(|b| !b.starts_with("SY")),
        "no SY without a target"
    );
    h.advance(3000);
    assert_eq!(count(&h, 0, "SY 30 6"), 0);
    let from = h.sent.len();
    h.core = Some(RUN_16);
    h.set_target(RUN_16);
    assert_eq!(h.bodies_from(from)[..2], ["SY 30 6", "SC 16 V"]);
    assert_eq!((h.ctl.hb_trigger, h.ctl.capacity_a), (0, 16));
}

#[test]
fn scenario_restart_loop_does_not_hold_off_the_fallback() {
    let mut h = Harness::started(FakeController::charging_v9(), None);
    for _ in 0..3 {
        h.advance(20_000);
        h.restart_nova();
    }
    assert!(
        h.bodies().iter().all(|b| !b.starts_with("SY")),
        "no SY of any form"
    );
    assert_eq!(h.ctl.hb_trigger, 2, "controller fell back");
    assert_eq!(h.ctl.capacity_a, 6);
}

// ---------------------------------------------------------------- 4.5 heartbeat

fn pulse_times(h: &Harness, from: usize) -> Vec<u64> {
    h.sent[from..]
        .iter()
        .filter(|s| s.body == "SY")
        .map(|s| s.at_ms)
        .collect()
}

#[test]
fn scenario_pulse_period() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(65_000);
    let pulses = pulse_times(&h, 0);
    assert!(pulses.len() >= 6, "{pulses:?}");
    // ±1 poll slot: a pulse may wait for one poll round trip.
    assert!(
        pulses
            .windows(2)
            .all(|w| (10_000..=11_000).contains(&(w[1] - w[0]))),
        "{pulses:?}"
    );
    assert_eq!(h.ctl.hb_trigger, 0, "controller never fell back");
}

#[test]
fn scenario_control_loop_stalled() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(15_000);
    h.core = None;
    let last_target = h.last_accepted_ms.unwrap();
    h.advance(60_000);
    let pulses = pulse_times(&h, 0);
    assert!(
        pulses.iter().all(|&t| t < last_target + 10_000),
        "{pulses:?}"
    );
    let stale = h.event_index(LinkEvent::TargetStale).expect("warning");
    assert_eq!(h.events[stale].at_ms, last_target + 10_000);
    assert_eq!(h.ctl.hb_trigger, 2, "controller fell back to 6 A");
    assert_eq!(h.ctl.capacity_a, 6);
}

/// Safety review of task 6.6: core stalled at 5 s, controller at the 6 A fallback, then the
/// EV pauses and resumes. `SetCurrentCapacity` ignores the fallback flag, so a below-target
/// `$SC 16 V` from the stale target would bring 16 A back.
#[test]
fn scenario_stale_target_after_the_heartbeat_fallback() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(5000);
    h.core = None;
    h.advance(60_000);
    assert_eq!(h.ctl.hb_trigger, 2, "controller fell back");
    assert_eq!(h.ctl.capacity_a, 6);
    let from = h.sent.len();
    h.ctl.state = 0x02;
    h.inject(&line("AT 02 01 6 0000"));
    h.advance(2000);
    h.ctl.state = 0x03;
    h.inject(&line("AT 03 01 6 0000"));
    h.advance(10_000);
    let bodies = h.bodies_from(from);
    assert!(
        bodies.iter().all(|b| !b.starts_with("SC") && *b != "FE"),
        "{bodies:?}"
    );
    assert_eq!(h.ctl.capacity_a, 6, "comms-loss cap kept");
    // A fresh target from the core resumes control.
    h.core = Some(RUN_16);
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 16);
}

/// Safety follow-up of task 6.6: with a stale 10 A target the controller reports 16 A
/// twice, so the second correction waits for its rate limit, and the heartbeat fallback
/// lands in that window. A `$SC 10 V` correction would raise the 6 A fallback to 10 A.
#[test]
fn scenario_stale_target_correction_after_the_heartbeat_fallback() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(run(10)));
    h.advance(5000);
    h.core = None;
    h.advance(12_000);
    assert!(h.has_event(LinkEvent::TargetStale));
    let fallback_ms = h.ctl.hb_last_pulse_ms + u64::from(h.ctl.hb_interval_s) * 1000;
    h.advance(fallback_ms - 600 - h.now);
    assert_eq!(h.ctl.hb_trigger, 0, "fallback not landed yet");
    let from = h.sent.len();
    // The controller raises its capacity on its own (e.g. a temperature throttle ends).
    for _ in 0..2 {
        h.ctl.capacity_a = 16;
        h.inject(&line("AT 03 01 16 0000"));
        h.advance(100);
    }
    h.advance(2000);
    assert_eq!(h.ctl.hb_trigger, 2, "controller fell back");
    let corrections: Vec<&str> = h
        .bodies_from(from)
        .into_iter()
        .filter(|b| b.starts_with("SC"))
        .collect();
    assert_eq!(
        corrections,
        ["SC 6 V", "SC 6 V"],
        "{:?}",
        h.bodies_from(from)
    );
    let last_sc = h.sent[from..]
        .iter()
        .rfind(|s| s.body.starts_with("SC"))
        .unwrap();
    assert!(
        last_sc.at_ms > fallback_ms,
        "second correction after the fallback"
    );
    assert_eq!(h.ctl.capacity_a, 6, "comms-loss cap kept");
    // A fresh target from the core resumes control.
    h.core = Some(run(10));
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 10);
}

/// Safety review of `m1-rapi-link-and-constraints` (2026-12-10): the stale cap was applied
/// to what the link sends, not to what it corrects. A controller that reboots unseen while
/// the target is stale comes back at its EEPROM value; at or below the target it was never
/// corrected, only the controller's own heartbeat fallback (30 s later) brought it down.
#[test]
fn scenario_undetected_controller_reboot_with_a_stale_target() {
    let mut ctl = FakeController::charging_v9();
    // No reboot evidence: voltmeter build (no `$SV`, so no `$GG` check), boot lock
    // disabled (no vflag 0x4000), EV connected in state B (no elapsed-time check).
    ctl.voltmeter = true;
    ctl.boot_lock_enabled = false;
    ctl.state = 0x02;
    ctl.awake_state = 0x02;
    let mut h = Harness::started(ctl, Some(run(32)));
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 32);
    h.core = None;
    h.advance(60_000);
    assert_eq!(h.ctl.capacity_a, 6, "stale target: comms-loss value");
    // Brown-out: the controller restarts at its 32 A EEPROM value, heartbeat timer reset.
    let boot = h.ctl.boot(h.now, false);
    h.receive(&without_boot_notice(&boot));
    assert_eq!(h.ctl.capacity_a, 32);
    assert!(!h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
    let rebooted_ms = h.now;
    // Corrected within one reconcile period: the `$AT` capacity is observed at once.
    h.advance(2000);
    assert_eq!(h.ctl.hb_trigger, 0, "controller fallback not landed yet");
    assert_eq!(h.ctl.capacity_a, 6, "{:?}", h.bodies());
    let sc = h.sent.iter().rfind(|s| s.body.starts_with("SC")).unwrap();
    assert_eq!(sc.body, "SC 6 V");
    assert!(sc.at_ms <= rebooted_ms + 1000, "{sc:?}");
}

/// Same review: Nova raised the current to 32 A, then the core stalled. Once the target
/// is stale the link lowers the controller to the comms-loss value itself instead of
/// waiting up to one heartbeat interval for the controller's fallback.
#[test]
fn scenario_stale_target_lowers_the_current_to_the_comms_loss_value() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(run(10)));
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 10);
    h.core = Some(run(32));
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 32);
    h.core = None;
    let last_target = h.last_accepted_ms.unwrap();
    let from = h.sent.len();
    h.advance(10_000 + 1000 - (h.now - last_target));
    let stale = h.event_index(LinkEvent::TargetStale).expect("warning");
    assert_eq!(h.events[stale].at_ms, last_target + 10_000);
    assert_eq!(h.ctl.hb_trigger, 0, "controller fallback not landed yet");
    assert_eq!(h.ctl.capacity_a, 6, "{:?}", h.bodies_from(from));
    let corrections: Vec<&str> = h
        .bodies_from(from)
        .into_iter()
        .filter(|b| b.starts_with("SC"))
        .collect();
    assert_eq!(corrections, ["SC 6 V"]);
    // The fallback finds the controller at 6 A already, and nothing is re-sent.
    h.advance(40_000);
    assert_eq!(h.ctl.hb_trigger, 2);
    assert_eq!(count(&h, from, "SC 6 V"), 1, "no resend loop");
    // A fresh target from the core resumes control.
    h.core = Some(run(32));
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 32);
}

/// Fresh target: a capacity at or below the target is left alone, as before the fix.
#[test]
fn fresh_target_at_the_controller_capacity_sends_no_correction() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(run(32)));
    h.advance(3000);
    assert_eq!(h.ctl.capacity_a, 32);
    let from = h.sent.len();
    h.inject(&line("AT 03 03 32 0040"));
    h.advance(30_000);
    assert!(
        h.bodies_from(from).iter().all(|b| !b.starts_with("SC")),
        "{:?}",
        h.bodies_from(from)
    );
    assert_eq!(h.ctl.capacity_a, 32);
}

/// Design D7, comms-loss correction without a target: the TTL counts from the sync, so a
/// core that sends its first target within 10 s triggers nothing.
#[test]
fn scenario_first_target_within_the_ttl_after_sync() {
    let mut h = Harness::started(FakeController::charging_v9(), None);
    let synced_at = h.synced_at_ms.expect("synced");
    h.advance(synced_at + 9000 - h.now);
    h.core = Some(RUN_16);
    h.advance(5000);
    assert_eq!(count(&h, 0, "SC 6 V"), 0, "{:?}", h.bodies());
    assert_eq!(count(&h, 0, "SC 16 V"), 1);
    assert!(!h.has_event(LinkEvent::TargetStale));
    assert_eq!(h.ctl.capacity_a, 16);
}

/// A short link cut with a healthy core: the target of the new generation arrives with
/// the sync, so the current never dips to 6 A.
#[test]
fn scenario_short_link_cut_with_a_healthy_core() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    let from = h.sent.len();
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(10_000, |h| h.link.health() == Health::Up);
    h.advance(15_000);
    assert_eq!(count(&h, from, "SC 6 V"), 0, "{:?}", h.bodies_from(from));
    assert!(!h.has_event(LinkEvent::TargetStale));
    assert_eq!(h.ctl.capacity_a, 16);
}

/// The core stalls during a link cut: after the resync no target of the new generation
/// ever arrives. At sync + 10 s the link lowers the controller to the comms-loss value
/// itself, never pulses and never releases a boot lock.
#[test]
fn scenario_resync_with_a_stalled_core() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.core = None;
    h.ctl.mute = true;
    h.advance_until(10_000, |h| h.link.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(10_000, |h| h.link.health() == Health::Up);
    let synced_at = h.synced_at_ms.expect("synced");
    let from = h.sent.len();
    assert_eq!(h.ctl.capacity_a, 16);
    h.advance(synced_at + 9900 - h.now);
    assert_eq!(count(&h, from, "SC 6 V"), 0, "{:?}", h.bodies_from(from));
    h.advance(1000);
    let stale = h.events.iter().rfind(|e| e.event == LinkEvent::TargetStale);
    assert_eq!(stale.map(|e| e.at_ms), Some(synced_at + 10_000));
    let sc = h.sent[from..]
        .iter()
        .find(|s| s.body.starts_with("SC"))
        .unwrap();
    assert_eq!((sc.body.as_str(), sc.at_ms), ("SC 6 V", synced_at + 10_000));
    assert_eq!(h.ctl.hb_trigger, 0, "before the controller's own fallback");
    assert_eq!(h.ctl.capacity_a, 6);
    h.advance(60_000);
    let bodies = h.bodies_from(from);
    assert!(pulse_times(&h, from).is_empty(), "{bodies:?}");
    assert!(
        bodies.iter().all(|b| !matches!(*b, "SB" | "FS" | "FE")),
        "{bodies:?}"
    );
    assert_eq!(count(&h, from, "SC 6 V"), 1, "no resend loop: {bodies:?}");
    assert_eq!(h.ctl.hb_trigger, 2, "the fallback stays the backstop");
}

/// Nova starts with a stalled core while the controller is boot-locked at its 32 A EEPROM
/// value: `$SC 6 V` at sync + 10 s and the lock kept; then a real target takes over in the
/// usual order, `$SC <target> V` first and `$SB` last.
#[test]
fn scenario_real_target_after_the_comms_loss_correction() {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_locked = true;
    ctl.state = 0x00;
    let mut h = Harness::started(ctl, None);
    let synced_at = h.synced_at_ms.expect("synced");
    h.advance(synced_at + 10_500 - h.now);
    assert!(h.has_event(LinkEvent::TargetStale));
    assert_eq!(count(&h, 0, "SC 6 V"), 1, "{:?}", h.bodies());
    assert_eq!(h.ctl.capacity_a, 6);
    assert!(pulse_times(&h, 0).is_empty());
    assert_eq!(count(&h, 0, "SB"), 0);
    assert!(h.ctl.boot_locked, "lock kept without a real target");
    let from = h.sent.len();
    h.core = Some(RUN_16);
    h.advance(3000);
    let sc = index_of(&h, from, "SC 16 V").expect("target applied");
    let sb = index_of(&h, from, "SB").expect("lock released");
    assert!(sc < sb, "{:?}", h.bodies_from(from));
    assert!(
        h.sent[sb + 1..]
            .iter()
            .all(|s| !s.body.starts_with("SC") && !matches!(s.body.as_str(), "FS" | "FE")),
        "$SB last: {:?}",
        h.bodies_from(from)
    );
    assert!(!h.ctl.boot_locked);
    assert_eq!(h.ctl.capacity_a, 16);
}

#[test]
fn scenario_link_down() {
    let (mut h, _) = down_harness();
    let down = h.event_index(LinkEvent::Down).unwrap();
    let from = h.events[down].sent_before;
    h.advance(30_000);
    assert!(pulse_times(&h, from).is_empty());
    h.ctl.mute = false;
    h.advance(20_000);
    let synced = h
        .events
        .iter()
        .rposition(|e| matches!(e.event, LinkEvent::Synced { generation: 2 }))
        .expect("resynced");
    let resynced_at = h.events[synced].sent_before;
    assert!(pulse_times(&h, from)
        .iter()
        .all(|&t| t >= h.sent[resynced_at].at_ms));
    assert!(!pulse_times(&h, resynced_at).is_empty(), "pulses resume");
}

#[test]
fn scenario_missed_pulse_while_nova_is_alive() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    // The controller missed a pulse (e.g. it was blocked): it is at the 6 A fallback.
    h.ctl.hb_trigger = 2;
    h.ctl.capacity_a = 6;
    let from = h.sent.len();
    h.advance(10_000);
    assert!(h.has_event(LinkEvent::HeartbeatMissed { while_away: false }));
    let pulse = index_of(&h, from, "SY").unwrap();
    assert_eq!(h.bodies_from(pulse)[..3], ["SY", "SY 30 6", "SC 16 V"]);
    assert_eq!((h.ctl.hb_trigger, h.ctl.capacity_a), (0, 16));
    assert!(h.bodies().iter().all(|b| *b != "SY 165"));
}

// ---------------------------------------------------------------- 4.6 boot lock

#[test]
fn scenario_controller_rebooted_mid_session() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    let ab = h.ctl.reboot(h.now, 0x02);
    h.inject(&ab);
    let synced = h
        .event_index(LinkEvent::Synced { generation: 2 })
        .expect("resynced");
    let from = h.events[synced].sent_before;
    let sc = index_of(&h, from, "SC 16 V").expect("SC after sync");
    let sb = index_of(&h, from, "SB").expect("SB after sync");
    assert!(sc < sb, "{:?}", h.bodies_from(from));
    assert!(!h.ctl.boot_locked);
}

#[test]
fn scenario_no_target_yet() {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_locked = true;
    let mut h = Harness::started(ctl, None);
    h.advance(30_000);
    assert_eq!(count(&h, 0, "SB"), 0);
    assert!(h.ctl.boot_locked);
}

#[test]
fn scenario_boot_lock_release_refused() {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_locked = true;
    ctl.override_next("SB", Override::Ok("1"));
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(1_000);
    assert_eq!(count(&h, 0, "SB"), 1);
    assert!(h.has_event(LinkEvent::BootLockRefused(BootLockRefusal::ControllerFault)));
    h.ctl.state = 0x05; // ground fault
    h.advance(12_000);
    assert_eq!(count(&h, 0, "SB"), 1, "no retry while GS shows a fault");
    h.ctl.state = 0x01;
    h.advance(6000);
    let sb = h.sent.iter().rposition(|s| s.body == "SB").unwrap();
    assert_eq!(count(&h, 0, "SB"), 2);
    assert_eq!(
        h.bodies()[sb - 2..sb],
        ["GS", "SC 16 V"],
        "retried after a GS without fault"
    );
    assert!(!h.ctl.boot_locked);
}

// ---------------------------------------------------------------- m1-ota 2.5

/// `m1-ota` D5 / task 2.5: the final check of a foreign switch asks for a `$GS` that goes out
/// next, after the command already in flight, and whose reading carries its receive time.
#[test]
fn request_status_now_sends_gs_after_the_command_in_flight() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.override_next("GG", Override::Mute);
    let before = h.sent.len();
    h.advance_until(5000, |h| {
        h.sent.len() > before && h.sent.last().is_some_and(|s| s.body == "GG")
    });
    let gg_at = h.sent.last().expect("GG sent").at_ms;
    let from = h.sent.len();
    h.link.request_status_now(h.now);
    h.advance(1000);
    assert_eq!(h.sent.len(), from, "nothing goes out while GG is in flight");
    h.advance_until(2000, |h| h.sent.len() > from);
    assert_eq!(h.sent[from].body, "GS", "{:?}", h.bodies_from(from));
    assert!(h.sent[from].at_ms >= gg_at + 2000, "after the GG timeout");
    // The reading was received at the time the GS went out (reply is immediate here).
    let state = h.link.snapshot().state.expect("state read");
    assert!(state.observed_at_ms >= h.sent[from].at_ms);
    // One request, one frame: the request is spent.
    h.advance(10);
    assert!(h.bodies_from(from + 1).iter().all(|b| *b != "GS"));
}

/// Safety review 2.8, item 2: a poll `$GS` in flight when the final check asks for one is answered
/// after the request with a reading taken before it. The snapshot keeps that `$GS`'s send time
/// (before the request), so the check refuses it; the `$GS` sent next, after the request, records
/// its own send time.
#[test]
fn a_gs_in_flight_at_the_request_is_marked_with_its_send_time() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.override_next("GS", Override::Mute);
    let before = h.sent.len();
    h.advance_until(10_000, |h| {
        h.sent.len() > before && h.sent.last().is_some_and(|s| s.body == "GS")
    });
    let polled = h.sent.last().expect("GS sent").clone();
    h.advance(50);
    let t_req = h.now;
    h.link.request_status_now(t_req);
    h.advance(50);
    // The late answer to the poll, in the controller's own words.
    let vflags = h.link.snapshot().vflags.expect("vflags").value;
    let data = format!("{:02x} {} 01 {vflags:04x}", h.ctl.state, h.ctl.elapsed_s);
    h.receive(&line(&format!("OK {data} :{:02X}", polled.seq)));
    let snap = h.link.snapshot();
    assert!(
        snap.state.expect("state").observed_at_ms > t_req,
        "received after"
    );
    assert_eq!(snap.status_sent_at_ms, Some(polled.at_ms));
    assert!(polled.at_ms < t_req, "but sent before the request");
    // The requested `$GS` goes out next, and its reply carries its own send time.
    let from = h.sent.len();
    h.advance_until(200, |h| h.sent.len() > from);
    assert_eq!(h.sent[from].body, "GS", "{:?}", h.bodies_from(from));
    let asked = h.sent[from].at_ms;
    assert!(asked >= t_req);
    h.advance(10);
    assert_eq!(h.link.snapshot().status_sent_at_ms, Some(asked));
}

/// Safety review of the `m1-ota` glue, item 3: a poll `$GS` sent in the same millisecond as the
/// request (so its send time does not tell it from the requested one) is still told apart by its
/// number: its reply answers a `$GS` counted before the request, the next one's after it.
#[test]
fn a_gs_sent_in_the_same_millisecond_as_the_request_is_told_apart_by_its_number() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    h.ctl.override_next("GS", Override::Mute);
    let before = h.sent.len();
    h.advance_until(10_000, |h| {
        h.sent.len() > before && h.sent.last().is_some_and(|s| s.body == "GS")
    });
    let polled = h.sent.last().expect("GS sent").clone();
    // The request in the very millisecond the poll went out.
    assert_eq!(h.now, polled.at_ms);
    let sends_at_request = h.link.status_sends();
    h.link.request_status_now(h.now);
    h.advance(50);
    let vflags = h.link.snapshot().vflags.expect("vflags").value;
    let data = format!("{:02x} {} 01 {vflags:04x}", h.ctl.state, h.ctl.elapsed_s);
    h.receive(&line(&format!("OK {data} :{:02X}", polled.seq)));
    let snap = h.link.snapshot();
    assert_eq!(
        snap.status_sent_at_ms,
        Some(polled.at_ms),
        "same send time as the request"
    );
    assert_eq!(
        snap.status_reply_to,
        Some(sends_at_request),
        "but numbered before it"
    );
    let from = h.sent.len();
    h.advance_until(200, |h| h.sent.len() > from);
    assert_eq!(h.sent[from].body, "GS", "{:?}", h.bodies_from(from));
    h.advance(10);
    assert!(h.link.snapshot().status_reply_to > Some(sends_at_request));
}

#[test]
fn request_status_now_sends_gs_at_once_when_idle() {
    let mut h = Harness::started(FakeController::charging_v9(), Some(RUN_16));
    h.advance(3000);
    let from = h.sent.len();
    h.link.request_status_now(h.now);
    h.advance(1);
    assert_eq!(h.sent[from].body, "GS");
}
