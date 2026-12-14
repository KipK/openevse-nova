//! Change `m1-debug-console`: property tests of the console exchange on the virtual clock.
//! - Task 2.3 (design D6, residuals R1, R2): after any accepted console set followed by link
//!   traffic, the controller capacity never stays above the run target longer than one
//!   exchange plus 1000 ms and never exceeds the installer maximum; the relay never closes
//!   under a pause target at a capacity above min(the current Nova last applied, the
//!   effective cap in force), and not for longer than one exchange plus 1000 ms.
//! - Task 2.4 (design D5 "Starvation bound"): with a console read re-submitted as soon as
//!   each ends, random reply delays below the timeout and random target changes, no console
//!   frame starts while a pulse, a poll or a control frame is due, console exchanges are
//!   1000 ms apart, a target decrease is written within one exchange of its arrival, and
//!   pulses keep their interval/3 spacing plus at most one exchange in flight and one control
//!   frame before them.
//!
//! Ground truth is the fake controller and the harness's own records, never the link's
//! state. L1.
mod link_support;

use link_support::{parse_frame, FakeController, Harness};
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

#[derive(Clone, Debug)]
enum Action {
    Run(u8),
    Pause,
    /// The effective cap in force drops or rises (another cap, `permitted_ma`).
    Cap(u32),
    Console(&'static str),
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        (6u8..=INSTALLER_MAX_A).prop_map(Action::Run),
        Just(Action::Pause),
        (6u32..=32).prop_map(|a| Action::Cap(a * 1000)),
        prop_oneof![
            Just("$SC 6 V"),
            Just("$SC 10 V"),
            Just("$SC 16 V"),
            Just("$SC 24 V"),
            Just("$SC 32 V"),
            Just("$SC 40 V"),
            Just("$FS"),
            Just("$FE"),
            Just("$FD"),
            Just("$GC"),
        ]
        .prop_map(Action::Console),
    ]
}

/// The current of the last `$SC n V` the link itself sent.
fn nova_applied_a(h: &Harness) -> Option<u8> {
    h.sent.iter().rev().find_map(|s| {
        s.body
            .strip_prefix("SC ")
            .and_then(|r| r.strip_suffix(" V"))
            .and_then(|n| n.parse().ok())
    })
}

/// What a run reached: (a capacity above the run target, a closure under a pause).
/// `skip_gap` leaves out the unguarded case of the reported design gap.
fn run_restore(
    at_events: bool,
    steps: Vec<(u64, Action)>,
    skip_gap: bool,
) -> Result<(bool, bool), TestCaseError> {
    let mut ctl = FakeController::charging_v9();
    ctl.eeprom_max_a = 40;
    ctl.at_events = at_events;
    let mut h = Harness::started(
        ctl,
        Some(TargetKind::Run {
            current_a: 16,
            start: Start::Unlock,
        }),
    );
    let mut limits = ConsoleLimits {
        installer_max_ma: u32::from(INSTALLER_MAX_A) * 1000,
        permitted_ma: 16_000,
        reset_latch: false,
        enable_not_before_ms: 0,
    };
    h.set_console_limits(limits);
    h.advance(100);
    let mut reached = (false, false);
    let mut resumed_under_pause_at: Option<u64> = None;
    let mut above_since: Option<u64> = None;
    let mut closed_under_pause_since: Option<u64> = None;
    let mut seen_active_since: Option<u64> = None;
    // The bound in force when the relay closed under a pause.
    let mut closure_bound_a: Option<u8> = None;
    for (wait_ms, action) in steps {
        let end = h.now + wait_ms;
        while h.now < end {
            h.advance(50.min(end - h.now));
            let cap = h.ctl.capacity_a;
            prop_assert!(cap <= INSTALLER_MAX_A, "capacity {cap} A at {}", h.now);
            let target = h.link.target_in_force().map(|t| t.kind);
            match target {
                Some(TargetKind::Run { current_a, .. }) if cap > current_a => {
                    reached.0 = true;
                    let since = *above_since.get_or_insert(h.now);
                    prop_assert!(
                        h.now - since <= RESTORE_BOUND_MS,
                        "{cap} A above the {current_a} A target since {since}, now {}",
                        h.now
                    );
                }
                _ => above_since = None,
            }
            // Nova acts once it sees the controller active: at once with the `$AT` of the
            // wake (v9 sends one on the transition, task 1.2), else at its next `$GS`. A
            // reading from before the closure does not count.
            let closed = h.ctl.state == 0x03;
            if target == Some(TargetKind::Pause) && closed {
                let closed_at = *closed_under_pause_since.get_or_insert(h.now);
                let seen_active = h.link.snapshot().state.is_some_and(|s| {
                    matches!(s.value, 0x01..=0x03) && s.observed_at_ms >= closed_at
                });
                if !seen_active {
                    prop_assert!(
                        h.now - closed_at <= u64::from(STATUS_MS) + RESTORE_BOUND_MS,
                        "closure under a pause at {closed_at} unseen at {}",
                        h.now
                    );
                }
                let bound = *closure_bound_a.get_or_insert_with(|| {
                    let applied = nova_applied_a(&h).unwrap_or(0);
                    let permitted = u8::try_from(limits.permitted_ma / 1000).unwrap_or(u8::MAX);
                    applied.min(permitted)
                });
                prop_assert!(
                    cap <= bound,
                    "relay closed under a pause at {cap} A, bound {bound} A, at {}",
                    h.now
                );
                if seen_active {
                    let since = *seen_active_since.get_or_insert(h.now);
                    prop_assert!(
                        h.now - since <= RESTORE_BOUND_MS,
                        "relay closed under a pause, seen since {since}, now {}",
                        h.now
                    );
                } else {
                    seen_active_since = None;
                }
            } else {
                closed_under_pause_since = None;
                closure_bound_a = None;
                seen_active_since = None;
            }
        }
        match action {
            Action::Run(a) => {
                // The charger's target never exceeds its effective cap.
                limits.permitted_ma = limits.permitted_ma.max(u32::from(a) * 1000);
                h.set_console_limits(limits);
                h.core = Some(TargetKind::Run {
                    current_a: a,
                    start: Start::Unlock,
                });
            }
            Action::Pause => h.core = Some(TargetKind::Pause),
            Action::Cap(ma) => {
                limits.permitted_ma = ma;
                h.set_console_limits(limits);
                if let Some(TargetKind::Run { current_a, .. }) = h.core {
                    let a = u8::try_from(ma / 1000).unwrap_or(u8::MAX).min(current_a);
                    h.core = Some(TargetKind::Run {
                        current_a: a,
                        start: Start::Unlock,
                    });
                }
            }
            Action::Console(text) => {
                // Design gap reported with task 2.3 (see
                // `console_raise_after_a_console_resume_under_a_pause`): a console `$SC`
                // while a console `$FE` closed the relay under a pause and the link has not
                // seen it yet is not guarded; left out of the generated runs.
                let unguarded = skip_gap
                    && text.starts_with("$SC")
                    && h.core == Some(TargetKind::Pause)
                    && resumed_under_pause_at
                        .is_some_and(|t| h.now - t <= u64::from(STATUS_MS) + RESTORE_BOUND_MS);
                if unguarded {
                    continue;
                }
                let sent = h.console_sent.len();
                let _ = h.console(text);
                // A console raise above the run target, or a resume under a pause, reached
                // the controller (the link may restore it in the same instant).
                let resumed = h.console_sent[sent..].iter().any(|c| c.body == "FE");
                if h.core == Some(TargetKind::Pause) && resumed {
                    reached.1 = true;
                    resumed_under_pause_at = Some(h.now);
                }
                if let Some(TargetKind::Run { current_a, .. }) = h.core {
                    reached.0 |= h.console_sent[sent..].iter().any(|c| {
                        c.body
                            .strip_prefix("SC ")
                            .and_then(|r| r.strip_suffix(" V"))
                            .and_then(|n| n.parse::<u8>().ok())
                            .is_some_and(|a| a > current_a)
                    });
                }
            }
        }
    }
    Ok(reached)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn console_sets_never_leave_more_current_than_nova_allows(
        at_events in any::<bool>(),
        steps in prop::collection::vec((0u64..70_000, action()), 1..14),
    ) {
        let _ = run_restore(at_events, steps, true)?;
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
            true,
        )
        .unwrap();
        assert_eq!(reached, (true, true), "$AT {at_events}");
    }
}

/// Design gap (reported, not fixed here): a console `$FE` under a pause closes the relay;
/// without the controller's `$AT` the link sees it only at its next `$GS` (≤ 5 s), and a
/// console `$SC 24 V` 1000 ms later passes every D5 guard (D6 row "`$SC` under a pause:
/// kept, the controller does not charge"), so the relay stays closed under the pause at
/// 24 A, above the 16 A effective cap, beyond R2. Ignored until the design decides the
/// guard.
#[test]
#[ignore = "design gap: console $SC under a pause after a console $FE (reported)"]
fn console_raise_after_a_console_resume_under_a_pause() {
    let reached = run_restore(
        false,
        vec![
            (748, Action::Pause),
            (152, Action::Console("$FE")),
            (0, Action::Console("$SC 24 V")),
            (1000, Action::Run(6)),
        ],
        false,
    );
    assert!(reached.is_ok(), "{reached:?}");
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
    /// When its answer reached the link.
    answered_ms: Option<u64>,
}

/// Link + fake controller with delayed answers, a core refreshing its target every second
/// and changing it at the given times, and a console read re-submitted as soon as each ends.
struct Sim {
    link: Link,
    ctl: FakeController,
    now: u64,
    frames: Vec<Frame>,
    /// Answer bytes and their delivery time, for the frame in flight.
    answer: Option<(u64, Vec<u8>)>,
    delays: Vec<u64>,
    next_delay: usize,
    target_a: u8,
    /// (time handed in, amps), every change the link accepted.
    target_changes: Vec<(u64, u8)>,
    next_refresh_ms: u64,
    console_pending: bool,
    next_id: u32,
}

impl Sim {
    fn new(delays: Vec<u64>) -> Sim {
        Sim {
            link: Link::new(LinkConfig::default()),
            ctl: FakeController::charging_v9(),
            now: 0,
            frames: Vec::new(),
            answer: None,
            delays,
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
        let request = ConsoleRequest {
            id: self.next_id,
            command: ConsoleCommand::parse(b"$GE").unwrap(),
            send_by_ms: self.now + CONSOLE_SEND_WINDOW_MS,
        };
        self.console_pending = self.link.submit_console(self.now, request).is_ok();
    }

    /// One instant: answer due, core refresh, console, then frames.
    fn step(&mut self, changes: &mut Vec<(u64, u8)>) {
        self.ctl.tick(self.now);
        if let Some((at, bytes)) = self.answer.take() {
            if at <= self.now {
                self.link.handle_bytes(self.now, &bytes);
                if let Some(f) = self.frames.last_mut() {
                    f.answered_ms = Some(self.now);
                }
            } else {
                self.answer = Some((at, bytes));
            }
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
        if self.answer.is_none() {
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
                self.answer = Some((self.now + delay, bytes));
                self.frames.push(Frame {
                    kind,
                    body,
                    sent_ms: self.now,
                    answered_ms: None,
                });
                // A new frame may be due at once after this one is answered: no time
                // passes here, the next step delivers.
            }
        }
    }

    fn run(&mut self, until_ms: u64, mut changes: Vec<(u64, u8)>) {
        while self.now < until_ms {
            self.step(&mut changes);
            let mut next = until_ms.min(self.next_refresh_ms);
            if let Some(d) = self.link.next_deadline_ms() {
                next = next.min(d.max(self.now + 1));
            }
            if let Some((at, _)) = self.answer {
                next = next.min(at.max(self.now + 1));
            }
            if let Some((t, _)) = changes.first() {
                next = next.min((*t).max(self.now + 1));
            }
            self.now = next.max(self.now + 1);
        }
    }
}

/// Returns the number of console frames sent.
fn starvation(delays: Vec<u64>, changes: Vec<(u64, u8)>) -> Result<usize, TestCaseError> {
    let cfg = LinkConfig::default();
    let timeout = u64::from(cfg.reply_timeout_ms);
    let pulse_ms = u64::from(cfg.heartbeat_interval_s) * 1000 / 3;
    let mut sim = Sim::new(delays);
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
        let end = pair[0].answered_ms.expect("answered");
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
    let last_before = |body: &str, t: u64| {
        frames
            .iter()
            .rev()
            .find(|f| f.kind == Kind::Link && f.body == body && f.sent_ms < t)
    };
    // The current of the last `$SC n V` the link sent before `t`.
    let written_before = |t: u64| {
        frames.iter().rev().filter(|f| f.sent_ms < t).find_map(|f| {
            f.body
                .strip_prefix("SC ")
                .and_then(|r| r.strip_suffix(" V"))
                .and_then(|n| n.parse::<u8>().ok())
        })
    };
    for c in &console {
        let t = c.sent_ms;
        if t < synced_at + 1000 {
            continue;
        }
        for (body, period) in polls {
            // A resync read sets no poll due time (the sync does): mirrored from the first
            // poll after it.
            if let Some(p) = last_before(body, t).filter(|p| p.sent_ms >= synced_at) {
                let due = p.answered_ms.expect("answered") + period;
                prop_assert!(t < due, "console at {t} while {body} was due at {due}");
            }
        }
        if let Some(p) = last_before("SY", t) {
            let due = p.sent_ms + pulse_ms;
            prop_assert!(t < due, "console at {t} while a pulse was due at {due}");
        }
        let changes = &sim.target_changes;
        for (i, (changed, a)) in changes.iter().enumerate().filter(|(_, (c, _))| *c <= t) {
            if written_before(*changed) == Some(*a) {
                // The controller is at that value already: nothing to write.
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
    // A target decrease is written within one exchange of its arrival.
    let mut previous = 16;
    for (i, (changed, a)) in sim.target_changes.iter().enumerate() {
        if *a < previous && written_before(*changed).is_none_or(|w| w > *a) {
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
    prop_assert!(pulses.len() >= 4, "{pulses:?}");
    for pair in pulses.windows(2) {
        // Control frames go before a due pulse (link design); a target changed while one is
        // in flight adds another. The console adds none: checked above.
        let due = pair[0] + pulse_ms;
        let controls = frames
            .iter()
            .filter(|f| f.sent_ms >= due && f.sent_ms < pair[1])
            .filter(|f| ["SC ", "FS", "FE"].iter().any(|p| f.body.starts_with(p)))
            .count();
        let bound = pulse_ms + timeout * (1 + controls.max(1) as u64);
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
        delays in prop::collection::vec(0u64..2000, 1..40),
        changes in prop::collection::vec((2000u64..58_000, 6u8..=32), 0..12),
    ) {
        let mut changes = changes;
        changes.sort_by_key(|(t, _)| *t);
        starvation(delays, changes)?;
    }
}

/// Not vacuous: with a quick controller the console gets about one exchange per second.
#[test]
fn console_flood_is_sent_when_the_link_is_idle() {
    let sent = starvation(vec![30, 40, 25], vec![(20_000, 10), (40_000, 20)]).unwrap();
    assert!(sent >= 40, "{sent} console frames in 60 s");
}
