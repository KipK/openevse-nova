//! Change `m1-debug-console` task 2.6: a host model of the console mailbox (design D5
//! "Mailbox", "Deadline", "Control-turn step") around the real [`Charger`], with a control
//! side that can stall. Network side: a busy slot, a depth-1 request channel and a handler
//! waiting for its own id until `send_by_ms + reply_bound + 1000` before answering 504.
//! Control side, per turn: `handle_tick`, signal outcomes, take the request and submit it,
//! signal, then take frames, checking `now < send_by_ms` right before each console write.
//! `CONSOLE_DONE` is latest-wins. The firmware implements this in group 4; this model fixes
//! its rules. L1.
//!
//! The asserts on when a 504 comes (`t504` against `send_by_ms` and the reply bound) repeat
//! the model's own handler rule, so they only guard the model against edits. The oracle
//! that checks the rule the firmware must keep is [`Model::check_no_write_after_504`]: no
//! console frame of a request is written at or after its 504, whatever the stalls.
//!
//! [`Charger`]: evse_core::charger::Charger
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::ChargerHarness;
use link_support::FakeController;
use rapi::link::{ConsoleOutcome, ConsoleRequest, ConsoleResult, CONSOLE_SEND_WINDOW_MS};
use rapi::ConsoleCommand;

/// Reply bound of the handler's wait (design D5): one exchange, or the `$AB` wait of `$FR`.
const REPLY_BOUND_MS: u64 = 2000;
const RESTART_REPLY_BOUND_MS: u64 = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    Outcome(ConsoleResult),
    /// 503 `busy`: the slot or the channel is taken.
    Busy,
    /// 504 `outcome_unknown`.
    Unknown,
}

/// One network handler waiting for its request's outcome.
#[derive(Clone, Debug)]
struct Handler {
    id: u32,
    wait_until_ms: u64,
}

struct Model {
    h: ChargerHarness,
    // Network side.
    next_id: u32,
    /// The busy slot: the handler holding it.
    busy: Option<Handler>,
    // Mailbox.
    channel: Option<ConsoleRequest>,
    done: Option<(u32, ConsoleOutcome)>,
    // Control side.
    /// Time the next console write takes after its pick (a stall between pick and write).
    write_delay_ms: u64,
    // Records.
    answers: Vec<(u64, u32, Answer)>,
    /// (write time, id) of every console frame written.
    written: Vec<(u64, u32)>,
    /// (time, id) of every outcome signalled.
    signalled: Vec<(u64, u32)>,
    /// (time, id) of every request handed to the charger.
    submitted: Vec<(u64, u32)>,
    /// (time, id, send_by_ms, seq) of every console frame not written.
    not_written: Vec<(u64, u32, u64, u8)>,
    /// Sequence ids of every frame written, in order.
    seqs: Vec<u8>,
}

impl Model {
    fn new() -> Model {
        Model::with(FakeController::charging_v9())
    }

    fn with(ctl: FakeController) -> Model {
        Model {
            h: ChargerHarness::started(ctl, 32_000),
            next_id: 0,
            busy: None,
            channel: None,
            done: None,
            write_delay_ms: 0,
            answers: Vec::new(),
            written: Vec::new(),
            signalled: Vec::new(),
            submitted: Vec::new(),
            not_written: Vec::new(),
            seqs: Vec::new(),
        }
    }

    fn now(&self) -> u64 {
        self.h.now
    }

    /// Network: a request arrives. `Some(id)` when it entered the mailbox.
    fn request(&mut self, text: &str) -> Option<u32> {
        let now = self.now();
        if self.busy.is_some() || self.channel.is_some() {
            self.answers.push((now, 0, Answer::Busy));
            return None;
        }
        self.next_id += 1;
        let id = self.next_id;
        let command = ConsoleCommand::parse(text.as_bytes()).unwrap();
        let bound = if command == ConsoleCommand::Restart {
            RESTART_REPLY_BOUND_MS
        } else {
            REPLY_BOUND_MS
        };
        let send_by_ms = now + CONSOLE_SEND_WINDOW_MS;
        self.channel = Some(ConsoleRequest {
            id,
            command,
            send_by_ms,
        });
        self.busy = Some(Handler {
            id,
            wait_until_ms: send_by_ms + bound + 1000,
        });
        Some(id)
    }

    /// Network: the handler looks at `CONSOLE_DONE` and its clock. It answers only from its
    /// own id; an outcome with another id is left alone and it keeps waiting.
    fn network(&mut self) {
        let now = self.now();
        let Some(handler) = self.busy.clone() else {
            return;
        };
        let answer = match &self.done {
            Some((id, outcome)) if *id == handler.id => {
                let answer = Answer::Outcome(outcome.result.clone());
                self.done = None;
                Some(answer)
            }
            _ if now >= handler.wait_until_ms => Some(Answer::Unknown),
            _ => None,
        };
        if let Some(answer) = answer {
            self.answers.push((now, handler.id, answer));
            self.busy = None;
        }
    }

    fn signal(&mut self, outcome: ConsoleOutcome) {
        self.signalled.push((self.now(), outcome.id));
        self.done = Some((outcome.id, outcome));
    }

    fn signal_outcomes(&mut self) {
        while let Some(outcome) = self.h.ch.take_console_outcome() {
            self.signal(outcome);
        }
    }

    /// Control: one turn at the current time.
    fn control(&mut self) {
        self.control_submit();
        self.control_frames();
    }

    /// The first part of a turn: the tick, then the request (design D5 "Control-turn
    /// step"), each followed by the outcomes it ended.
    fn control_submit(&mut self) {
        let now = self.now();
        self.h.ctl.tick(now);
        self.h.ch.handle_tick(now);
        self.signal_outcomes();
        if let Some(request) = self.channel.take() {
            self.submitted.push((now, request.id));
            if let Err(outcome) = self.h.ch.console_submit(now, request) {
                self.signal(outcome);
            }
        }
        self.signal_outcomes();
    }

    /// The second part of a turn: take frames until none, checking each console frame's
    /// send deadline right before its write.
    fn control_frames(&mut self) {
        let now = self.now();
        while let Some(frame) = self.h.ch.poll_transmit(now) {
            let write_ms = now + self.write_delay_ms;
            let console = self.h.ch.link().console_sending();
            if let Some(c) = console {
                assert_eq!(self.h.ch.console_send_by(), Some(c.send_by_ms));
                if write_ms >= c.send_by_ms {
                    self.not_written
                        .push((write_ms, c.id, c.send_by_ms, c.seq.get()));
                    self.h.ch.console_not_sent(write_ms);
                    self.signal_outcomes();
                    continue;
                }
                self.written.push((write_ms, c.id));
            }
            self.seqs
                .push(link_support::parse_frame(frame.as_bytes()).1);
            self.h.ctl.from_console = console.is_some();
            let chunks = self.h.ctl.on_frame_chunks(now, frame.as_bytes());
            self.h.ctl.from_console = false;
            for chunk in chunks {
                self.h.ch.handle_bytes(now, &chunk);
            }
            self.signal_outcomes();
        }
    }

    /// Run both sides every ms for `ms`, the control side only outside `stalled`.
    fn run(&mut self, ms: u64, stalled: core::ops::Range<u64>) {
        let end = self.now() + ms;
        while self.now() < end {
            if !stalled.contains(&self.now()) {
                self.control();
            }
            self.network();
            self.h.now += 1;
        }
    }

    fn answer(&self, id: u32) -> Option<(u64, Answer)> {
        self.answers
            .iter()
            .find(|(_, i, _)| *i == id)
            .map(|(t, _, a)| (*t, a.clone()))
    }

    /// Spec D5: no console frame of a request is written at or after its 504, and every
    /// written frame went out before its send deadline.
    fn check_no_write_after_504(&self) {
        for (t504, id, answer) in &self.answers {
            if *answer == Answer::Unknown {
                assert!(
                    self.written.iter().all(|(w, i)| i != id || w < t504),
                    "request {id} written after its 504 at {t504}: {:?}",
                    self.written
                );
            }
        }
    }
}

/// Spec "Stalled control task": the control task stalls for 8 s right after accepting a
/// console command. The sender gets 504 only after the send deadline and the reply bound;
/// the frame is never written; the busy slot is held until then; the expired outcome that
/// comes later answers nobody.
#[test]
fn scenario_stalled_control_task() {
    let mut m = Model::new();
    m.h.advance(1000);
    let t0 = m.now();
    let id = m.request("$GS").unwrap();
    m.network();
    // Accepted by the charger, then the control side stalls before taking any frame.
    m.control_submit();
    assert_eq!(m.submitted, [(t0, id)]);
    assert!(m.signalled.is_empty(), "accepted: {:?}", m.signalled);
    m.h.now += 1;
    let stall = t0..t0 + 8000;
    // A second request while the first can still be sent: 503, the slot is held.
    m.run(2999, stall.clone());
    assert_eq!(m.request("$GG"), None);
    m.run(5000, stall.clone());
    let send_by = t0 + CONSOLE_SEND_WINDOW_MS;
    let (t504, answer) = m.answer(id).expect("answered");
    assert_eq!(answer, Answer::Unknown);
    assert_eq!(
        t504,
        send_by + REPLY_BOUND_MS + 1000,
        "504 only after both bounds"
    );
    // The control side comes back at t0 + 8000 and expires it: never written, and its
    // outcome answers nobody.
    m.run(1000, stall);
    assert!(m.written.is_empty(), "never written: {:?}", m.written);
    assert!(m.signalled.contains(&(t0 + 8000, id)), "{:?}", m.signalled);
    assert_eq!(m.answers.iter().filter(|(_, i, _)| *i == id).count(), 1);
    m.check_no_write_after_504();
    // The slot is free: the next request goes through and is answered from its own id.
    let next = m.request("$GG").unwrap();
    m.run(2000, 0..0);
    assert!(
        matches!(
            m.answer(next),
            Some((_, Answer::Outcome(ConsoleResult::Ok(_))))
        ),
        "{:?}",
        m.answers
    );
}

/// The busy slot is held until the request's own outcome arrives, when that comes first.
#[test]
fn busy_slot_released_by_the_own_outcome() {
    let mut m = Model::new();
    m.h.advance(1000);
    let id = m.request("$GS").unwrap();
    m.control_submit();
    m.network();
    assert!(
        m.request("$GG").is_none(),
        "held while the command is pending"
    );
    m.control_frames();
    m.network();
    let (_, answer) = m.answer(id).unwrap();
    assert!(
        matches!(answer, Answer::Outcome(ConsoleResult::Ok(_))),
        "{answer:?}"
    );
    assert!(
        m.request("$GG").is_some(),
        "free once its own outcome is taken"
    );
}

/// A frame picked before the send deadline but reaching the write at or after it is not
/// written: it ends expired and its sequence id is reused by the next frame.
#[test]
fn frame_picked_before_the_deadline_written_after_it_is_not_written() {
    let mut m = Model::new();
    m.h.advance(1000);
    let t0 = m.now();
    let id = m.request("$GS").unwrap();
    // Picked in this turn; the write is reached 3000 ms later.
    m.write_delay_ms = CONSOLE_SEND_WINDOW_MS;
    m.run(1, 0..0);
    m.write_delay_ms = 0;
    let &(_, nw_id, send_by, seq) = m.not_written.first().expect("picked, then held back");
    assert_eq!((nw_id, send_by), (id, t0 + CONSOLE_SEND_WINDOW_MS));
    assert!(m.written.is_empty());
    m.run(10_000, 0..0);
    let (_, answer) = m.answer(id).unwrap();
    assert_eq!(answer, Answer::Outcome(ConsoleResult::Expired));
    assert_eq!(
        m.seqs.first(),
        Some(&seq),
        "the unwritten frame's sequence id is reused"
    );
    m.check_no_write_after_504();
}

/// A command still pending past its deadline is expired, and its outcome signalled, before
/// a new request is handed to the charger; the new handler never answers from the old
/// outcome and waits for its own.
#[test]
fn pending_command_expires_before_the_next_request_and_handlers_keep_their_ids() {
    let mut m = Model::new();
    m.h.advance(1000);
    let t0 = m.now();
    let a = m.request("$GS").unwrap();
    m.control_submit();
    m.h.now += 1;
    // Stall: A stays pending in the link past its deadline; its handler gives up at
    // 6000 ms and B enters the mailbox before the control side comes back.
    let stall = t0..t0 + 8000;
    m.run(6999, stall.clone());
    assert_eq!(m.answer(a).map(|(_, x)| x), Some(Answer::Unknown));
    let b = m.request("$GG").unwrap();
    m.run(1000, stall);
    // The control turn of t0 + 8000: A expired and signalled, then B submitted.
    m.control_submit();
    assert_eq!(m.signalled, [(t0 + 8000, a)]);
    assert_eq!(
        m.submitted.last(),
        Some(&(t0 + 8000, b)),
        "B accepted after A"
    );
    // `CONSOLE_DONE` holds A's outcome: B's handler leaves it and keeps waiting.
    m.network();
    assert_eq!(m.answer(b), None, "B answered from A's outcome");
    m.control_frames();
    m.h.now += 1;
    m.run(3000, 0..0);
    let (_, answer) = m.answer(b).unwrap();
    assert!(
        matches!(answer, Answer::Outcome(ConsoleResult::Ok(ref r)) if !r.is_empty()),
        "{answer:?}"
    );
    m.check_no_write_after_504();
}

/// The `$FR` handler waits 14000 ms, the `$AB` wait included.
#[test]
fn restart_handler_waits_for_the_boot_line_bound() {
    let mut m = Model::with(FakeController::idle_v9());
    let t0 = m.now();
    let id = m.request("$FR").unwrap();
    m.control_submit();
    m.h.now += 1;
    m.run(20_000, t0..t0 + 20_000);
    let (t504, answer) = m.answer(id).unwrap();
    assert_eq!(answer, Answer::Unknown);
    assert_eq!(
        t504,
        t0 + CONSOLE_SEND_WINDOW_MS + RESTART_REPLY_BOUND_MS + 1000
    );
    m.check_no_write_after_504();
}

/// A sent `$FR` whose boot line never comes ends `unconfirmed` 10 s after its send: the
/// `$FR` handler still holds the slot then and answers from it, where a 2000 ms reply
/// bound would have answered 504 first.
#[test]
fn restart_outcome_arrives_within_its_handler_wait() {
    let mut m = Model::with(FakeController::idle_v9());
    let t0 = m.now();
    let id = m.request("$FR").unwrap();
    m.run(15_000, 0..0);
    assert_eq!(m.written.first().map(|(_, i)| *i), Some(id));
    let sent_ms = m.written[0].0;
    let (t, answer) = m.answer(id).unwrap();
    assert_eq!(answer, Answer::Outcome(ConsoleResult::Unconfirmed));
    assert_eq!(t, sent_ms + 10_000);
    assert!(t > t0 + CONSOLE_SEND_WINDOW_MS + REPLY_BOUND_MS + 1000);
    assert!(t < t0 + CONSOLE_SEND_WINDOW_MS + RESTART_REPLY_BOUND_MS + 1000);
}
