//! The hand-over note across the restart of a held update (OpenSpec change
//! `m2-ota-not-while-charging`, design D5). Pure decisions: the glue owns the three RTC words,
//! reads the [`HandoverView`] and the snapshot in that order at the restart's last check, and
//! reads and clears the words at boot.
//!
//! The note is three words, `[NOTE_MAGIC, seq, !(NOTE_MAGIC ^ seq)]`, where `seq` is the
//! `otadata` sequence the update's switch wrote: a boot accepts it only if it came from that very
//! entry (design I13), so a note left by an older image can never be taken by a later switch.
//! Three zeros are the cleared note.

use evse_core::charger::{ChargeStatus, LinkStatus, PauseCause, PausedBy};

use crate::queue::HandoverView;
use crate::state::{Snapshot, SNAPSHOT_MAX_AGE_MS};

/// Word 0 of a note. Distinct from the words of probe 0.1 (`0x4e4f54xx`), so leftovers of a probe
/// image on a bench board never pass.
pub const NOTE_MAGIC: u32 = 0x4f54_4148;

/// The three words of a note for the switch that wrote `seq`.
pub const fn note_words(seq: u32) -> [u32; 3] {
    [NOTE_MAGIC, seq, !(NOTE_MAGIC ^ seq)]
}

/// The boot reads `words` and `own_seq`, the sequence of the `otadata` entry it booted from. Valid
/// only for the magic, a matching check word, a sequence that is not 0 and is `own_seq`.
pub fn note_valid(words: [u32; 3], own_seq: Option<u32>) -> bool {
    let [magic, seq, check] = words;
    magic == NOTE_MAGIC && check == !(NOTE_MAGIC ^ seq) && seq != 0 && own_seq == Some(seq)
}

/// The restart's last check: the sequence to write in a note, or `None` for three zeros. All of
/// design D5 "Write" rules hold:
/// 1. a switch by a held upload (`handover_seq != 0`);
/// 2. every applied command is in a published snapshot and none is queued (`view`, read by the
///    caller before `snapshot`);
/// 3. the snapshot is at most [`SNAPSHOT_MAX_AGE_MS`] old at `now_ms` (the snapshot's clock);
/// 4. it shows the link up and the charger paused by Nova for a gate (not mode Off, a user pause,
///    an external stop or an unknown state);
/// 5. it shows the controller button owned by Nova (A36).
pub fn handover_note(snapshot: &Snapshot, now_ms: u64, view: HandoverView) -> Option<u32> {
    let state = &snapshot.state;
    let fresh = now_ms.saturating_sub(snapshot.read_at_ms) <= SNAPSHOT_MAX_AGE_MS;
    let gate_pause = matches!(
        state.status,
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::Gate)
        }
    );
    (view.handover_seq != 0
        && view.runs_published
        && view.no_slot_open
        && fresh
        && state.link == LinkStatus::Up
        && gate_pause
        && state.button_owned)
        .then_some(view.handover_seq)
}

#[cfg(test)]
mod tests;
