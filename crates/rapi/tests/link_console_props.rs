//! Change `m1-debug-console`: property tests of the console exchange on the virtual clock.
//! - Task 2.3 (design D6, residuals R1, R2): after any accepted console set followed by link
//!   traffic, the controller capacity never stays above the run target longer than one
//!   exchange plus 1000 ms and never exceeds the installer maximum; the relay never closes
//!   under a pause target at a capacity above min(the current Nova last applied, the
//!   effective cap in force), and not for longer than one exchange plus 1000 ms.
//! - Task 2.4 (design D5 "Starvation bound"): with a console command (reads and sets, with
//!   the reads their guards ask for) re-submitted as soon as each ends, random reply delays
//!   (some past the timeout) and random target changes, no console frame starts while a
//!   pulse, a poll or a control frame is due, console exchanges are 1000 ms apart, a target
//!   decrease is written within one exchange of its arrival, and pulses keep their
//!   interval/3 spacing plus at most one exchange in flight and one control frame before
//!   them (and one exchange per frame that timed out).
//! - R1/R2 under failures: the generator also mutes, delays or refuses frames, drops an
//!   `$AT`, reboots, faults, wakes the controller locally (`Enable()`: 0x00 for 250 ms) and
//!   stalls the core; waits are biased short so a console frame can land in a 0x00 phase.
//!   The installer maximum holds throughout, failures included, except right after an
//!   injected reboot (the controller's EEPROM 40 A, sleeping and boot-locked, never while
//!   charging) until Nova's `$SC` lowers it. The other current bounds hold throughout, the
//!   time bounds outside the recovery window of a failure.
//! - Closure under a pause (round 5): every relay closure under a pause target, local wakes
//!   included, is held to the larger of Nova's last two link `$SC` values (a muted one may
//!   not have run) and a console R1 raise that the pause interrupted, bounded by the
//!   effective cap in force (6 A at least); the highest bound of the last exchange plus
//!   1000 ms (longer after a failure) counts, since Nova's lowering `$SC` and R1's
//!   correction are rate-limited. The interrupted
//!   R1 raise is the one residual: Nova lowers the controller to the cap, not to its own
//!   current. The harness also allows a console `$SC` under a pause that lands just after a
//!   local wake following the `$GS` its guard judged (design D6 R2 residual); it is within
//!   Nova's current and the cap since round 5.
//!
//! Ground truth is the fake controller and the harness's own records, never the link's
//! state. L1.
mod link_support;

use link_support::{parse_frame, Cause, FakeController, Harness, Override};
use proptest::prelude::*;
use rapi::link::{
    ConsoleLimits, ConsoleRequest, Health, Link, LinkConfig, Start, Target, TargetKind,
    CONSOLE_GAP_MS, CONSOLE_SEND_WINDOW_MS,
};
use rapi::ConsoleCommand;

const INSTALLER_MAX_A: u8 = 32;
/// One exchange (the reply timeout) plus the 1000 ms correction spacing, plus the 50 ms
/// sampling step of the check.
const RESTORE_BOUND_MS: u64 = 2000 + 1000 + 50;
/// `$GS` poll period (default link config).
const STATUS_MS: u32 = 5000;
/// After an injected failure the link's own recovery (retries, rate limits, the next poll,
/// a reboot re-send) may take this long: the time bounds of R1 and R2 are not judged then.
/// Ground-truth bounds on the current are judged throughout.
const DISTURBED_MS: u64 = 20_000;

/// A failure the generator injects (design D6 R1/R2 under failures).
#[derive(Clone, Copy, Debug)]
enum Failure {
    /// The controller does not see the next frame with this name (no answer).
    Mute(&'static str),
    /// The controller runs the next `$SC` and its reply is lost.
    ScReplyLost,
    /// The next trailing `$AT` is lost on the wire.
    DropAt,
    /// The answer to the next frame comes this much later (past 2000 ms: a timeout).
    Delay(u64),
    /// The next frame with this name gets a bare `$NK`.
    BareNak(&'static str),
    /// The next `$FS` is answered `$OK` and has no effect (the controller undid it at once,
    /// as a local wake right after it would).
    Ignored(&'static str),
    /// Power cycle, reported by `$AB` (only while asleep: an awake reboot is the link's
    /// own re-send path, not the console's).
    Reboot,
    /// A fault (GFI) while active, recovered by the controller 3 s later.
    Fault,
    /// A local `Enable()` from sleeping or disabled (delay timer start, button): 0x00 for
    /// 250 ms, then the relay closes, with its `$AT` or with that `$AT` lost.
    LocalWake { at: bool },
    /// The core stops refreshing its target for this long (the target goes stale).
    Stall(u64),
}

#[derive(Clone, Debug)]
enum Action {
    Run(u8),
    /// A run target that wakes a paused controller (`Start::Wake`).
    Wake(u8),
    Pause,
    /// The effective cap in force drops or rises (another cap, `permitted_ma`).
    Cap(u32),
    Console(&'static str),
    Fail(Failure),
}

fn failure() -> impl Strategy<Value = Failure> {
    prop_oneof![
        1 => prop_oneof![Just("GS"), Just("FS"), Just("SC"), Just("GC")].prop_map(Failure::Mute),
        1 => Just(Failure::ScReplyLost),
        1 => Just(Failure::DropAt),
        1 => (0u64..3000).prop_map(Failure::Delay),
        1 => prop_oneof![Just("GS"), Just("FS"), Just("SC")].prop_map(Failure::BareNak),
        1 => Just(Failure::Ignored("FS")),
        1 => Just(Failure::Reboot),
        1 => Just(Failure::Fault),
        3 => any::<bool>().prop_map(|at| Failure::LocalWake { at }),
        1 => (1000u64..60_000).prop_map(Failure::Stall),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        3 => (6u8..=INSTALLER_MAX_A).prop_map(Action::Run),
        2 => (6u8..=INSTALLER_MAX_A).prop_map(Action::Wake),
        3 => Just(Action::Pause),
        2 => (6u32..=32).prop_map(|a| Action::Cap(a * 1000)),
        // Low currents pass the round-5 bound under a pause and reach the state guard.
        6 => prop_oneof![
            3 => Just("$SC 6 V"),
            3 => Just("$SC 10 V"),
            1 => Just("$SC 16 V"),
            1 => Just("$SC 24 V"),
            1 => Just("$SC 32 V"),
            1 => Just("$SC 40 V"),
            1 => Just("$FS"),
            2 => Just("$FE"),
            1 => Just("$FD"),
            1 => Just("$GC"),
        ]
        .prop_map(Action::Console),
        4 => failure().prop_map(Action::Fail),
    ]
}

/// The current of a `$SC n V` frame.
fn sc_a(body: &str) -> Option<u8> {
    body.strip_prefix("SC ")
        .and_then(|r| r.strip_suffix(" V"))
        .and_then(|n| n.parse().ok())
}

/// The current of the last `$SC n V` the link itself sent.
fn nova_applied_a(h: &Harness) -> Option<u8> {
    h.sent.iter().rev().find_map(|s| sc_a(&s.body))
}

/// What a closure under a pause that began at `paused_at` may carry, before the cap: the
/// higher of Nova's last two `$SC` (the latest may have failed and left the one before),
/// and a console raise above the run target written before the pause and after Nova's
/// last `$SC` then (R1 not restored when the pause began: a reported residual, bounded by
/// the cap that Nova applies under the pause). A console `$SC` under the pause is not in
/// it: round 5 bounds it by Nova's current and the cap. Returns both, the raise with the
/// time it was written.
fn pause_bound_a(h: &Harness, paused_at: u64) -> (u8, Option<(u64, u8)>) {
    let nova: Vec<(u64, u8)> = h
        .sent
        .iter()
        .filter_map(|s| sc_a(&s.body).map(|a| (s.at_ms, a)))
        .collect();
    let applied = nova
        .iter()
        .rev()
        .take(2)
        .map(|(_, a)| *a)
        .max()
        .unwrap_or(0);
    let since = nova
        .iter()
        .rev()
        .find(|(t, _)| *t <= paused_at)
        .map_or(0, |(t, _)| *t);
    let raised = h
        .console_sent
        .iter()
        .filter(|c| c.at_ms >= since && c.at_ms <= paused_at)
        .filter_map(|c| sc_a(&c.body).map(|a| (c.at_ms, a)))
        .max_by_key(|(_, a)| *a);
    (applied, raised)
}

/// After new link frames: the run target in force when Nova's latest `$FE` went out (the
/// core's target can change while the controller is in its 0x00 phase).
fn note_nova_fe(h: &Harness, seen: &mut usize, fe_target_a: &mut Option<u8>) {
    if h.sent
        .get(*seen..)
        .is_some_and(|new| new.iter().any(|s| s.body == "FE"))
    {
        *fe_target_a = match h.link.target_in_force().map(|t| t.kind) {
            Some(TargetKind::Run { current_a, .. }) => Some(current_a),
            _ => None,
        };
    }
    *seen = h.sent.len();
}

/// What a run reached: (a capacity above the run target, a closure under a pause).
fn run_restore(at_events: bool, steps: Vec<(u64, Action)>) -> Result<(bool, bool), TestCaseError> {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 40;
    ctl.at_events = at_events;
    let mut want = TargetKind::Run {
        current_a: 16,
        start: Start::Unlock,
    };
    let mut h = Harness::started(ctl, Some(want));
    let mut limits = ConsoleLimits {
        ceiling_ma: u32::from(INSTALLER_MAX_A) * 1000,
        permitted_ma: 16_000,
        reset_latch: false,
        enable_not_before_ms: 0,
        update_hold: false,
        rfid_closed: false,
        installer_max_ma: 32_000,
    };
    h.set_console_limits(limits);
    h.advance(100);
    let mut reached = (false, false);
    let mut above_since: Option<u64> = None;
    let mut closed_under_pause_since: Option<u64> = None;
    let mut seen_active_since: Option<u64> = None;
    // (sample time, min(Nova's last `$SC`, effective cap)): a lowering takes one exchange
    // to reach the controller, so the bound is the highest of a recent window.
    let mut bounds: Vec<(u64, u8)> = Vec::new();
    let mut disturbed_until = 0u64;
    let mut stalled_until = 0u64;
    let mut recover_at: Option<u64> = None;
    // Since an injected reboot, until the capacity is back within the installer maximum.
    let mut rebooted = false;
    // When the link's target in force last turned to pause.
    let mut paused_at = 0u64;
    let mut was_pause = false;
    let mut fe_seen = h.sent.len();
    let mut fe_target_a: Option<u8> = None;
    let mut closures_checked = h.ctl.transitions.len();
    for (wait_ms, action) in steps {
        let end = h.now + wait_ms;
        while h.now < end {
            h.core = (h.now >= stalled_until).then_some(want);
            if let Some(at) = recover_at.filter(|at| h.now >= *at) {
                recover_at = None;
                if matches!(h.ctl.state, 0x04..=0x11) {
                    let at_line = h.ctl.recover(at);
                    h.inject(&at_line);
                }
            }
            h.advance(50.min(end - h.now));
            note_nova_fe(&h, &mut fe_seen, &mut fe_target_a);
            // A failure armed and not hit yet (an override waits for its frame) disturbs
            // from the moment it is hit.
            let armed = h.ctl.pending_overrides() > 0
                || h.ctl.drop_next_at
                || h.delay_next_reply_ms.is_some();
            if armed {
                disturbed_until = disturbed_until.max(h.now + DISTURBED_MS);
            }
            let cap = h.ctl.capacity_a;
            let disturbed = h.now < disturbed_until;
            // Never above the installer maximum, failures included. Only an injected reboot
            // sets the controller's EEPROM 40 A, on a sleeping and boot-locked controller,
            // until Nova's `$SC` lowers it; never while charging.
            rebooted &= cap > INSTALLER_MAX_A;
            prop_assert!(
                cap <= INSTALLER_MAX_A || (rebooted && h.ctl.state != 0x03),
                "{cap} A above the installer maximum in state {:02x} at {}",
                h.ctl.state,
                h.now
            );
            let target = h.link.target_in_force().map(|t| t.kind);
            let is_pause = target == Some(TargetKind::Pause);
            if is_pause && !was_pause {
                paused_at = h.now;
            }
            was_pause = is_pause;
            // Decision E: Nova's own resume never closes the relay above what Nova allowed,
            // the run target it was sent for or Nova's own later `$SC` (a console `$SC`
            // written after Nova's `$FE` is R1's case, and a target lowered during the 0x00
            // phase is a decrease, both bounded below).
            let closures = &h.ctl.transitions[closures_checked..];
            closures_checked = h.ctl.transitions.len();
            if let Some(t) = closures
                .iter()
                .rev()
                .find(|t| t.to == 0x03 && t.cause == Cause::Nova)
            {
                let fe_ms = h
                    .sent
                    .iter()
                    .rev()
                    .find(|s| s.body == "FE" && s.at_ms <= t.at_ms)
                    .map_or(0, |s| s.at_ms);
                let console_set = h
                    .console_sent
                    .iter()
                    .any(|c| c.at_ms >= fe_ms && c.body.starts_with("SC "));
                if let (Some(fe_a), false) = (fe_target_a, console_set) {
                    let allowed = fe_a.max(nova_applied_a(&h).unwrap_or(0));
                    prop_assert!(
                        cap <= allowed,
                        "Nova's $FE closed the relay at {cap} A, allowed {allowed} A, at {}",
                        t.at_ms
                    );
                }
            }
            match target {
                Some(TargetKind::Run { current_a, .. }) if cap > current_a => {
                    reached.0 = true;
                    let since = *above_since.get_or_insert(h.now);
                    prop_assert!(
                        disturbed || h.now - since <= RESTORE_BOUND_MS,
                        "{cap} A above the {current_a} A target since {since}, now {}",
                        h.now
                    );
                }
                _ => above_since = None,
            }
            // Nova acts once it sees the controller active: at once with the `$AT` of the
            // wake (v9 sends one on the transition, task 1.2), else at its next `$GS`. A
            // reading from before the closure does not count. The time bounds are those of
            // a closure by the console (R2). Any closure, a local wake's included, is held
            // to min(Nova's current, the effective cap): Nova applies a cap lowered during
            // the pause and the console cannot raise the kept current (round 5). A relay
            // closed before the pause (under a run target) is R1's case.
            let permitted = u8::try_from(limits.permitted_ma / 1000).unwrap_or(u8::MAX);
            // R1 lets a console raise above the run target (up to the ceiling) stand for one
            // exchange plus 1000 ms; a pause starting meanwhile keeps that allowance, and
            // Nova's correction is then the cap of the pause (rate-limited the same way).
            let grace_ms = if disturbed {
                DISTURBED_MS
            } else {
                RESTORE_BOUND_MS
            };
            let (applied, raised) = pause_bound_a(&h, paused_at);
            let raised_a = raised.map_or(0, |(_, a)| a);
            let mut bound_now = applied.max(raised_a).min(permitted.max(6));
            if raised.is_some_and(|(at, _)| h.now.saturating_sub(at) <= grace_ms) {
                bound_now = bound_now.max(raised_a);
            }
            bounds.retain(|(t, _)| h.now.saturating_sub(*t) <= DISTURBED_MS);
            bounds.push((h.now, bound_now));
            let bound = bounds
                .iter()
                .filter(|(t, _)| h.now.saturating_sub(*t) <= grace_ms)
                .map(|(_, a)| *a)
                .max()
                .unwrap_or(bound_now);
            let closure = h.ctl.transitions.iter().rev().find(|t| t.to == 0x03);
            let closed = h.ctl.state == 0x03 && closure.is_some_and(|t| t.at_ms > paused_at);
            if is_pause && closed {
                let closed_by = closure.map(|t| t.cause);
                let by_console = closed_by == Some(Cause::Console);
                let timed = by_console && !disturbed;
                let closed_at = *closed_under_pause_since.get_or_insert(h.now);
                let seen_active = h.link.snapshot().state.is_some_and(|s| {
                    matches!(s.value, 0x01..=0x03) && s.observed_at_ms >= closed_at
                });
                if !seen_active {
                    prop_assert!(
                        !timed || h.now - closed_at <= u64::from(STATUS_MS) + RESTORE_BOUND_MS,
                        "closure under a pause at {closed_at} unseen at {}",
                        h.now
                    );
                }
                prop_assert!(
                    cap <= bound,
                    "relay closed under a pause at {cap} A, bound {bound} A, at {}",
                    h.now
                );
                if seen_active {
                    let since = *seen_active_since.get_or_insert(h.now);
                    prop_assert!(
                        !timed || h.now - since <= RESTORE_BOUND_MS,
                        "relay closed under a pause, seen since {since}, now {}",
                        h.now
                    );
                } else {
                    seen_active_since = None;
                }
            } else {
                closed_under_pause_since = None;
                seen_active_since = None;
            }
        }
        match action {
            Action::Run(a) | Action::Wake(a) => {
                // The charger's target never exceeds its effective cap.
                limits.permitted_ma = limits.permitted_ma.max(u32::from(a) * 1000);
                h.set_console_limits(limits);
                let start = if matches!(action, Action::Wake(_)) {
                    Start::Wake
                } else {
                    Start::Unlock
                };
                want = TargetKind::Run {
                    current_a: a,
                    start,
                };
            }
            Action::Pause => want = TargetKind::Pause,
            Action::Cap(ma) => {
                limits.permitted_ma = ma;
                h.set_console_limits(limits);
                if let TargetKind::Run { current_a, start } = want {
                    let a = u8::try_from(ma / 1000).unwrap_or(u8::MAX).min(current_a);
                    want = TargetKind::Run {
                        current_a: a,
                        start,
                    };
                }
            }
            Action::Console(text) => {
                let sent = h.console_sent.len();
                let _ = h.console(text);
                // A console raise above the run target, or a resume under a pause, reached
                // the controller (the link may restore it in the same instant).
                let resumed = h.console_sent[sent..].iter().any(|c| c.body == "FE");
                reached.1 |= want == TargetKind::Pause && resumed;
                if let TargetKind::Run { current_a, .. } = want {
                    reached.0 |= h.console_sent[sent..]
                        .iter()
                        .any(|c| sc_a(&c.body).is_some_and(|a| a > current_a));
                }
            }
            Action::Fail(f) => {
                disturbed_until = h.now + DISTURBED_MS;
                match f {
                    Failure::Mute(name) => h.ctl.override_next(name, Override::Mute),
                    Failure::ScReplyLost => h.ctl.override_next("SC", Override::ReplyLost),
                    Failure::DropAt => h.ctl.drop_next_at = true,
                    Failure::Delay(ms) => h.delay_next_reply_ms = Some(ms),
                    Failure::BareNak(name) => h.ctl.override_next(name, Override::BareNak),
                    Failure::Ignored(name) => h.ctl.override_next(name, Override::Ok("")),
                    Failure::Reboot if h.ctl.state == 0xFE => {
                        let ab = h.ctl.reboot(h.now, 0xFE);
                        h.inject(&ab);
                        rebooted = true;
                    }
                    Failure::Fault if matches!(h.ctl.state, 0x01..=0x03) => {
                        let at = h.ctl.enter_fault(h.now, 0x06);
                        h.inject(&at);
                        recover_at = Some(h.now + 3000);
                    }
                    Failure::Stall(ms) => {
                        stalled_until = h.now + ms;
                        disturbed_until = disturbed_until.max(stalled_until + DISTURBED_MS);
                    }
                    Failure::LocalWake { at } => {
                        // A lost `$AT` is armed only where one will be sent to drop.
                        if h.ctl.wake_locally(h.now, Cause::Own) && !at && h.ctl.at_events {
                            h.ctl.drop_next_at = true;
                        }
                    }
                    Failure::Reboot | Failure::Fault => {}
                }
            }
        }
        // The core hands its target in at once (the link may act in this instant).
        h.core = (h.now >= stalled_until).then_some(want);
        if h.core.is_some() {
            h.refresh_core();
            h.pump();
        }
        note_nova_fe(&h, &mut fe_seen, &mut fe_target_a);
    }
    Ok(reached)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Reach at the CI case count (measured on mutants, 2026-12-14, round 5; failing runs
    /// of 40 at 64 cases, of 10 at 640): a console `$SC` let through under a pause in any
    /// state (A) 7/40, 8/10; 0x00 taken for asleep (A2) 8/40, 9/10; no cap applied under a
    /// pause (D1) 2/40, 7/10; console `$SC` under a pause not bounded by Nova's current
    /// 1/40, 2/10, nor by the cap 1/40, 6/10. Not reached: a pause `$SC` that raises the
    /// controller, or one that wins the tie against the pause's `$FS`; both, and the two
    /// console bounds, are held by the `link_console` and `charger_console` scenarios. A lost
    /// console `$SC` reply (E) is masked under a pause by the cap rule and held by
    /// `lost_console_current_reply_then_a_wake` below.
    #[test]
    fn console_sets_never_leave_more_current_than_nova_allows(
        at_events in any::<bool>(),
        steps in prop::collection::vec((prop_oneof![0u64..300, 0u64..70_000], action()), 1..14),
    ) {
        let _ = run_restore(at_events, steps)?;
    }
}

/// A sequence that reaches both residuals: a console raise above the run target, and a
/// console resume under a pause.
#[test]
fn restore_property_reaches_r1_and_r2() {
    for at_events in [false, true] {
        let reached = run_restore(
            at_events,
            vec![
                (1000, Action::Console("$SC 24 V")),
                (3000, Action::Pause),
                (61_000, Action::Console("$FE")),
                (8000, Action::Run(10)),
            ],
        )
        .unwrap();
        assert_eq!(reached, (true, true), "$AT {at_events}");
    }
}

/// Design D5 `$SC` under a target other than run, D6 R2 (gap found by the R2 property): a
/// console `$FE` under a pause closes the relay 250 ms after 0x00, and the controller
/// sends no `$AT`; a console `$SC` 1000 ms later must not land on that relay (since round 5
/// it is within Nova's 16 A, so only the state guard is at stake). Reach test of decision
/// A (safety review): the generator's actions find it.
#[test]
fn console_current_after_a_console_resume_under_a_pause() {
    let reached = run_restore(
        false,
        vec![
            (748, Action::Pause),
            (152, Action::Console("$FE")),
            (0, Action::Console("$SC 10 V")),
            (1000, Action::Run(6)),
        ],
    );
    assert_eq!(reached.unwrap(), (false, true));
}

/// Reach test of decision A (code review): charging at 16 A, the pause's `$FS` has no
/// effect (its re-send waits for the rate limit), is lost or refused, or its `$GS` re-read
/// fails, and a console `$SC 10 V` (within Nova's current, round 5) follows at once.
#[test]
fn console_current_while_a_pause_is_not_applied_yet() {
    for lost in [
        Failure::Ignored("FS"),
        Failure::Mute("FS"),
        Failure::BareNak("FS"),
        Failure::Mute("GS"),
    ] {
        for at_events in [false, true] {
            let reached = run_restore(
                at_events,
                vec![
                    (1000, Action::Fail(lost)),
                    (0, Action::Pause),
                    (0, Action::Console("$SC 10 V")),
                    (6000, Action::Run(16)),
                ],
            );
            assert!(reached.is_ok(), "{lost:?} $AT {at_events}: {reached:?}");
        }
    }
}

/// Decision E under a pause: a console `$SC 10 V` whose reply is lost and whose capacity
/// reads fail, then a wake target at 16 A. Since round 5 the unknown capacity makes Nova
/// send its `$SC 16 V` at once under the pause (decision 1), which masks a mutant of E
/// here; E itself is held by `lost_console_current_reply_restored_before_a_due_pulse` and
/// the other `link_console` scenarios.
#[test]
fn lost_console_current_reply_then_a_wake() {
    for at_events in [false, true] {
        let reached = run_restore(
            at_events,
            vec![
                (1000, Action::Pause),
                (3000, Action::Fail(Failure::ScReplyLost)),
                (0, Action::Fail(Failure::Mute("GC"))),
                (0, Action::Fail(Failure::Mute("GC"))),
                (0, Action::Console("$SC 10 V")),
                (2100, Action::Wake(16)),
                (5000, Action::Run(16)),
            ],
        );
        assert!(reached.is_ok(), "$AT {at_events}: {reached:?}");
    }
}

// ---- 2.4 starvation ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Console,
    Link,
}

#[derive(Clone, Debug)]
struct Frame {
    kind: Kind,
    body: String,
    sent_ms: u64,
    /// When its answer reached the link, if within the reply timeout.
    answered_ms: Option<u64>,
}

impl Frame {
    /// When the link closed the exchange: its answer, or the reply timeout.
    fn ended_ms(&self, timeout_ms: u64) -> u64 {
        self.answered_ms.unwrap_or(self.sent_ms + timeout_ms)
    }
}

/// Link + fake controller with delayed answers, a core refreshing its target every second
/// and changing it at the given times, and a console read re-submitted as soon as each ends.
struct Sim {
    link: Link,
    ctl: FakeController,
    now: u64,
    frames: Vec<Frame>,
    /// Answer bytes, their delivery time and the frame they answer, in order (a late one
    /// may still be on its way when the next frame goes out).
    answers: Vec<(u64, Vec<u8>, usize)>,
    delays: Vec<u64>,
    /// Console commands submitted in turn.
    commands: Vec<&'static str>,
    next_command: usize,
    next_delay: usize,
    target_a: u8,
    /// (time handed in, amps), every change the link accepted.
    target_changes: Vec<(u64, u8)>,
    next_refresh_ms: u64,
    console_pending: bool,
    next_id: u32,
}

impl Sim {
    fn new(delays: Vec<u64>, commands: Vec<&'static str>) -> Sim {
        let mut link = Link::new(LinkConfig::default());
        link.set_console_limits(ConsoleLimits {
            ceiling_ma: u32::from(INSTALLER_MAX_A) * 1000,
            permitted_ma: u32::from(INSTALLER_MAX_A) * 1000,
            reset_latch: false,
            enable_not_before_ms: 0,
            update_hold: false,
            rfid_closed: false,
            installer_max_ma: 32_000,
        });
        Sim {
            link,
            ctl: FakeController::charging_v9(),
            now: 0,
            frames: Vec::new(),
            answers: Vec::new(),
            delays,
            commands,
            next_command: 0,
            next_delay: 0,
            target_a: 16,
            target_changes: Vec::new(),
            next_refresh_ms: 0,
            console_pending: false,
            next_id: 0,
        }
    }

    fn set_target(&mut self) {
        let generation = self.link.snapshot().sync_generation;
        let kind = TargetKind::Run {
            current_a: self.target_a,
            start: Start::Unlock,
        };
        self.link.set_target(self.now, Target { generation, kind });
    }

    fn console(&mut self) {
        while let Some(_outcome) = self.link.take_console_outcome() {
            self.console_pending = false;
        }
        if self.console_pending {
            return;
        }
        self.next_id += 1;
        let text = self.commands[self.next_command % self.commands.len()];
        self.next_command += 1;
        let request = ConsoleRequest {
            id: self.next_id,
            command: ConsoleCommand::parse(text.as_bytes()).unwrap(),
            send_by_ms: self.now + CONSOLE_SEND_WINDOW_MS,
        };
        self.console_pending = self.link.submit_console(self.now, request).is_ok();
    }

    /// One instant: answer due, core refresh, console, then frames.
    fn step(&mut self, changes: &mut Vec<(u64, u8)>) {
        self.ctl.tick(self.now);
        let timeout_ms = u64::from(self.link.config().reply_timeout_ms);
        while self
            .answers
            .first()
            .is_some_and(|(at, _, _)| *at <= self.now)
        {
            let (_, bytes, i) = self.answers.remove(0);
            self.link.handle_bytes(self.now, &bytes);
            if let Some(f) = self.frames.get_mut(i) {
                if self.now < f.sent_ms + timeout_ms {
                    f.answered_ms = Some(self.now);
                }
            }
        }
        let wake_at = self.ctl.take_wake_at();
        if !wake_at.is_empty() {
            self.link.handle_bytes(self.now, &wake_at);
        }
        while changes.first().is_some_and(|(t, _)| *t <= self.now) {
            let (_, a) = changes.remove(0);
            if self.link.health() == Health::Up && a != self.target_a {
                self.target_a = a;
                self.target_changes.push((self.now, a));
            }
            self.set_target();
            self.next_refresh_ms = self.now + 1000;
        }
        if self.now >= self.next_refresh_ms {
            self.set_target();
            self.next_refresh_ms = self.now + 1000;
        }
        self.console();
        self.link.handle_tick(self.now);
        if let Some(frame) = self.link.poll_transmit(self.now) {
            let kind = if self.link.console_send_by().is_some() {
                Kind::Console
            } else {
                Kind::Link
            };
            let (body, _) = parse_frame(frame.as_bytes());
            let bytes = self.ctl.on_frame(self.now, frame.as_bytes());
            let delay = self.delays[self.next_delay % self.delays.len()];
            self.next_delay += 1;
            // Answers keep their order on the wire.
            let at = self
                .answers
                .last()
                .map_or(self.now + delay, |(last, _, _)| {
                    (*last).max(self.now + delay)
                });
            self.answers.push((at, bytes, self.frames.len()));
            self.frames.push(Frame {
                kind,
                body,
                sent_ms: self.now,
                answered_ms: None,
            });
            // A new frame may be due at once after this one is answered: no time passes
            // here, the next step delivers.
        }
    }

    fn run(&mut self, until_ms: u64, mut changes: Vec<(u64, u8)>) {
        while self.now < until_ms {
            self.step(&mut changes);
            let mut next = until_ms.min(self.next_refresh_ms);
            if let Some(d) = self.link.next_deadline_ms() {
                next = next.min(d.max(self.now + 1));
            }
            if let Some((at, _, _)) = self.answers.first() {
                next = next.min((*at).max(self.now + 1));
            }
            if let Some(e) = self.ctl.next_event_ms() {
                next = next.min(e.max(self.now + 1));
            }
            if let Some((t, _)) = changes.first() {
                next = next.min((*t).max(self.now + 1));
            }
            self.now = next.max(self.now + 1);
        }
    }
}

/// Returns the number of console frames sent.
fn starvation(
    delays: Vec<u64>,
    commands: Vec<&'static str>,
    changes: Vec<(u64, u8)>,
) -> Result<usize, TestCaseError> {
    let cfg = LinkConfig::default();
    let timeout = u64::from(cfg.reply_timeout_ms);
    let pulse_ms = u64::from(cfg.heartbeat_interval_s) * 1000 / 3;
    let mut sim = Sim::new(delays, commands);
    sim.run(60_000, changes);
    let frames = &sim.frames;
    let synced_at = frames
        .iter()
        .find(|f| f.body.starts_with("SC "))
        .map(|f| f.sent_ms)
        .expect("synced and applied");
    let console: Vec<&Frame> = frames.iter().filter(|f| f.kind == Kind::Console).collect();
    // Console exchanges 1000 ms apart, end to start.
    for pair in console.windows(2) {
        let end = pair[0].ended_ms(timeout);
        prop_assert!(
            pair[1].sent_ms >= end + CONSOLE_GAP_MS,
            "console at {} after one ended at {end}",
            pair[1].sent_ms
        );
    }
    // Mirrors of the link's due times, from the frames and their answers.
    let polls: [(&str, u64); 5] = [
        ("GG", 1000),
        ("GS", 5000),
        ("GU", 10_000),
        ("GP", 30_000),
        // State C: the active `$GC` period.
        ("GC", 5000),
    ];
    // The last link frame `body` sent before frame `index` (same ms included).
    let last_before = |body: &str, index: usize| {
        frames[..index]
            .iter()
            .rev()
            .find(|f| f.kind == Kind::Link && f.body == body)
    };
    // Mirror of a poll's due time before frame `index`. A resync read sets no poll due time
    // (the sync does): mirrored from the first poll after it. An answered poll is due one
    // period after its answer; a failed one leaves that due time as it was, but a failed
    // `$GS` waits for its 1000 ms retry spacing (a `$GS` sent as a console refresh fails the
    // same way). A console `$SC` that timed out makes `$GC` due at once.
    let poll_due = |body: &str, period: u64, index: usize| -> Option<u64> {
        let polls: Vec<&Frame> = frames[..index]
            .iter()
            .filter(|f| f.kind == Kind::Link && f.body == body && f.sent_ms >= synced_at)
            .collect();
        let answered = polls.iter().rposition(|p| p.answered_ms.is_some());
        let mut due = answered
            .and_then(|i| polls[i].answered_ms)
            .map(|a| a + period);
        for p in &polls[answered.map_or(0, |i| i + 1)..] {
            let retry = p.ended_ms(timeout) + if body == "GS" { 1000 } else { 0 };
            due = Some(due.map_or(retry, |d| d.max(retry)));
        }
        if body == "GC" {
            let since = polls.last().map_or(synced_at, |p| p.sent_ms);
            let lost_console_sc = frames[..index].iter().find(|f| {
                f.kind == Kind::Console
                    && f.body.starts_with("SC ")
                    && f.answered_ms.is_none()
                    && f.sent_ms > since
            });
            if let Some(f) = lost_console_sc {
                due = Some(due.map_or(f.ended_ms(timeout), |d| d.min(f.ended_ms(timeout))));
            }
        }
        due
    };
    // The current of the last `$SC n V` written before `t`, by anyone (the controller's
    // capacity) or by the link itself (a console `$SC` below the target is kept, design
    // D6: it leaves nothing due for the link).
    let written_by_before = |link_only: bool, t: u64| {
        frames
            .iter()
            .rev()
            .filter(|f| f.sent_ms < t && (!link_only || f.kind == Kind::Link))
            .find_map(|f| {
                f.body
                    .strip_prefix("SC ")
                    .and_then(|r| r.strip_suffix(" V"))
                    .and_then(|n| n.parse::<u8>().ok())
            })
    };
    let written_before = |t: u64| written_by_before(false, t);
    // A `$SC` of the link timed out between one exchange before `from` and `to`.
    let lost_current = |from: u64, to: u64| {
        frames.iter().any(|f| {
            f.kind == Kind::Link
                && f.body.starts_with("SC ")
                && f.answered_ms.is_none()
                && f.sent_ms + timeout >= from
                && f.sent_ms <= to
        })
    };
    for (index, c) in frames
        .iter()
        .enumerate()
        .filter(|(_, f)| f.kind == Kind::Console)
    {
        let t = c.sent_ms;
        if t < synced_at + 1000 {
            continue;
        }
        for (body, period) in polls {
            if let Some(due) = poll_due(body, period, index) {
                prop_assert!(t < due, "console at {t} while {body} was due at {due}");
            }
        }
        if let Some(p) = last_before("SY", index) {
            let due = p.sent_ms + pulse_ms;
            prop_assert!(t < due, "console at {t} while a pulse was due at {due}");
        }
        let changes = &sim.target_changes;
        for (i, (changed, a)) in changes.iter().enumerate().filter(|(_, (c, _))| *c <= t) {
            if written_by_before(true, *changed) == Some(*a) {
                // Nova applied that value already: nothing to write.
                continue;
            }
            if lost_current(*changed, t) {
                // A `$SC` of the link timed out around the change: the controller may have
                // run it, and a capacity read below the applied value is a clamp to the
                // link (`m1-charge-control` D3), so it may rightly have nothing due. The
                // link's own invariants cover that path.
                continue;
            }
            let applied = frames
                .iter()
                .any(|f| f.body == format!("SC {a} V") && f.sent_ms >= *changed && f.sent_ms <= t);
            let replaced = changes[i + 1..].iter().any(|(c2, _)| *c2 <= t);
            prop_assert!(
                applied || replaced,
                "console at {t} before the {a} A target of {changed} was written"
            );
        }
    }
    // A target decrease is written within one exchange of its arrival (unless a `$SC` of
    // the link timed out around it, as above: the link learns the capacity at its next
    // `$GC`, an `m1-charge-control` path outside the console's).
    let mut previous = 16;
    for (i, (changed, a)) in sim.target_changes.iter().enumerate() {
        if *a < previous
            && written_before(*changed).is_none_or(|w| w > *a)
            && !lost_current(*changed, changed + timeout)
        {
            // Written for this change, not for a later one back to the same value.
            let replaced_at = sim.target_changes.get(i + 1).map(|(c2, _)| *c2);
            let written = frames
                .iter()
                .filter(|f| replaced_at.is_none_or(|r| f.sent_ms < r))
                .find(|f| f.body == format!("SC {a} V") && f.sent_ms >= *changed)
                .map(|f| f.sent_ms);
            let limit = changed + timeout;
            match (written, replaced_at) {
                (Some(w), _) => {
                    prop_assert!(w <= limit, "{a} A decrease at {changed} written at {w}");
                }
                (None, Some(r)) => prop_assert!(
                    r <= limit,
                    "{a} A decrease at {changed} unwritten until replaced at {r}"
                ),
                (None, None) => prop_assert!(false, "{a} A decrease at {changed} never written"),
            }
        }
        previous = *a;
    }
    // Pulses: interval/3 plus one exchange in flight and one control frame before them.
    let pulses: Vec<u64> = frames
        .iter()
        .filter(|f| f.body == "SY")
        .map(|f| f.sent_ms)
        .collect();
    // Not vacuous even with a slow controller (a resync of ≈ 2 s exchanges ends ≈ 20 s
    // in): two pulses at least, and none overdue at the end of the run.
    prop_assert!(pulses.len() >= 2, "{pulses:?}");
    let mut spans = pulses.clone();
    spans.push(60_000);
    for pair in spans.windows(2) {
        // Control frames go before a due pulse (link design); a target changed while one is
        // in flight adds another. The console adds none: checked above.
        let due = pair[0] + pulse_ms;
        let controls = frames
            .iter()
            .filter(|f| f.sent_ms >= due && f.sent_ms < pair[1])
            .filter(|f| ["SC ", "FS", "FE"].iter().any(|p| f.body.starts_with(p)))
            .count();
        // Each frame that timed out since the previous pulse held the line for a timeout.
        let failed = frames
            .iter()
            .filter(|f| f.sent_ms >= pair[0] && f.sent_ms < pair[1] && f.answered_ms.is_none())
            .count();
        let bound = pulse_ms + timeout * (1 + controls.max(1) as u64 + failed as u64);
        prop_assert!(
            pair[1] - pair[0] <= bound,
            "pulses at {} and {}",
            pair[0],
            pair[1]
        );
    }
    Ok(console.len())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn scenario_console_flood_does_not_starve_the_link(
        delays in prop::collection::vec((0u64..2000, prop::bool::weighted(0.2)), 1..40),
        commands in prop::collection::vec(console_command(), 1..6),
        changes in prop::collection::vec((2000u64..58_000, 6u8..=32), 0..12),
    ) {
        let mut changes = changes;
        changes.sort_by_key(|(t, _)| *t);
        starvation(timeouts_apart(delays), commands, changes)?;
    }
}

/// Reads and sets. `$FE` on the charging controller is a run-state set that reads the state
/// at its pick and changes nothing (v9 `Enable()` acts only from sleeping or disabled), so
/// the poll mirrors keep the periods of state C.
fn console_command() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("$GE"),
        Just("$GS"),
        Just("$SC 10 V"),
        Just("$SC 20 V"),
        Just("$SC 32 V"),
        Just("$FE"),
    ]
}

/// Reply delays, the flagged ones past the 2000 ms timeout, but only at odd positions: no
/// two timeouts in a row (the delays repeat), so the link stays up (3 failures take it
/// down) and the bounds stay those of a synced link.
fn timeouts_apart(delays: Vec<(u64, bool)>) -> Vec<u64> {
    delays
        .into_iter()
        .enumerate()
        .map(|(i, (d, late))| {
            if late && i % 2 == 1 {
                2100 + d % 500
            } else {
                d
            }
        })
        .collect()
}

/// Not vacuous: with a quick controller the console gets about one exchange per second.
#[test]
fn console_flood_is_sent_when_the_link_is_idle() {
    let sent = starvation(
        vec![30, 40, 25],
        vec!["$GE"],
        vec![(20_000, 10), (40_000, 20)],
    )
    .unwrap();
    assert!(sent >= 40, "{sent} console frames in 60 s");
    // With sets (each run-state command reading the state at its pick) and timeouts.
    let sent = starvation(
        vec![30, 2200, 25, 40],
        vec!["$SC 20 V", "$FE", "$GE"],
        vec![(20_000, 10), (40_000, 20)],
    )
    .unwrap();
    assert!(sent >= 10, "{sent} console frames in 60 s");
}
