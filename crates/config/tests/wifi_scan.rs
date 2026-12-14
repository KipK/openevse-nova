//! L1: the Wi-Fi scan gate and mailbox (change `m1-web-ui`, design D10, task 3.2; specs `network`
//! "A Wi-Fi scan leaves the radio policy unchanged" and `local-api` "A busy or failed scan is
//! refused without waiting"), with the time injected, the way the `wifi` task drives them.
use config::wifi::{
    Action, Activity, Admission, Radio, Refused, ScanAnswer, ScanEnd, ScanEntry, ScanGate,
    ScanMailbox, ScanVerdict, WifiPolicy, SCAN_BOUND_MS, SCAN_COOLDOWN_MS, SCAN_MAX_ENTRIES,
    SCAN_MIN_MS, SCAN_REPLY_BOUND_MS, SCAN_SPACING_MS,
};

/// A scan that starts at `t` and ends at `t + ms` with `end`.
fn scan(g: &mut ScanGate, t: u64, ms: u64, end: ScanEnd) -> ScanVerdict {
    assert_eq!(g.admit(t), Admission::Run, "admitted at {t}");
    assert_eq!(g.activity(), Activity::Scanning);
    g.scan_ended(t + ms, end)
}

#[test]
fn constants_are_the_designs() {
    assert_eq!(SCAN_BOUND_MS, 5_000);
    assert_eq!(SCAN_SPACING_MS, 3_000);
    assert_eq!(SCAN_COOLDOWN_MS, 10_000);
    assert_eq!(SCAN_MIN_MS, 100);
    assert_eq!(SCAN_REPLY_BOUND_MS, 6_000);
}

#[test]
fn scenario_scans_back_to_back() {
    // F-I2: busy for 3 s after a completed scan, then it runs.
    let mut g = ScanGate::new();
    assert_eq!(
        scan(&mut g, 1_000, 500, ScanEnd::Result),
        ScanVerdict::Reply
    );
    // Ended at 1,500: 1 s later it is refused, and a refusal changes nothing.
    assert!(!g.is_idle(2_500));
    assert_eq!(g.admit(2_500), Admission::Busy);
    assert_eq!(g.admit(4_499), Admission::Busy);
    assert_eq!(g.activity(), Activity::Idle);
    assert!(g.is_idle(4_500));
    assert_eq!(g.admit(4_500), Admission::Run);
}

#[test]
fn scenario_two_scans() {
    let mut g = ScanGate::new();
    assert_eq!(g.admit(0), Admission::Run);
    // A second request while one runs: busy at once, the first is untouched.
    assert!(!g.is_idle(10));
    assert_eq!(g.admit(10), Admission::Busy);
    assert_eq!(g.admit(4_000), Admission::Busy);
    assert_eq!(g.scan_ended(500, ScanEnd::Result), ScanVerdict::Reply);
}

#[test]
fn scenario_scan_after_a_timed_out_scan() {
    let mut g = ScanGate::new();
    // The scan ran its whole bound and the future was dropped.
    assert_eq!(
        scan(&mut g, 0, SCAN_BOUND_MS, ScanEnd::TimedOut),
        ScanVerdict::Failed
    );
    // 3 s later (the spacing would be over): still busy, the radio is not touched.
    assert_eq!(g.admit(5_000 + 3_000), Admission::Busy);
    assert_eq!(g.activity(), Activity::Idle);
    assert_eq!(g.admit(5_000 + 9_999), Admission::Busy);
    // 10 s after the timeout it runs.
    assert!(g.is_idle(5_000 + 10_000));
    assert_eq!(g.admit(5_000 + 10_000), Admission::Run);
}

#[test]
fn scenario_instant_empty_result() {
    // 0 ms, empty or not: a failure, not a list (the leftover of a dropped scan, F19 (5)).
    let mut g = ScanGate::new();
    assert_eq!(scan(&mut g, 7_000, 0, ScanEnd::Result), ScanVerdict::Failed);
    let mut g = ScanGate::new();
    assert_eq!(
        scan(&mut g, 0, SCAN_MIN_MS - 1, ScanEnd::Result),
        ScanVerdict::Failed
    );
    // The floor itself and above are answers (an empty list after a normal duration is valid).
    let mut g = ScanGate::new();
    assert_eq!(
        scan(&mut g, 0, SCAN_MIN_MS, ScanEnd::Result),
        ScanVerdict::Reply
    );
    // The leftover of a dropped scan means a real scan probably still runs in the driver (probe
    // 0.3: 0 networks at 5-6 ms): the 10 s cool-down applies, not only the 3 s spacing, and a
    // due station attempt waits for it.
    let mut g = ScanGate::new();
    scan(&mut g, 0, 0, ScanEnd::Result);
    assert_eq!(g.connect_hold_until_ms(1), Some(SCAN_COOLDOWN_MS));
    assert_eq!(g.admit(3_000), Admission::Busy);
    assert_eq!(g.admit(SCAN_COOLDOWN_MS - 1), Admission::Busy);
    assert_eq!(g.admit(SCAN_COOLDOWN_MS), Admission::Run);
    // A result at the floor is a normal one: the spacing only, no hold.
    let mut g = ScanGate::new();
    scan(&mut g, 0, SCAN_MIN_MS, ScanEnd::Result);
    assert_eq!(g.connect_hold_until_ms(SCAN_MIN_MS + 1), None);
    assert_eq!(g.admit(SCAN_MIN_MS + SCAN_SPACING_MS), Admission::Run);
}

#[test]
fn a_request_refused_for_want_of_heap_starts_the_spacing() {
    // The handlers are then answered `busy` at once from the published flag, so the task is not
    // woken for each retry; no cool-down, no hold on a station attempt.
    let mut g = ScanGate::new();
    g.heap_refused(1_000);
    assert!(!g.is_idle(1_000 + SCAN_SPACING_MS - 1));
    assert!(g.is_idle(1_000 + SCAN_SPACING_MS));
    assert_eq!(g.next_deadline_ms(1_001), Some(1_000 + SCAN_SPACING_MS));
    assert_eq!(g.connect_hold_until_ms(1_001), None);
}

#[test]
fn a_driver_error_is_a_failure_with_the_spacing() {
    let mut g = ScanGate::new();
    assert_eq!(
        scan(&mut g, 0, 0, ScanEnd::DriverError),
        ScanVerdict::Failed
    );
    assert_eq!(g.admit(2_999), Admission::Busy);
    assert_eq!(g.admit(3_000), Admission::Run);
    // An error after a long time is a failure too, never a list.
    let mut g = ScanGate::new();
    assert_eq!(
        scan(&mut g, 0, 4_000, ScanEnd::DriverError),
        ScanVerdict::Failed
    );
}

#[test]
fn a_scan_end_nobody_started_changes_nothing() {
    let mut g = ScanGate::new();
    assert_eq!(g.scan_ended(5, ScanEnd::TimedOut), ScanVerdict::Failed);
    assert!(g.is_idle(5), "no cool-down from a scan that never ran");
    assert_eq!(g.connect_hold_until_ms(5), None);
}

#[test]
fn a_station_attempt_and_a_radio_retry_are_busy() {
    let mut g = ScanGate::new();
    g.connect_started();
    assert_eq!(g.activity(), Activity::Connecting);
    assert!(!g.is_idle(1_000));
    // A 20 s attempt: busy for all of it, then idle at once (no spacing after an attempt).
    assert_eq!(g.admit(19_999), Admission::Busy);
    g.connect_ended();
    assert!(g.is_idle(20_000));
    g.radio_retry_started();
    assert_eq!(g.activity(), Activity::RadioRetry);
    assert_eq!(g.admit(20_100), Admission::Busy);
    g.radio_retry_ended();
    assert_eq!(g.admit(25_000), Admission::Run);
}

#[test]
fn the_gate_wakes_the_task_when_it_turns_idle() {
    let mut g = ScanGate::new();
    assert_eq!(g.next_deadline_ms(0), None);
    scan(&mut g, 0, 500, ScanEnd::Result);
    assert_eq!(g.next_deadline_ms(600), Some(3_500));
    assert_eq!(g.next_deadline_ms(3_500), None);
    // Busy with something else: only its ending changes it.
    g.connect_started();
    assert_eq!(g.next_deadline_ms(600), None);
}

/// The `wifi` task's decisions around the policy: the loop of `wifi_task`, with time injected.
/// A scan request is `(due_ms, scan_ms, end)`; a scan blocks the task for `scan_ms`.
struct Task {
    policy: WifiPolicy,
    gate: ScanGate,
    now: u64,
    /// Start of every station attempt.
    attempts: Vec<u64>,
    radio: Vec<Radio>,
}

impl Task {
    fn new(has_ssid: bool) -> Task {
        let mut t = Task {
            policy: WifiPolicy::new(0, has_ssid),
            gate: ScanGate::new(),
            now: 0,
            attempts: Vec::new(),
            radio: Vec::new(),
        };
        if let Action::ApplyRadio(r) = t.policy.poll(0) {
            t.radio.push(r);
            t.policy.radio_applied();
        }
        t
    }

    /// A due attempt starts at once, or when the cool-down ends; it takes `ms` and fails.
    fn connect(&mut self, ms: u64) {
        if let Some(until) = self.gate.connect_hold_until_ms(self.now) {
            self.now = until;
        }
        self.gate.connect_started();
        self.attempts.push(self.now);
        self.now += ms;
        self.gate.connect_ended();
        self.policy.station_failed(self.now);
    }

    /// Take a scan request at the current time; it runs `ms` and ends with `end`.
    fn scan(&mut self, ms: u64, end: ScanEnd) -> Option<ScanVerdict> {
        if self.gate.admit(self.now) == Admission::Busy {
            return None;
        }
        self.now += ms;
        Some(self.gate.scan_ended(self.now, end))
    }

    /// Advance to `t` running what the policy asks for.
    fn run_until(&mut self, t: u64) {
        while self.now < t {
            match self.policy.poll(self.now) {
                Action::Connect => self.connect(500),
                Action::ApplyRadio(r) => {
                    self.radio.push(r);
                    self.policy.radio_applied();
                }
                Action::Wait => {
                    let due = self.policy.next_deadline_ms().unwrap_or(u64::MAX);
                    self.now = due.min(t).max(self.now + 1);
                }
            }
        }
    }
}

#[test]
fn scenario_scan_with_a_stored_network() {
    // The station waits for its next retry, due after the scan ends: the retry happens at the time
    // it was due before the scan, and the radio mode never changes.
    let mut t = Task::new(true);
    t.run_until(1); // the first attempt at 0 fails at 500
    assert_eq!(t.attempts, [0]);
    let due = t.policy.next_deadline_ms().expect("a retry is due");
    assert_eq!(due, 1_500);
    t.now = 600;
    assert_eq!(t.scan(500, ScanEnd::Result), Some(ScanVerdict::Reply));
    assert_eq!(
        t.policy.next_deadline_ms(),
        Some(due),
        "the policy's timers are not touched by a scan"
    );
    t.run_until(due + 1);
    assert_eq!(t.attempts, [0, due]);
    assert_eq!(t.radio, [Radio::StationOnly]);
}

#[test]
fn scenario_a_retry_falling_due_during_a_scan_starts_when_it_ends() {
    let mut t = Task::new(true);
    t.run_until(1);
    let due = t.policy.next_deadline_ms().unwrap();
    // A long scan from 1,000 to 4,000 covers the retry due at 1,500.
    t.now = 1_000;
    assert_eq!(t.scan(3_000, ScanEnd::Result), Some(ScanVerdict::Reply));
    assert_eq!(t.now, 4_000);
    assert!(due < t.now);
    t.run_until(4_001);
    assert_eq!(
        t.attempts.last().copied(),
        Some(4_000),
        "it starts when the scan ends"
    );
}

#[test]
fn scenario_a_retry_due_inside_the_cool_down_waits_for_its_end() {
    let mut t = Task::new(true);
    t.run_until(1);
    // The scan runs its 5 s bound from 1,000 and times out at 6,000: cool-down until 16,000.
    t.now = 1_000;
    assert_eq!(
        t.scan(SCAN_BOUND_MS, ScanEnd::TimedOut),
        Some(ScanVerdict::Failed)
    );
    assert_eq!(t.now, 6_000);
    assert_eq!(t.gate.connect_hold_until_ms(t.now), Some(16_000));
    assert_eq!(t.gate.connect_hold_until_ms(15_999), Some(16_000));
    assert_eq!(t.gate.connect_hold_until_ms(16_000), None);
    // A scan request meanwhile is busy; the attempt, due since 1,500, waits for 16,000.
    assert!(t.scan(500, ScanEnd::Result).is_none());
    assert_eq!(t.policy.poll(t.now), Action::Connect);
    t.connect(500);
    assert_eq!(t.attempts, [0, 16_000]);
    // The delay is exactly the cool-down: the station was late by at most 10 s.
    assert_eq!(16_000 - 6_000, SCAN_COOLDOWN_MS);
}

#[test]
fn a_connect_is_never_held_by_the_spacing_alone() {
    // After a scan that ended normally the next attempt does not wait the 3 s.
    let mut t = Task::new(true);
    t.run_until(1);
    t.now = 1_000;
    t.scan(300, ScanEnd::Result);
    assert_eq!(t.gate.connect_hold_until_ms(t.now), None);
}

#[test]
fn scenario_scan_on_a_unit_with_no_stored_ssid() {
    // The radio mode is the same before, during and after, and no attempt starts.
    let mut t = Task::new(false);
    assert_eq!(t.radio, [Radio::ApAndStation]);
    t.run_until(100_000);
    t.now = 100_000;
    assert_eq!(t.scan(500, ScanEnd::Result), Some(ScanVerdict::Reply));
    assert_eq!(t.scan(500, ScanEnd::Result), None, "spacing");
    t.run_until(200_000);
    assert!(t.attempts.is_empty());
    assert_eq!(t.radio, [Radio::ApAndStation]);
    assert_eq!(t.policy.radio(), Radio::ApAndStation);
}

fn entry(ssid: &[u8], rssi: i8) -> ScanEntry {
    ScanEntry::new(ssid, rssi, false).expect("an SSID of at most 32 bytes")
}

#[test]
fn an_entry_holds_any_bytes_up_to_32_and_refuses_more() {
    let e = ScanEntry::new(&[0xff, 0x00, b'a'], -40, true).unwrap();
    assert_eq!(e.ssid(), &[0xff, 0x00, b'a']);
    assert!(e.open);
    assert_eq!(
        ScanEntry::new(&[b'x'; 32], 0, false).unwrap().ssid().len(),
        32
    );
    assert!(ScanEntry::new(&[b'x'; 33], 0, false).is_none());
    assert_eq!(ScanEntry::new(&[], 0, false).unwrap().ssid(), &[] as &[u8]);
}

/// The handler side of the model: a request, then its wait of at most 6 s on its own number.
#[derive(Debug, PartialEq, Eq)]
enum Handled {
    /// 503 `busy`, at the time of the request.
    Busy,
    /// 503 `scan_failed` (the 6 s passed), with the time the handler answered.
    ScanFailed(u64),
    /// 200 with this many entries, at the time the handler read the answer.
    Done(usize, u64),
}

#[test]
fn scenario_scan_during_a_connection_attempt() {
    // F-I10: a 20 s attempt runs. The task published `busy` when it started it, so the handler is
    // answered at once, in the same turn (no time passes), however long the attempt lasts.
    let mut gate = ScanGate::new();
    let mut mb = ScanMailbox::new();
    gate.connect_started();
    mb.publish_idle(gate.is_idle(0));
    for t in [0u64, 1, 5_000, 19_999] {
        assert_eq!(mb.submit(), Err(Refused), "busy at {t} ms");
    }
    gate.connect_ended();
    mb.publish_idle(gate.is_idle(20_000));
    assert!(mb.submit().is_ok());
}

#[test]
fn scenario_a_request_that_races_the_start_of_an_attempt_is_answered_busy_from_the_select() {
    // The handler saw `idle` just before the task started the attempt: the request sits in the
    // slot, and the task, in its `select` over the attempt and the slot, answers it `busy`
    // without ever scanning (the gate refuses while connecting).
    let mut gate = ScanGate::new();
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    let n = mb.submit().expect("idle was published");
    gate.connect_started();
    mb.publish_idle(gate.is_idle(100));
    let taken = mb.take_request().expect("the request is in the slot");
    assert_eq!(taken, n);
    assert_eq!(gate.admit(100), Admission::Busy);
    mb.answer(taken, ScanAnswer::Busy);
    assert_eq!(mb.reply_for(n), Some((ScanAnswer::Busy, &[][..])));
    assert_eq!(
        gate.activity(),
        Activity::Connecting,
        "the attempt is undisturbed"
    );
}

#[test]
fn the_request_slot_has_depth_one() {
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    assert!(mb.submit().is_ok());
    // The first is not taken yet: the second finds the slot full (still published idle).
    assert_eq!(mb.submit(), Err(Refused));
    let n = mb.take_request().unwrap();
    assert!(mb.take_request().is_none());
    // Taken, but its handler has not released it: still one outstanding request.
    assert_eq!(mb.submit(), Err(Refused));
    mb.release(n);
    assert!(mb.submit().is_ok());
}

#[test]
fn nothing_is_sent_before_the_task_has_published_its_gate() {
    let mut mb = ScanMailbox::new();
    assert_eq!(mb.submit(), Err(Refused));
}

/// A scan from request to reply with the handler's 6 s bound, and a task that answers `reply_ms`
/// after the request (None: never). Returns how the handler ended.
fn exchange(mb: &mut ScanMailbox, now: u64, reply_ms: Option<u64>, entries: usize) -> Handled {
    let Ok(n) = mb.submit() else {
        return Handled::Busy;
    };
    let _ = mb.take_request();
    match reply_ms {
        Some(ms) if ms <= SCAN_REPLY_BOUND_MS => {
            mb.answer_done(n, (0..entries).map(|i| entry(&[b'a' + i as u8], -50)));
            let (a, list) = mb.reply_for(n).expect("own number");
            assert_eq!(a, ScanAnswer::Done);
            let done = Handled::Done(list.len(), now + ms);
            mb.release(n);
            done
        }
        _ => {
            // The handler gives up at 6 s; the task's answer, if any, comes later.
            mb.release(n);
            let gave_up = now + SCAN_REPLY_BOUND_MS;
            if let Some(ms) = reply_ms {
                mb.answer_done(n, [entry(b"late", -50)]);
                assert!(ms > SCAN_REPLY_BOUND_MS);
            }
            Handled::ScanFailed(gave_up)
        }
    }
}

#[test]
fn scenario_a_reply_later_than_six_seconds_is_dropped_after_scan_failed() {
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    assert_eq!(
        exchange(&mut mb, 0, Some(6_500), 1),
        Handled::ScanFailed(6_000)
    );
    // The handler released its number, the late answer is ignored. The next request (the task is
    // idle and past its spacing) gets another number and never reads it.
    mb.publish_idle(true);
    let n2 = mb.submit().unwrap();
    assert_eq!(
        mb.reply_for(n2),
        None,
        "the old answer is not the new request's"
    );
    let _ = mb.take_request();
    mb.answer(n2, ScanAnswer::Failed);
    assert_eq!(mb.reply_for(n2), Some((ScanAnswer::Failed, &[][..])));
    mb.release(n2);
    // And a normal exchange afterwards is the whole list of its own.
    mb.publish_idle(true);
    assert_eq!(
        exchange(&mut mb, 20_000, Some(600), 3),
        Handled::Done(3, 20_600)
    );
}

#[test]
fn a_request_nobody_took_is_withdrawn_when_its_handler_gives_up() {
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    let n = mb.submit().unwrap();
    mb.release(n);
    assert!(mb.take_request().is_none(), "no scan runs for nobody");
    // Releasing a number that is not the outstanding one does nothing.
    let m = mb.submit().unwrap();
    mb.release(n);
    assert_eq!(mb.take_request(), Some(m));
}

#[test]
fn an_answer_to_a_superseded_number_is_ignored() {
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    let old = mb.submit().unwrap();
    let _ = mb.take_request();
    mb.release(old);
    mb.publish_idle(true);
    let new = mb.submit().unwrap();
    assert_ne!(old, new);
    // The task, late, answers the old number: dropped, the new request keeps waiting.
    mb.answer_done(old, [entry(b"old", -40)]);
    assert_eq!(mb.reply_for(new), None);
    assert_eq!(mb.reply_for(old), None);
}

#[test]
fn request_numbers_wrap_through_the_mailbox() {
    // The counter starts three below the wrap: the requests that cross it are numbered u32::MAX,
    // 0, 1 and each reads only its own answer; a late answer under the number before the wrap is
    // ignored after it.
    let mut mb = ScanMailbox::starting_at(u32::MAX - 2);
    let mut numbers = Vec::new();
    for round in 0..6u32 {
        mb.publish_idle(true);
        let n = mb.submit().unwrap();
        numbers.push(n);
        assert_eq!(mb.take_request(), Some(n));
        for stale in numbers.iter().filter(|s| **s != n) {
            mb.answer_done(*stale, [entry(b"stale", -1)]);
        }
        assert_eq!(mb.reply_for(n), None, "round {round}: nobody answered yet");
        mb.answer_done(n, [entry(&[b'a' + round as u8], -40)]);
        let (a, list) = mb.reply_for(n).unwrap();
        assert_eq!(
            (a, list.len(), list[0].ssid()),
            (ScanAnswer::Done, 1, &[b'a' + round as u8][..])
        );
        mb.release(n);
        assert_eq!(mb.reply_for(n), None, "released");
    }
    assert_eq!(numbers, [u32::MAX - 2, u32::MAX - 1, u32::MAX, 0, 1, 2]);
}

/// The scenario of the low-heap refusal (review of 3.2): the task answers handler A `busy` while
/// its published flag is still `idle`; handler B submits before A has read its answer. B must be
/// refused: before the fix B's submit wiped A's answer, both handlers waited on the one reply
/// signal and passed it back and forth for up to 6 s, and A ended `scan_failed` instead of `busy`.
#[test]
fn scenario_two_handlers_under_low_heap() {
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    let a = mb.submit().unwrap();
    assert_eq!(mb.take_request(), Some(a));
    mb.answer(a, ScanAnswer::Busy);
    // B arrives, the flag still says idle: refused at once, A's answer is untouched.
    assert_eq!(mb.submit(), Err(Refused));
    assert_eq!(mb.reply_for(a), Some((ScanAnswer::Busy, &[][..])));
    // A reads it and releases; only then may another request be sent.
    mb.release(a);
    assert_eq!(mb.reply_for(a), None);
    let b = mb.submit().unwrap();
    assert_ne!(a, b);
}

#[test]
fn the_list_is_bounded_at_the_replys_maximum() {
    assert_eq!(SCAN_MAX_ENTRIES, 12);
    let mut mb = ScanMailbox::new();
    mb.publish_idle(true);
    let n = mb.submit().unwrap();
    let _ = mb.take_request();
    mb.answer_done(n, (0..100).map(|i| entry(&[b'a'; 4], -(i % 100))));
    let (_, list) = mb.reply_for(n).unwrap();
    assert_eq!(list.len(), SCAN_MAX_ENTRIES);
}

mod invariants {
    use super::*;
    use proptest::prelude::*;

    #[derive(Clone, Copy, Debug)]
    enum Op {
        Advance(u16),
        Request(u16, u8),
        Connect(u16),
        Retry(u16),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0u16..4_000).prop_map(Op::Advance),
            (0u16..6_000, 0u8..3).prop_map(|(ms, e)| Op::Request(ms, e)),
            (0u16..25_000).prop_map(Op::Connect),
            (0u16..6_000).prop_map(Op::Retry),
        ]
    }

    proptest! {
        /// F-I2 and F-I10 as properties of the gate: a scan is never admitted while anything runs,
        /// within 3 s of an ended scan or within 10 s of a timed-out one; a refusal changes
        /// nothing; a connect is held only by the cool-down.
        #[test]
        fn a_scan_is_never_admitted_inside_the_spacing_or_the_cool_down(
            ops in proptest::collection::vec(op(), 0..150),
        ) {
            let mut g = ScanGate::new();
            let mut now = 0u64;
            let mut last_end: Option<(u64, bool)> = None; // (end time, timed out)
            for o in ops {
                match o {
                    Op::Advance(ms) => now += u64::from(ms),
                    Op::Request(ms, e) => {
                        let before = g.activity();
                        let admitted = g.admit(now);
                        if admitted == Admission::Run {
                            prop_assert_eq!(before, Activity::Idle);
                            if let Some((at, timed_out)) = last_end {
                                let wait = if timed_out { SCAN_COOLDOWN_MS } else { SCAN_SPACING_MS };
                                prop_assert!(now >= at + wait, "scan at {now}, last ended {at}");
                            }
                            let end = match e {
                                0 => ScanEnd::Result,
                                1 => ScanEnd::DriverError,
                                _ => ScanEnd::TimedOut,
                            };
                            let ms = if end == ScanEnd::TimedOut { SCAN_BOUND_MS } else { u64::from(ms) };
                            now += ms;
                            let verdict = g.scan_ended(now, end);
                            if end != ScanEnd::Result {
                                prop_assert_eq!(verdict, ScanVerdict::Failed);
                            }
                            let instant = end == ScanEnd::Result && ms < SCAN_MIN_MS;
                            if instant {
                                prop_assert_eq!(verdict, ScanVerdict::Failed);
                            }
                            last_end = Some((now, end == ScanEnd::TimedOut || instant));
                        } else {
                            prop_assert_eq!(g.activity(), before, "a refusal changes nothing");
                        }
                    }
                    Op::Connect(ms) => {
                        if let Some(until) = g.connect_hold_until_ms(now) {
                            prop_assert!(until > now);
                            prop_assert!(until - now <= SCAN_COOLDOWN_MS);
                            now = until;
                        }
                        prop_assert_eq!(g.connect_hold_until_ms(now), None);
                        g.connect_started();
                        prop_assert_eq!(g.admit(now), Admission::Busy);
                        now += u64::from(ms);
                        g.connect_ended();
                    }
                    Op::Retry(ms) => {
                        g.radio_retry_started();
                        prop_assert_eq!(g.admit(now), Admission::Busy);
                        now += u64::from(ms);
                        g.radio_retry_ended();
                    }
                }
            }
        }

        /// Liveness: whatever happened, once nothing runs and the gate's own deadline is reached
        /// a request is admitted, and a deadline is always announced while a refusal is due to
        /// end (so the task wakes to publish `idle`); no time elapses without one.
        #[test]
        fn an_idle_gate_past_its_deadlines_admits(
            ops in proptest::collection::vec(op(), 0..150),
        ) {
            let mut g = ScanGate::new();
            let mut now = 0u64;
            for o in ops {
                match o {
                    Op::Advance(ms) => now += u64::from(ms),
                    Op::Request(ms, e) => {
                        if g.admit(now) == Admission::Run {
                            let end = match e {
                                0 => ScanEnd::Result,
                                1 => ScanEnd::DriverError,
                                _ => ScanEnd::TimedOut,
                            };
                            now += if end == ScanEnd::TimedOut { SCAN_BOUND_MS } else { u64::from(ms) };
                            g.scan_ended(now, end);
                        }
                    }
                    Op::Connect(ms) => {
                        g.connect_started();
                        now += u64::from(ms);
                        g.connect_ended();
                    }
                    Op::Retry(ms) => {
                        g.radio_retry_started();
                        now += u64::from(ms);
                        g.radio_retry_ended();
                    }
                }
                prop_assert_eq!(g.activity(), Activity::Idle);
                match g.next_deadline_ms(now) {
                    // Refused now, with the moment it ends announced; admitted from then on.
                    Some(due) => {
                        prop_assert!(due > now && !g.is_idle(now));
                        prop_assert!(g.is_idle(due));
                        let mut later = g.clone();
                        prop_assert_eq!(later.admit(due), Admission::Run);
                    }
                    // No deadline: nothing but an activity could refuse, and nothing runs.
                    None => {
                        prop_assert!(g.is_idle(now));
                        let mut later = g.clone();
                        prop_assert_eq!(later.admit(now), Admission::Run);
                    }
                }
            }
        }

        /// Two handlers interleaved with the task, in any order (the review's scenario and every
        /// variant): at most one request is outstanding; a handler that holds a number finds the
        /// answer the task gave to that number, unchanged until it releases, whatever the other
        /// handler does meanwhile; and a handler never reads the other's answer.
        #[test]
        fn two_interleaved_handlers_keep_their_own_answers(
            steps in proptest::collection::vec((0u8..7, 0u8..2), 1..120),
        ) {
            let mut mb = ScanMailbox::new();
            let mut held: [Option<u32>; 2] = [None, None];
            let mut taken: Option<u32> = None;
            let mut given: [Option<ScanAnswer>; 2] = [None, None];
            for (op, who) in steps {
                let h = usize::from(who);
                match op {
                    0 => mb.publish_idle(true),
                    1 => mb.publish_idle(false),
                    2 => {
                        // A handler submits (only when it holds nothing).
                        if held[h].is_none() {
                            if let Ok(n) = mb.submit() {
                                prop_assert!(held[1 - h].is_none(), "two requests outstanding");
                                held[h] = Some(n);
                                given[h] = None;
                            }
                        }
                    }
                    3 => taken = taken.or_else(|| mb.take_request()),
                    4 | 5 => {
                        // The task answers the request it took (busy, as for a low heap, or a list).
                        if let Some(n) = taken.take() {
                            let mine = held.iter().position(|x| *x == Some(n));
                            if op == 4 {
                                mb.answer(n, ScanAnswer::Busy);
                                if let Some(i) = mine { given[i] = Some(ScanAnswer::Busy); }
                            } else {
                                mb.answer_done(n, [entry(b"net", -50)]);
                                if let Some(i) = mine { given[i] = Some(ScanAnswer::Done); }
                            }
                        }
                    }
                    _ => {
                        // The handler reads and releases, or is dropped (the same release).
                        if let Some(n) = held[h].take() {
                            if let (Some(want), Some((got, _))) = (given[h], mb.reply_for(n)) {
                                prop_assert_eq!(got, want);
                            }
                            mb.release(n);
                            given[h] = None;
                        }
                    }
                }
                // The invariant, after every step.
                for i in 0..2 {
                    if let (Some(n), Some(want)) = (held[i], given[i]) {
                        let (got, list) = mb.reply_for(n).expect("an answer given is kept until released");
                        prop_assert_eq!(got, want);
                        prop_assert_eq!(list.len(), usize::from(want == ScanAnswer::Done));
                        prop_assert_eq!(mb.reply_for(n.wrapping_add(1)), None);
                    }
                }
                prop_assert!(held.iter().flatten().count() <= 1);
            }
        }

        /// A handler reads only an answer that carries its own number, however the late answers
        /// of abandoned requests are interleaved.
        #[test]
        fn a_handler_never_reads_another_requests_answer(
            plan in proptest::collection::vec((any::<bool>(), any::<bool>(), 0usize..30), 1..60),
        ) {
            let mut mb = ScanMailbox::new();
            let mut stale: Vec<u32> = Vec::new();
            for (in_time, late_first, entries) in plan {
                mb.publish_idle(true);
                let Ok(n) = mb.submit() else { continue };
                let _ = mb.take_request();
                // Late answers of earlier requests may arrive at any point.
                if late_first {
                    for s in &stale {
                        mb.answer_done(*s, [entry(b"stale", -1)]);
                    }
                }
                prop_assert_eq!(mb.reply_for(n), None, "no answer before the task gives one");
                if in_time {
                    mb.answer_done(n, (0..entries).map(|i| entry(&[b'a' + (i % 26) as u8], -60)));
                    let (a, list) = mb.reply_for(n).unwrap();
                    prop_assert_eq!(a, ScanAnswer::Done);
                    prop_assert_eq!(list.len(), entries.min(SCAN_MAX_ENTRIES));
                    prop_assert!(list.iter().all(|e| e.ssid() != b"stale"));
                    mb.release(n);
                } else {
                    for s in &stale {
                        prop_assert_ne!(*s, n);
                    }
                    mb.release(n);
                    stale.push(n);
                }
            }
        }
    }
}
