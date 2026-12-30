//! `m2-pause-across-restart` task 2.1 (design D3 to D6, P1, P3, P5), L1.

use std::collections::VecDeque;
use std::format;
use std::string::String;
use std::vec::Vec;

use evse_core::charger::{Accepted, Command};

use super::*;
use crate::queue::{Pending, QueuedCommand, Slots};

const CLEARED: [u32; 3] = [0; 3];
/// The running image's own entry, and the entry a switch writes.
const OWN: u32 = 6;
const NEXT: u32 = 7;

fn keep(slots: &Slots, offer: bool, own: Option<u32>) -> Option<u32> {
    slots.with_note_view(|view| note_to_keep(offer, view, own))
}

fn store(words: &mut [u32; 3], keep: Option<u32>) {
    for (index, word) in note_stores(*words, keep).into_iter().flatten() {
        words[index] = word;
    }
}

#[derive(Debug, Clone, Copy)]
enum SlotState {
    Untouched,
    Queued,
    Applied,
    HandlerGone,
    RefusedByLatch,
    Expired,
}

#[derive(Debug, Clone, Copy)]
enum Switch {
    None,
    Held,
    NotHeld,
    Restored,
}

#[test]
fn table_note_to_keep() {
    use SlotState::*;
    let states = [
        Untouched,
        Queued,
        Applied,
        HandlerGone,
        RefusedByLatch,
        Expired,
    ];
    let switches = [
        Switch::None,
        Switch::Held,
        Switch::NotHeld,
        Switch::Restored,
    ];
    for offer in [true, false] {
        for state in states {
            for switch in switches {
                for own in [Some(OWN), None] {
                    let slots = Slots::new();
                    let apply = |q: &QueuedCommand, now| slots.run(q, now, |_| panic!("{state:?}"));
                    let mut held: Option<Pending<'_>> = None;
                    match state {
                        Untouched => {}
                        Queued | Applied | HandlerGone | Expired => {
                            let (pending, queued) = slots.submit(Command::Pause, 0).unwrap();
                            held = Some(pending);
                            match state {
                                Applied => {
                                    assert!(
                                        slots.run(&queued, 0, |_| Ok(Accepted { settings_rev: 0 }))
                                    )
                                }
                                HandlerGone => held = None,
                                Expired => assert!(!apply(&queued, queued.deadline_ms + 1)),
                                _ => {}
                            }
                        }
                        RefusedByLatch => {
                            let (pending, queued) = slots.submit(Command::Pause, 0).unwrap();
                            held = Some(pending);
                            let reset = slots.submit_exclusive(Command::Pause, 0).unwrap();
                            assert!(!apply(&queued, 0));
                            drop(reset);
                        }
                    }
                    match switch {
                        Switch::None => {}
                        Switch::Held => slots.enter_switched(NEXT).unwrap(),
                        Switch::NotHeld => slots.enter_switched(0).unwrap(),
                        Switch::Restored => {
                            slots.enter_switched(NEXT).unwrap();
                            slots.leave_switched();
                        }
                    }
                    let number = match switch {
                        Switch::None | Switch::Restored => own,
                        Switch::Held => Some(NEXT),
                        Switch::NotHeld => None,
                    };
                    let expected = if offer && !matches!(state, Queued) {
                        number
                    } else {
                        None
                    };
                    assert_eq!(
                        keep(&slots, offer, own),
                        expected,
                        "offer={offer} {state:?} {switch:?} own={own:?}"
                    );
                    drop(held);
                }
            }
        }
    }
}

#[test]
fn table_note_stores_write_on_a_difference_and_survive_a_cut() {
    let numbers = [None, Some(OWN), Some(NEXT)];
    for old in numbers {
        for new in numbers {
            let mut words = old.map_or(CLEARED, note_words);
            let Some(stores) = note_stores(words, new) else {
                assert_eq!(old, new, "no store for another note");
                continue;
            };
            assert_ne!(old, new);
            for (index, word) in stores {
                words[index] = word;
                // A reset here: no valid note, or a whole old or new one.
                for number in [OWN, NEXT] {
                    if boot_note_read(words, 3, Some(number)) == NoteRead::Valid {
                        assert_eq!(words, note_words(number));
                        assert!([old, new].contains(&Some(number)), "{old:?} {new:?}");
                    }
                }
            }
            assert_eq!(words, new.map_or(CLEARED, note_words));
        }
    }
    // A clear voids the note with its first store.
    let stores = note_stores(note_words(OWN), None).unwrap();
    assert_eq!(stores[0], (0, 0));
    // Words that are not a note are cleared too.
    assert!(note_stores([0, 7, 0], None).is_some());
    // The other order, seen from a note cut before its magic word: it must not become whole on
    // the way to another number, so the magic word comes last.
    let mut words = [0, OWN, !(NOTE_MAGIC ^ OWN)];
    for (index, word) in note_stores(words, Some(NEXT)).unwrap() {
        words[index] = word;
        assert_ne!(boot_note_read(words, 3, Some(OWN)), NoteRead::Valid);
    }
    assert_eq!(words, note_words(NEXT));
}

#[test]
fn table_boot_note_read_by_reset_cause() {
    for cause in [0, 1, 3, 7, 9, 15, 16] {
        let kept = cause == 3 || cause == 7;
        let good = boot_note_read(note_words(OWN), cause, Some(OWN));
        let expected = if kept {
            NoteRead::Valid
        } else {
            NoteRead::Stale
        };
        assert_eq!(good, expected, "cause {cause}");
        for garbage in [
            CLEARED,
            [u32::MAX; 3],
            [0xdead_beef, 0x1234_5678, 0x9abc_def0],
            [NOTE_MAGIC, OWN, 0],
            [NOTE_MAGIC, OWN, !(NOTE_MAGIC ^ NEXT)],
            [NOTE_MAGIC ^ 1, OWN, !((NOTE_MAGIC ^ 1) ^ OWN)],
        ] {
            assert_eq!(
                boot_note_read(garbage, cause, Some(OWN)),
                NoteRead::None,
                "cause {cause} {garbage:x?}"
            );
        }
    }
    for (number, own) in [(OWN, None), (OWN, Some(NEXT)), (OWN, Some(0)), (0, Some(0))] {
        assert_eq!(boot_note_read(note_words(number), 3, own), NoteRead::Stale);
    }
    assert_eq!(NoteRead::Valid.as_str(), "valid");
}

#[test]
fn scenario_note_written_after_a_held_update() {
    let slots = Slots::new();
    slots.enter_switched(NEXT).unwrap();
    let number = keep(&slots, true, Some(OWN));
    assert_eq!(number, Some(NEXT));
    let mut words = CLEARED;
    store(&mut words, number);
    assert_eq!(words, [NOTE_MAGIC, 7, !(NOTE_MAGIC ^ 7)]);
    assert_eq!(boot_note_read(words, 3, Some(NEXT)), NoteRead::Valid);
}

#[test]
fn scenario_note_without_a_switch() {
    assert_eq!(keep(&Slots::new(), true, Some(OWN)), Some(OWN));
}

#[test]
fn scenario_another_reset_cause() {
    for cause in [1, 9, 15, 16] {
        assert_ne!(
            boot_note_read(note_words(OWN), cause, Some(OWN)),
            NoteRead::Valid
        );
    }
}

#[test]
fn scenario_new_image_rolled_back() {
    // The new image (sequence 7) set a note; the bootloader boots the previous one (6).
    assert_eq!(
        boot_note_read(note_words(NEXT), 3, Some(OWN)),
        NoteRead::Stale
    );
}

#[test]
fn scenario_crash_while_the_switch_writes_otadata() {
    let slots = Slots::new();
    slots.enter_switched(NEXT).unwrap();
    let mut words = note_words(OWN);
    // `begin_switch` clears, then the charger loop may name the new entry before the erase.
    store(&mut words, None);
    assert_eq!(words, CLEARED);
    store(&mut words, keep(&slots, true, Some(OWN)));
    // The previous image boots from its own entry.
    assert_eq!(boot_note_read(words, 3, Some(OWN)), NoteRead::Stale);
}

#[test]
fn scenario_unit_flashed_over_usb() {
    // The bootloader writes the sequence 1 into a blank `otadata` before the app starts.
    let mut words = CLEARED;
    store(&mut words, keep(&Slots::new(), true, Some(1)));
    assert_eq!(boot_note_read(words, 3, Some(1)), NoteRead::Valid);
}

#[test]
fn scenario_no_note_without_an_own_entry() {
    assert_eq!(keep(&Slots::new(), true, None), None);
    assert_eq!(boot_note_read(note_words(1), 3, None), NoteRead::Stale);
}

#[test]
fn scenario_stale_note_after_a_downgrade() {
    // Left in memory by the image before the downgrade; a later switch wrote sequence 9.
    assert_eq!(
        boot_note_read(note_words(NEXT), 3, Some(9)),
        NoteRead::Stale
    );
}

#[test]
fn scenario_foreign_confirmed_switch_leaves_no_note() {
    let slots = Slots::new();
    slots.enter_switched(0).unwrap();
    assert_eq!(keep(&slots, true, Some(OWN)), None);
}

// ---- P1 and P3: every order of the network side and the charger loop ------------------------

/// What the network side does for one command, each on its own as seen by the charger loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Net {
    Submit,
    Clear,
    Queue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The next network step of command 0 (ends the offer) or 1 (does not).
    Net(usize),
    Apply,
    Keep,
}

/// Replays `path` from a unit that holds its note, checking the invariants after every step.
/// Returns the steps that may follow.
fn replay(order: [Net; 3], path: &[Step]) -> Result<Vec<Step>, String> {
    let slots = Slots::new();
    let mut words = note_words(OWN);
    let mut offer = true;
    let mut done = [0; 2];
    let mut pending: [Option<(Pending<'_>, QueuedCommand)>; 2] = [None, None];
    let mut channel = VecDeque::new();
    let mut applied = [false; 2];
    for &step in path {
        match step {
            Step::Net(c) => {
                match order[done[c]] {
                    Net::Submit => pending[c] = slots.submit(Command::Pause, 0),
                    Net::Clear => store(&mut words, None),
                    Net::Queue => {
                        let queued = pending[c].as_ref().expect("submitted").1;
                        channel.push_back((c, queued));
                    }
                }
                done[c] += 1;
            }
            Step::Apply => {
                let (c, queued) = channel.pop_front().expect("queued");
                assert!(slots.run(&queued, 0, |_| {
                    offer &= c != 0;
                    Ok(Accepted { settings_rev: 0 })
                }));
                applied[c] = true;
            }
            Step::Keep => {
                let number = keep(&slots, offer, Some(OWN));
                store(&mut words, number);
            }
        }
        let fail = |what: &str| Err(format!("{what}: {path:?}"));
        let had = |c: usize, net: Net| order[..done[c]].contains(&net);
        for (c, &applied) in applied.iter().enumerate() {
            // P3: from before the command is queued until the charger holds it, no note.
            if !applied && (had(c, Net::Clear) || had(c, Net::Queue)) && words != CLEARED {
                return fail("note set with a command on its way");
            }
        }
        if !offer && words != CLEARED {
            return fail("note kept past the offer");
        }
        // P1, and the note comes back once nothing is on its way.
        if step == Step::Keep {
            let open = (0..2).any(|c| had(c, Net::Submit) && !applied[c]);
            let expected = if offer && !open {
                note_words(OWN)
            } else {
                CLEARED
            };
            if words != expected {
                return fail("wrong words after keep");
            }
        }
    }
    let mut next: Vec<Step> = (0..2)
        .filter(|&c| done[c] < order.len())
        .map(Step::Net)
        .collect();
    if !channel.is_empty() {
        next.push(Step::Apply);
    }
    // A second keep in a row changes nothing.
    if path.last() != Some(&Step::Keep) {
        next.push(Step::Keep);
    }
    Ok(next)
}

/// Depth first over every path; the number of paths that ran to their end.
fn explore(order: [Net; 3], path: &mut Vec<Step>) -> Result<usize, String> {
    let next = replay(order, path)?;
    if next.iter().all(|s| *s == Step::Keep) && path.last() == Some(&Step::Keep) {
        return Ok(1);
    }
    let mut ends = 0;
    for step in next {
        path.push(step);
        ends += explore(order, path)?;
        path.pop();
    }
    Ok(ends)
}

#[test]
fn model_every_order_of_submit_clear_queue_apply_and_keep() {
    let ends = explore([Net::Submit, Net::Clear, Net::Queue], &mut Vec::new()).unwrap();
    assert!(ends > 1000, "{ends} orders");
    // The model catches the two swapped lines: the clear after the queueing.
    let wrong = explore([Net::Submit, Net::Queue, Net::Clear], &mut Vec::new());
    assert!(
        wrong
            .as_ref()
            .is_err_and(|e| e.starts_with("note set with a command on its way")),
        "{wrong:?}"
    );
}

/// `m5-manual-start` D11: without a valid note, only a loss of supply gives a hint. The option, the
/// badges and the stored start are the charger's to judge (`evse-core`, `charger_manual_start`).
#[test]
fn boot_hint_is_a_dip_only_after_power_on_or_brown_out() {
    for cause in 0..=u8::MAX {
        let dip = matches!(cause, 1 | 15).then_some(StartHint::SupplyDip);
        assert_eq!(boot_hint(NoteRead::None, cause), dip, "cause {cause}");
        assert_eq!(boot_hint(NoteRead::Stale, cause), dip, "cause {cause}");
        assert_eq!(
            boot_hint(NoteRead::Valid, cause),
            Some(StartHint::OwnPause),
            "cause {cause}"
        );
    }
}
