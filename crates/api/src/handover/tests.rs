//! Task 2.3 (design D5, I6, I13), L1.

use evse_core::charger::{
    ChargeStatus, Charger, ChargerConfig, LinkStatus, PauseCause, PausedBy, UserSettings,
};

use super::*;

fn snapshot(
    status: ChargeStatus,
    link: LinkStatus,
    button_owned: bool,
    read_at_ms: u64,
) -> Snapshot {
    let cfg = ChargerConfig::new(32_000);
    let mut s = Snapshot::read(&Charger::new(cfg, UserSettings::defaults(&cfg)), read_at_ms);
    s.state.status = status;
    s.state.link = link;
    s.state.button_owned = button_owned;
    // A reading confirmed Nova's pause (rule 6), as on the held path; the rule's own tests
    // clear it.
    s.state.pause_confirmed_at_ms = Some(read_at_ms);
    s
}

fn view(seq: u32, published: bool, none_open: bool) -> HandoverView {
    HandoverView {
        handover_seq: seq,
        runs_published: published,
        no_slot_open: none_open,
    }
}

const GATE: ChargeStatus = ChargeStatus::Paused {
    by: PausedBy::Nova(PauseCause::Gate),
};
const NOW: u64 = 100_000;

#[test]
fn table_handover_note_over_every_dimension() {
    let statuses = [
        ChargeStatus::Unknown,
        ChargeStatus::Disconnected,
        ChargeStatus::Connected,
        ChargeStatus::Charging,
        ChargeStatus::Paused {
            by: PausedBy::External,
        },
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::ModeOff),
        },
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::UserPause),
        },
        GATE,
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::MinOffTime),
        },
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::Resuming),
        },
        ChargeStatus::Disabled,
        ChargeStatus::Fault { state: 4 },
    ];
    let links = [
        LinkStatus::Up,
        LinkStatus::Syncing,
        LinkStatus::Down,
        LinkStatus::Unsupported,
    ];
    let mut some = 0;
    for status in statuses {
        for link in links {
            for owned in [true, false] {
                for published in [true, false] {
                    for none_open in [true, false] {
                        for seq in [0, 7] {
                            for (age, confirmed) in [0, 1000, 1001, 60_000]
                                .into_iter()
                                .flat_map(|age| [(age, true), (age, false)])
                            {
                                let mut s = snapshot(status, link, owned, NOW - age);
                                if !confirmed {
                                    s.state.pause_confirmed_at_ms = None;
                                }
                                let got = handover_note(&s, NOW, view(seq, published, none_open));
                                let expect = status == GATE
                                    && link == LinkStatus::Up
                                    && owned
                                    && confirmed
                                    && published
                                    && none_open
                                    && seq != 0
                                    && age <= 1000;
                                assert_eq!(
                                    got,
                                    expect.then_some(7),
                                    "{status:?} {link:?} owned={owned} published={published} \
                                     none_open={none_open} seq={seq} age={age} \
                                     confirmed={confirmed}"
                                );
                                some += usize::from(got.is_some());
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(some, 2, "only the two ages within the bound");
}

#[test]
fn a_snapshot_published_after_the_check_time_counts_as_fresh() {
    // Core 1 published between the two clock reads: age saturates to 0.
    let s = snapshot(GATE, LinkStatus::Up, true, NOW + 20);
    assert_eq!(handover_note(&s, NOW, view(7, true, true)), Some(7));
}

#[test]
fn table_note_valid() {
    let good = note_words(7);
    assert!(note_valid(good, Some(7)));
    assert!(!note_valid([0; 3], Some(7)), "zeros");
    assert!(!note_valid([0; 3], None));
    assert!(!note_valid(
        [0xdead_beef, 0x1234_5678, 0x9abc_def0],
        Some(0x1234_5678)
    ));
    assert!(!note_valid([NOTE_MAGIC, 7, 0], Some(7)), "bad check word");
    assert!(!note_valid([NOTE_MAGIC, 7, !(NOTE_MAGIC ^ 8)], Some(7)));
    assert!(
        !note_valid([NOTE_MAGIC ^ 1, 7, !((NOTE_MAGIC ^ 1) ^ 7)], Some(7)),
        "magic"
    );
    assert!(!note_valid(note_words(0), Some(0)), "sequence 0");
    assert!(!note_valid(good, None), "own sequence unknown");
    assert!(!note_valid(good, Some(8)), "own sequence different");
    assert!(!note_valid(good, Some(0)));
}

#[test]
fn scenario_note_written_after_a_held_update() {
    let s = snapshot(GATE, LinkStatus::Up, true, NOW);
    let seq = handover_note(&s, NOW, view(7, true, true)).expect("note");
    assert_eq!(
        note_words(seq),
        [NOTE_MAGIC, 7, !(NOTE_MAGIC ^ 7)],
        "magic, the sequence, the complement of the magic XOR the sequence"
    );
    assert!(note_valid(note_words(seq), Some(7)));
}

#[test]
fn scenario_button_not_owned_at_the_restart() {
    let s = snapshot(GATE, LinkStatus::Up, false, NOW);
    assert_eq!(handover_note(&s, NOW, view(7, true, true)), None);
}

#[test]
fn scenario_restart_that_gives_up_with_a_command_not_yet_published() {
    let s = snapshot(GATE, LinkStatus::Up, true, NOW);
    assert_eq!(handover_note(&s, NOW, view(7, false, true)), None);
}

#[test]
fn scenario_restart_with_a_command_still_queued() {
    let s = snapshot(GATE, LinkStatus::Up, true, NOW);
    assert_eq!(handover_note(&s, NOW, view(7, true, false)), None);
}

#[test]
fn scenario_foreign_confirmed_switch_leaves_no_note() {
    let s = snapshot(GATE, LinkStatus::Up, true, NOW);
    assert_eq!(handover_note(&s, NOW, view(0, true, true)), None);
}

#[test]
fn scenario_stale_note_after_a_downgrade() {
    // The note names the first switch (sequence 7); a later switch booted from sequence 9.
    assert!(!note_valid(note_words(7), Some(9)));
    assert!(note_valid(note_words(7), Some(7)));
}

#[test]
fn the_refusal_names_the_first_failing_rule() {
    let good = snapshot(GATE, LinkStatus::Up, true, NOW);
    assert_eq!(handover_verdict(&good, NOW, view(7, true, true)), Ok(7));
    assert_eq!(
        handover_verdict(&good, NOW, view(0, true, true)),
        Err(NoNote::NoHeldSwitch)
    );
    assert_eq!(
        handover_verdict(&good, NOW, view(7, false, true)),
        Err(NoNote::CommandsPending)
    );
    assert_eq!(
        handover_verdict(&good, NOW + 1001, view(7, true, true)),
        Err(NoNote::StaleSnapshot)
    );
    let down = snapshot(GATE, LinkStatus::Down, true, NOW);
    assert_eq!(
        handover_verdict(&down, NOW, view(7, true, true)),
        Err(NoNote::LinkNotUp)
    );
    let off = snapshot(
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::ModeOff),
        },
        LinkStatus::Up,
        true,
        NOW,
    );
    assert_eq!(
        handover_verdict(&off, NOW, view(7, true, true)),
        Err(NoNote::NotGatePaused)
    );
    let button = snapshot(GATE, LinkStatus::Up, false, NOW);
    assert_eq!(
        handover_verdict(&button, NOW, view(7, true, true)),
        Err(NoNote::ButtonNotOwned)
    );
    let mut unconfirmed = snapshot(GATE, LinkStatus::Up, true, NOW);
    unconfirmed.state.pause_confirmed_at_ms = None;
    assert_eq!(
        handover_verdict(&unconfirmed, NOW, view(7, true, true)),
        Err(NoNote::PauseNotConfirmed)
    );
}

/// Safety review 8.3 LOW-1: a gate pause that no reading has confirmed writes no note, whatever
/// else holds; the log names the rule.
#[test]
fn scenario_no_note_for_a_pause_not_confirmed_by_a_reading() {
    let mut s = snapshot(GATE, LinkStatus::Up, true, NOW);
    s.state.pause_confirmed_at_ms = None;
    assert_eq!(
        handover_verdict(&s, NOW, view(7, true, true)),
        Err(NoNote::PauseNotConfirmed)
    );
    assert_eq!(NoNote::PauseNotConfirmed.as_str(), "pause not confirmed");
    // Any confirmation time passes: the rule asks for a reading, not for its age.
    s.state.pause_confirmed_at_ms = Some(0);
    assert_eq!(handover_verdict(&s, NOW, view(7, true, true)), Ok(7));
}

#[test]
fn the_boot_log_word_follows_the_words() {
    assert_eq!(note_read(note_words(7), Some(7)), NoteRead::Valid);
    assert_eq!(note_read(note_words(7), Some(8)), NoteRead::Stale);
    assert_eq!(note_read(note_words(7), None), NoteRead::Stale);
    assert_eq!(note_read(note_words(0), Some(0)), NoteRead::Stale);
    assert_eq!(note_read([0, 0, 0], Some(7)), NoteRead::None);
    let mut bad = note_words(7);
    bad[2] ^= 1;
    assert_eq!(note_read(bad, Some(7)), NoteRead::None);
}
