//! Task 3.1 (continued): a command that got 504 is never applied later (design D4). The charger
//! loop is a real `Charger` behind the harness; "stalled" means the test does not run the
//! loop's dequeue step until it chooses to. Timing and the channel itself are firmware glue.
use api::command::{render_outcome, Outcome};
use api::queue::{GiveUp, ReplySlots, REPLY_TIMEOUT_MS, SLOTS};
use evse_core::charger::{Accepted, Command};

use crate::commands::charging;
use crate::samples::{exchange, sample};

const LOWER: Command = Command::SetPermanentLimit { limit_ma: 10_000 };

#[test]
fn scenario_charger_loop_stalled() {
    let mut h = charging(16_000);
    let rev = h.ch.state(h.now).settings_rev;
    let mut slots = ReplySlots::default();
    let queued = slots.submit(LOWER, h.now).expect("a free slot");
    assert_eq!(queued.deadline_ms, h.now + REPLY_TIMEOUT_MS);
    // The loop stalls past the deadline: the handler gives up and answers 504.
    h.jump(REPLY_TIMEOUT_MS + 1);
    let outcome = slots.give_up(queued.ticket).outcome().expect("withdrawn");
    assert_eq!(outcome, Outcome::NoReply);
    let ex = exchange(|buf| render_outcome(outcome, buf));
    sample("CommandAccepted", "outcome_unknown", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (504, r#"{"error":{"code":"outcome_unknown"}}"#)
    );
    assert_eq!(
        h.ch.state(h.now).settings_rev,
        rev,
        "nothing applied so far"
    );
}

#[test]
fn scenario_stalled_command_is_never_applied_late() {
    let mut h = charging(16_000);
    let before = h.ch.state(h.now);
    let mut slots = ReplySlots::default();
    let queued = slots.submit(LOWER, h.now).expect("a free slot");
    h.jump(REPLY_TIMEOUT_MS + 1);
    assert_eq!(slots.give_up(queued.ticket), GiveUp::NotApplied);
    // The loop resumes and reaches the stale entry: it is dropped, the charger is untouched.
    assert_eq!(slots.begin(&queued, h.now), None);
    let after = h.ch.state(h.now);
    assert_eq!(after.settings, before.settings);
    assert_eq!(after.settings_rev, before.settings_rev);
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 16, "no `$SC` for the dropped command");
}

#[test]
fn a_command_past_its_deadline_is_dropped_even_if_the_handler_still_waits() {
    let h = charging(16_000);
    let mut slots = ReplySlots::default();
    let queued = slots.submit(LOWER, h.now).expect("a free slot");
    assert_eq!(slots.begin(&queued, queued.deadline_ms + 1), None);
    // The handler's wait ends: nothing was started, so 504.
    assert_eq!(slots.give_up(queued.ticket), GiveUp::NotApplied);
}

#[test]
fn a_command_started_in_time_gets_its_real_reply() {
    let mut h = charging(16_000);
    let mut slots = ReplySlots::default();
    let queued = slots.submit(LOWER, h.now).expect("a free slot");
    let command = slots.begin(&queued, h.now + 10).expect("in time");
    // The handler's wait ends while the loop is applying: it must wait, not answer 504.
    assert_eq!(slots.give_up(queued.ticket), GiveUp::Running);
    assert_eq!(slots.give_up(queued.ticket).outcome(), None);
    let rev = h.command(command).expect("accepted");
    assert!(slots.complete(queued.ticket, Ok(Accepted { settings_rev: rev })));
    assert_eq!(
        slots.poll(queued.ticket),
        Some(Ok(Accepted { settings_rev: rev }))
    );
    assert_eq!(h.ch.state(h.now).settings.permanent_ma, 10_000);
}

#[test]
fn a_late_reply_to_one_request_is_never_the_reply_to_another() {
    // A is withdrawn and its slot reused by B; A's late reply is refused.
    let mut slots = ReplySlots::default();
    let a = slots.submit(LOWER, 0).expect("a free slot");
    assert_eq!(slots.give_up(a.ticket), GiveUp::NotApplied);
    let b = slots.submit(Command::Resume, 5).expect("a free slot");
    assert_eq!(b.ticket.slot(), a.ticket.slot());
    assert!(!slots.complete(a.ticket, Ok(Accepted { settings_rev: 1 })));
    assert_eq!(slots.poll(b.ticket), None, "B has no reply");
    assert_eq!(slots.begin(&a, 6), None, "A is stale");
    assert!(slots.begin(&b, 6).is_some());
}

#[test]
fn a_full_channel_releases_the_slot() {
    let mut slots = ReplySlots::default();
    for _ in 0..3 {
        let q = slots.submit(LOWER, 0).expect("a free slot");
        slots.cancel(q.ticket);
    }
    assert!((0..SLOTS).all(|_| slots.submit(LOWER, 0).is_some()));
    assert!(slots.submit(LOWER, 0).is_none());
}
