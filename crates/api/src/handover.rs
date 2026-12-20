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

/// What a boot found in the three words (the log line `boot: hand-over note <..>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteRead {
    /// Magic, check word and sequence all match the entry this image booted from.
    Valid,
    /// Zeros, random words, or a bad check word.
    None,
    /// Magic and check word pass, but the sequence is 0 or not this image's entry: the note
    /// belongs to another switch (an older image left it, a downgrade and back).
    Stale,
}

impl NoteRead {
    pub const fn as_str(self) -> &'static str {
        match self {
            NoteRead::Valid => "valid",
            NoteRead::None => "none",
            NoteRead::Stale => "stale",
        }
    }
}

/// The boot reads `words` and `own_seq`, the sequence of the `otadata` entry it booted from. Valid
/// only for the magic, a matching check word, a sequence that is not 0 and is `own_seq`.
pub fn note_read(words: [u32; 3], own_seq: Option<u32>) -> NoteRead {
    let [magic, seq, check] = words;
    if magic != NOTE_MAGIC || check != !(NOTE_MAGIC ^ seq) {
        NoteRead::None
    } else if seq != 0 && own_seq == Some(seq) {
        NoteRead::Valid
    } else {
        NoteRead::Stale
    }
}

/// [`note_read`] is [`NoteRead::Valid`].
pub fn note_valid(words: [u32; 3], own_seq: Option<u32>) -> bool {
    note_read(words, own_seq) == NoteRead::Valid
}

/// Why the restart writes no note: the first design D5 "Write" rule that fails, in the rule's own
/// order, for the log line `restart: hand-over note clear (<rule>)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoNote {
    /// Not a switch by a held upload (restart before any switch, factory reset, foreign image).
    NoHeldSwitch,
    /// A command is applied but not in a published snapshot, or queued and not yet applied.
    CommandsPending,
    /// The snapshot is older than [`SNAPSHOT_MAX_AGE_MS`].
    StaleSnapshot,
    /// The link is not up.
    LinkNotUp,
    /// Not paused by a Nova gate (mode Off, user pause, external stop, unknown, ...).
    NotGatePaused,
    /// The controller button is not known to be owned by Nova.
    ButtonNotOwned,
    /// No state reading has confirmed Nova's pause yet (`pause_confirmed_at_ms` is `None`).
    PauseNotConfirmed,
}

impl NoNote {
    pub const fn as_str(self) -> &'static str {
        match self {
            NoNote::NoHeldSwitch => "no held switch",
            NoNote::CommandsPending => "command not published or still queued",
            NoNote::StaleSnapshot => "stale snapshot",
            NoNote::LinkNotUp => "link not up",
            NoNote::NotGatePaused => "not paused by a gate",
            NoNote::ButtonNotOwned => "button not owned",
            NoNote::PauseNotConfirmed => "pause not confirmed",
        }
    }
}

/// The restart's last check: the sequence to write in a note, or the rule that refuses it. All of
/// design D5 "Write" rules hold:
/// 1. a switch by a held upload (`handover_seq != 0`);
/// 2. every applied command is in a published snapshot and none is queued (`view`, read by the
///    caller before `snapshot`);
/// 3. the snapshot is at most [`SNAPSHOT_MAX_AGE_MS`] old at `now_ms` (the snapshot's clock);
/// 4. it shows the link up and the charger paused by Nova for a gate (not mode Off, a user pause,
///    an external stop or an unknown state);
/// 5. it shows the controller button owned by Nova (A36);
/// 6. it shows Nova's pause confirmed by a state reading (`pause_confirmed_at_ms`): a reading of
///    the sleeping controller after the controller accepted Nova's latest run command, a `$FS`.
///    Safety review 8.3 LOW-1: an external stop whose resume the controller refused, then the
///    hold's `$FS`, shows a gate pause until the next reading latches the stop again, and that
///    reading is the first that could confirm the pause.
pub fn handover_verdict(
    snapshot: &Snapshot,
    now_ms: u64,
    view: HandoverView,
) -> Result<u32, NoNote> {
    let state = &snapshot.state;
    let gate_pause = matches!(
        state.status,
        ChargeStatus::Paused {
            by: PausedBy::Nova(PauseCause::Gate)
        }
    );
    if view.handover_seq == 0 {
        Err(NoNote::NoHeldSwitch)
    } else if !(view.runs_published && view.no_slot_open) {
        Err(NoNote::CommandsPending)
    } else if now_ms.saturating_sub(snapshot.read_at_ms) > SNAPSHOT_MAX_AGE_MS {
        Err(NoNote::StaleSnapshot)
    } else if state.link != LinkStatus::Up {
        Err(NoNote::LinkNotUp)
    } else if !gate_pause {
        Err(NoNote::NotGatePaused)
    } else if !state.button_owned {
        Err(NoNote::ButtonNotOwned)
    } else if state.pause_confirmed_at_ms.is_none() {
        Err(NoNote::PauseNotConfirmed)
    } else {
        Ok(view.handover_seq)
    }
}

/// [`handover_verdict`] without the reason.
pub fn handover_note(snapshot: &Snapshot, now_ms: u64, view: HandoverView) -> Option<u32> {
    handover_verdict(snapshot, now_ms, view).ok()
}

#[cfg(test)]
mod tests;
