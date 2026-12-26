//! Task 3.1 (continued): a command that got 504 is never applied later, and a cancelled handler
//! never wedges the command path (design D4). The charger loop is a real `Charger` behind the
//! harness; "stalled" means the test does not run the loop's `run` step until it chooses to.
//! Timing and the channel itself are firmware glue.
use api::command::{render_outcome, Outcome};
use api::queue::{Slots, REPLY_TIMEOUT_MS, SLOTS};
use evse_core::charger::{Accepted, Command, Mode};
use proptest::prelude::*;

use crate::commands::charging;
use crate::contract::assert_declared;
use crate::samples::{exchange, sample};

const LOWER: Command = Command::SetPermanentLimit { limit_ma: 10_000 };

#[test]
fn scenario_charger_loop_stalled() {
    let mut h = charging(16_000);
    let rev = h.ch.state(h.now).settings_rev;
    let slots = Slots::new();
    let (pending, queued) = slots.submit(LOWER, h.now).expect("a free slot");
    assert_eq!(queued.deadline_ms, h.now + REPLY_TIMEOUT_MS);
    // The loop stalls past the deadline: the handler gives up and answers 504.
    h.jump(REPLY_TIMEOUT_MS + 1);
    let outcome = pending.finish();
    assert_eq!(outcome, Outcome::NoReply);
    let ex = exchange(|buf| render_outcome(outcome, buf));
    sample("CommandAccepted", "outcome_unknown", &ex);
    assert_declared("POST", "/api/v1/commands/permanent-limit", &ex);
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
    let slots = Slots::new();
    let (pending, queued) = slots.submit(LOWER, h.now).expect("a free slot");
    h.jump(REPLY_TIMEOUT_MS + 1);
    assert_eq!(pending.finish(), Outcome::NoReply);
    // The loop resumes and reaches the stale entry: it is dropped, the charger is untouched.
    let mut applied = false;
    let ran = slots.run(&queued, h.now, |_| {
        applied = true;
        unreachable!("a 504 command must not be applied")
    });
    assert!(!ran && !applied);
    let after = h.ch.state(h.now);
    assert_eq!(after.settings, before.settings);
    assert_eq!(after.settings_rev, before.settings_rev);
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 16, "no `$SC` for the dropped command");
}

#[test]
fn a_command_past_its_deadline_is_dropped_and_its_slot_freed() {
    let h = charging(16_000);
    let slots = Slots::new();
    let (pending, queued) = slots.submit(LOWER, h.now).expect("a free slot");
    let ran = slots.run(&queued, queued.deadline_ms + 1, |_| {
        unreachable!("past the deadline")
    });
    assert!(!ran);
    assert_eq!(slots.free_count(), SLOTS, "the loop freed the refused slot");
    // The handler is still waiting: it finds nothing, so 504 (nothing was applied).
    assert_eq!(pending.finish(), Outcome::NoReply);
}

#[test]
fn a_command_run_in_time_gets_its_real_reply() {
    let mut h = charging(16_000);
    let slots = Slots::new();
    let (pending, queued) = slots.submit(LOWER, h.now).expect("a free slot");
    assert!(!pending.is_done());
    // One synchronous step on the loop: check, apply, store.
    assert!(slots.run(&queued, h.now + 10, |cmd| {
        h.command(cmd).map(|settings_rev| Accepted { settings_rev })
    }));
    assert!(pending.is_done());
    let Outcome::Replied(Ok(accepted)) = pending.finish() else {
        panic!("the reply is there")
    };
    assert_eq!(accepted.settings_rev, h.ch.state(h.now).settings_rev);
    assert_eq!(h.ch.state(h.now).settings.permanent_ma, 10_000);
    assert_eq!(slots.free_count(), SLOTS);
}

#[test]
fn a_late_reply_to_one_request_is_never_the_reply_to_another() {
    let slots = Slots::new();
    // A is withdrawn and its slot reused by B; the loop then reaches A's stale entry.
    let (a, queued_a) = slots.submit(LOWER, 0).expect("a free slot");
    assert_eq!(a.finish(), Outcome::NoReply);
    let (b, queued_b) = slots.submit(Command::Resume, 5).expect("a free slot");
    assert_eq!(
        queued_b.ticket.slot(),
        queued_a.ticket.slot(),
        "the slot was reused"
    );
    assert!(!slots.run(&queued_a, 6, |_| unreachable!("A is stale")));
    assert!(slots.run(&queued_b, 6, |_| Ok(Accepted { settings_rev: 2 })));
    assert_eq!(
        b.finish(),
        Outcome::Replied(Ok(Accepted { settings_rev: 2 }))
    );
}

#[test]
fn a_full_channel_releases_the_slot() {
    let slots = Slots::new();
    for _ in 0..3 {
        let (pending, _queued) = slots.submit(LOWER, 0).expect("a free slot");
        drop(pending); // the channel refused the command
    }
    let taken: Vec<_> = (0..SLOTS)
        .map(|_| slots.submit(Command::Pause, 0).expect("a free slot"))
        .collect();
    assert!(
        slots.submit(Command::Pause, 0).is_none(),
        "all slots taken: busy"
    );
    drop(taken);
    assert_eq!(slots.free_count(), SLOTS);
}

/// `m3-mqtt-discovery` D4: whatever waits, the last free slot is for a stop.
#[test]
fn the_last_free_slot_takes_only_a_stop() {
    const OFF: Command = Command::SetMode(Mode::Off);
    let slots = Slots::new();
    let mut others: Vec<_> = (0..4)
        .map(|_| slots.submit(LOWER, 0).expect("a free slot"))
        .collect();
    let not_stops = [
        LOWER,
        Command::Resume,
        Command::StopBoost,
        Command::SetMode(Mode::Normal),
    ];
    for command in not_stops {
        assert!(slots.submit(command, 0).is_none(), "{command:?}");
    }
    let pause = slots.submit(Command::Pause, 0).expect("a slot for a stop");
    assert!(slots.submit(OFF, 0).is_none(), "all slots taken");
    // One of the others is answered while the pause still waits: its slot is the last free one.
    others.pop();
    assert!(slots.submit(LOWER, 0).is_none());
    let off = slots.submit(OFF, 0).expect("a slot for a second stop");
    drop((pause, off));
    // The factory reset's Off is a stop too.
    others.push(slots.submit(LOWER, 0).expect("a free slot"));
    assert!(slots.submit_exclusive(OFF, 0).is_some());
}

#[test]
fn abandoned_handlers_never_wedge_the_command_path() {
    let mut h = charging(16_000);
    let slots = Slots::new();
    // Four handlers that never come back, each dropped in a different state.
    let (open, _q) = slots.submit(LOWER, h.now).expect("slot");
    let (stalled, q_stalled) = slots.submit(LOWER, h.now).expect("slot");
    let (replied, q_replied) = slots.submit(Command::Pause, h.now).expect("slot");
    let (expired, q_expired) = slots.submit(LOWER, h.now).expect("slot");
    let others: Vec<_> = (4..SLOTS)
        .map(|_| slots.submit(Command::Pause, h.now).expect("slot"))
        .collect();
    assert!(slots.submit(Command::Pause, h.now).is_none(), "all taken");
    // `replied` was applied by the loop, but its handler is dropped before collecting.
    assert!(slots.run(&q_replied, h.now, |_| Ok(Accepted { settings_rev: 1 })));
    // `expired` passed its deadline in the loop.
    assert!(!slots.run(&q_expired, q_expired.deadline_ms + 1, |_| unreachable!()));
    drop((open, stalled, replied, expired, others));
    assert_eq!(slots.free_count(), SLOTS, "every state frees on drop");
    // A command queued for a dropped handler is dropped, not applied.
    assert!(!slots.run(&q_stalled, h.now, |_| unreachable!("its handler is gone")));

    // Off is still accepted afterwards.
    let (pending, queued) = slots
        .submit(Command::SetMode(Mode::Off), h.now)
        .expect("slot");
    assert!(slots.run(&queued, h.now, |cmd| {
        h.command(cmd).map(|settings_rev| Accepted { settings_rev })
    }));
    assert!(matches!(pending.finish(), Outcome::Replied(Ok(_))));
    h.advance(5000);
    assert_eq!(h.ch.state(h.now).settings.mode, Mode::Off);
}

#[test]
fn finish_just_before_the_deadline_withdraws_the_command_for_good() {
    let slots = Slots::new();
    let (pending, queued) = slots.submit(LOWER, 0).expect("a free slot");
    // The handler gives up one millisecond before the deadline; the loop reaches the entry in
    // the same millisecond, still inside the deadline: it must refuse.
    assert_eq!(pending.finish(), Outcome::NoReply);
    assert_eq!(slots.free_count(), SLOTS, "freed by `finish` itself");
    let at = queued.deadline_ms - 1;
    assert!(!slots.run(&queued, at, |_| unreachable!("withdrawn")));
}

/// The two cores race for real: the handler finishes while the loop applies. `finish` must read
/// and free in one step, so "not applied" is never told about a command that was applied.
#[test]
fn finish_is_atomic_against_a_running_loop() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc;

    const N: usize = 200_000;
    let slots = Slots::new();
    let applied: Vec<AtomicBool> = (0..N).map(|_| AtomicBool::new(false)).collect();
    let (tx, rx) = mpsc::channel::<api::queue::QueuedCommand>();
    let mut told_504 = Vec::new();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for queued in rx {
                let Command::SetPermanentLimit { limit_ma: id } = queued.command else {
                    unreachable!()
                };
                slots.run(&queued, 0, |_| {
                    applied[id as usize].store(true, Ordering::SeqCst);
                    Ok(Accepted { settings_rev: id })
                });
            }
        });
        for id in 0..N {
            let command = Command::SetPermanentLimit {
                limit_ma: id as u32,
            };
            let (pending, queued) = slots.submit(command, 0).expect("one request at a time");
            tx.send(queued).unwrap();
            match pending.finish() {
                Outcome::NoReply => told_504.push(id),
                Outcome::Replied(Ok(a)) => assert_eq!(a.settings_rev, id as u32),
                other => panic!("{other:?}"),
            }
        }
        drop(tx);
    });
    for id in told_504 {
        assert!(
            !applied[id].load(Ordering::SeqCst),
            "request {id} was told 504 but its command was applied"
        );
    }
}

// ---- random interleavings --------------------------------------------------------------------

#[derive(Debug, Clone)]
enum Op {
    Submit,
    /// Handler `n % live` finishes (its wait is over).
    Finish(usize),
    /// Handler `n % live` is dropped without finishing.
    Drop(usize),
    /// The loop takes the oldest queued command (or a random one when `n` picks it).
    Run(usize),
    Advance(u64),
    /// A factory reset latches and queues its command (`submit_exclusive`).
    Latch,
    /// The reset ends without erasing: its `Exclusive` is dropped.
    Release,
    /// The reset's erase is accepted, then ordered (the latch stays until the restart).
    AcceptErase,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => Just(Op::Submit),
        2 => any::<usize>().prop_map(Op::Finish),
        2 => any::<usize>().prop_map(Op::Drop),
        4 => any::<usize>().prop_map(Op::Run),
        2 => (0u64..1500).prop_map(Op::Advance),
        1 => Just(Op::Latch),
        1 => Just(Op::Release),
        1 => Just(Op::AcceptErase),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Whatever the interleaving: a command is applied at most once, only while its handler
    /// still waits and before its deadline; a handler told 504 or 503 never has its command
    /// applied later; no handler gets another request's reply; no slot leaks; and from a
    /// factory reset's latch to its release, no command but the reset's own is queued or
    /// applied, even one queued before the latch.
    #[test]
    fn slots_never_apply_late_never_mix_replies_and_never_leak(ops in prop::collection::vec(op(), 0..80)) {
        struct Handler<'a> {
            id: u32,
            pending: api::queue::Pending<'a>,
        }
        let slots = Slots::new();
        let mut now = 0u64;
        let mut next_id = 1u32;
        let mut handlers: Vec<Handler> = Vec::new();
        let mut channel: Vec<api::queue::QueuedCommand> = Vec::new();
        // id -> the handler has not finished or been dropped
        let mut waiting = std::collections::BTreeSet::new();
        let mut applied = std::collections::BTreeSet::new();
        let mut told_504 = std::collections::BTreeSet::new();
        let mut told_busy = std::collections::BTreeSet::new();
        // The model of the latch: held by `exclusive`, or for good once the erase is accepted.
        let mut exclusive: Option<api::queue::Exclusive> = None;
        let mut erasing = false;
        let mut exclusive_ids = std::collections::BTreeSet::new();

        for op in ops {
            let latched = exclusive.is_some() || erasing;
            match op {
                Op::Submit => {
                    if let Some((pending, queued)) = slots.submit(Command::SetPermanentLimit { limit_ma: next_id }, now) {
                        prop_assert!(!latched, "queued under the latch");
                        waiting.insert(next_id);
                        handlers.push(Handler { id: next_id, pending });
                        channel.push(queued);
                        next_id += 1;
                    } else {
                        prop_assert!(latched || slots.free_count() <= 1, "refused only when latched or no slot but the one of a stop is free");
                    }
                }
                Op::Latch => {
                    if let Some((hold, pending, queued)) = slots.submit_exclusive(Command::SetPermanentLimit { limit_ma: next_id }, now) {
                        prop_assert!(!latched, "latched twice");
                        exclusive = Some(hold);
                        exclusive_ids.insert(next_id);
                        waiting.insert(next_id);
                        handlers.push(Handler { id: next_id, pending });
                        channel.push(queued);
                        next_id += 1;
                    } else {
                        prop_assert!(latched || slots.free_count() <= 1);
                    }
                }
                Op::Release => exclusive = None,
                Op::AcceptErase => {
                    if let Some(hold) = exclusive.take() {
                        drop(hold.accept_erase());
                        erasing = true;
                        prop_assert!(slots.erase_ordered());
                    }
                }
                Op::Finish(n) if !handlers.is_empty() => {
                    let Handler { id, pending } = handlers.remove(n % handlers.len());
                    waiting.remove(&id);
                    match pending.finish() {
                        Outcome::Replied(Ok(accepted)) => {
                            prop_assert_eq!(accepted.settings_rev, id, "another request's reply");
                            prop_assert!(applied.contains(&id));
                        }
                        Outcome::NoReply => {
                            prop_assert!(!applied.contains(&id), "applied but told 504");
                            told_504.insert(id);
                        }
                        Outcome::QueueFull => {
                            prop_assert!(!applied.contains(&id), "applied but told 503");
                            prop_assert!(!exclusive_ids.contains(&id), "the reset's command refused");
                            told_busy.insert(id);
                        }
                        other => prop_assert!(false, "{:?}", other),
                    }
                }
                Op::Drop(n) if !handlers.is_empty() => {
                    let Handler { id, .. } = handlers.remove(n % handlers.len());
                    waiting.remove(&id);
                }
                Op::Run(n) if !channel.is_empty() => {
                    let queued = channel.remove(n % channel.len());
                    let Command::SetPermanentLimit { limit_ma: id } = queued.command else { unreachable!() };
                    let ran = slots.run(&queued, now, |cmd| {
                        let Command::SetPermanentLimit { limit_ma } = cmd else { unreachable!() };
                        Ok(Accepted { settings_rev: limit_ma })
                    });
                    if ran {
                        prop_assert!(waiting.contains(&id), "applied for a handler that was gone or told 504");
                        prop_assert!(now <= queued.deadline_ms, "applied after its deadline");
                        prop_assert!(!told_504.contains(&id), "a 504 command was applied");
                        prop_assert!(!told_busy.contains(&id), "a 503 command was applied");
                        prop_assert!(!latched || exclusive_ids.contains(&id), "applied under the latch");
                        prop_assert!(applied.insert(id), "applied twice");
                    }
                }
                Op::Advance(ms) => now += ms,
                _ => {}
            }
            prop_assert_eq!(slots.is_latched(), exclusive.is_some() || erasing);
        }
        drop(exclusive);
        drop(handlers);
        prop_assert_eq!(slots.free_count(), SLOTS, "a slot leaked");
        // The loop reaching every leftover entry now applies nothing.
        for queued in channel {
            prop_assert!(!slots.run(&queued, now, |_| unreachable!("its handler is gone")));
        }
    }
}

/// Safety review of the restart fix: a command answered at its deadline before core 1 published
/// its snapshot holds the restart until that publish (`Slots::runs_published`). Only applied
/// commands count: an expired one changes nothing and is not waited for.
#[test]
fn a_command_answered_before_its_publish_is_counted_until_published() {
    let mut h = charging(16_000);
    let slots = Slots::new();
    assert!(slots.runs_published(), "nothing applied yet");
    let (pending, queued) = slots.submit(LOWER, h.now).expect("a free slot");
    let runs_before = slots.runs();
    assert!(slots.run(&queued, h.now, |c| h.ch.command(h.now, c)));
    // The handler at its deadline finds it done and answers before the publish.
    assert!(matches!(pending.finish(), Outcome::Replied(Ok(_))));
    assert!(!slots.runs_published(), "answered, not published");
    // A publish whose snapshot was read before the run does not count it.
    slots.published(runs_before);
    assert!(!slots.runs_published());
    // The charger loop's publish: the count read before the snapshot it then publishes.
    let runs = slots.runs();
    slots.published(runs);
    assert!(slots.runs_published());
    // An expired command is dropped unapplied: nothing to publish.
    let (_pending, late) = slots.submit(LOWER, h.now).expect("a free slot");
    h.jump(REPLY_TIMEOUT_MS + 1);
    assert!(!slots.run(&late, h.now, |_| unreachable!("expired")));
    assert!(slots.runs_published());
}
