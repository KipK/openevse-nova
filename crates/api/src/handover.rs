//! The hand-over note (OpenSpec change `m2-pause-across-restart`, design D3 to D6): what tells
//! the next boot that the sleeping controller it finds is Nova's own gate pause. Pure decisions;
//! the glue owns the three RTC words and only loads and stores them:
//!
//! - charger loop, after every `poll_transmit`: inside [`Slots::with_note_view`], the number
//!   [`note_to_keep`] gives and the stores [`note_stores`] gives for it;
//! - network side, before it queues a command, and at a switch before the first `otadata` erase:
//!   the stores of `note_stores(words, None)`. It never sets the note;
//! - boot: the words are read and cleared first, then judged by [`boot_note_read`].
//!
//! The note is three words, `[NOTE_MAGIC, n, !(NOTE_MAGIC ^ n)]`, where `n` names the `otadata`
//! entry the next boot comes from if no image fails before that: a boot accepts the note only if
//! it came from that very entry, so a note left by an older image can never be taken by a later
//! switch. Three zeros are the cleared note.
//!
//! [`Slots::with_note_view`]: crate::queue::Slots::with_note_view

use evse_core::charger::StartHint;

use crate::queue::NoteView;

/// Word 0 of a note. Distinct from the words of probe 0.1 (`0x4e4f54xx`), so leftovers of a probe
/// image on a bench board never pass.
pub const NOTE_MAGIC: u32 = 0x4f54_4148;

/// The three words of a note that names the entry `number`.
pub const fn note_words(number: u32) -> [u32; 3] {
    [NOTE_MAGIC, number, !(NOTE_MAGIC ^ number)]
}

/// The number the note must name now, `None` for no note. `offer` is the charger's
/// `own_pause_to_hand_over` after its last input; `own` is the sequence of the `otadata` entry
/// the running image booted from, `None` when no entry selects its slot or `otadata` cannot be
/// read.
pub fn note_to_keep(offer: bool, view: &NoteView, own: Option<u32>) -> Option<u32> {
    if !offer || !view.no_slot_open {
        None
    } else if view.switched {
        // The switch's own entry, never the running one; 0: a switch without a hold.
        (view.handover_seq != 0).then_some(view.handover_seq)
    } else {
        own
    }
}

/// The stores, `(word index, value)` in this order, that turn the words `current` into the note
/// for `keep`; `None` when they already hold it. A reset between two stores leaves no valid
/// note, or a whole one: a clear voids the magic word first, a note gets it last.
pub fn note_stores(current: [u32; 3], keep: Option<u32>) -> Option<[(usize, u32); 3]> {
    let wanted = keep.map_or([0; 3], note_words);
    if current == wanted {
        return None;
    }
    let [magic, number, check] = wanted;
    let mut stores = [(0, magic), (1, number), (2, check)];
    if keep.is_some() {
        stores.reverse();
    }
    Some(stores)
}

/// What a boot found in the three words (the log line `boot: hand-over note <..>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteRead {
    /// Magic, check word and number all match the entry this image booted from, after a reset
    /// that keeps the note.
    Valid,
    /// Zeros, random words, or a bad check word.
    None,
    /// Magic and check word pass, but the number is 0 or not this image's entry (an older image
    /// left it, a rollback), or the reset cause is not one that keeps the note.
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

/// What the boot makes of the words it read: `reset_cause` is the chip's code, `own` as in
/// [`note_to_keep`]. Valid only after a software reset (3: restart or panic) or Nova's watchdog
/// (7), and only for a note that names the entry this image booted from. Any other cause is read
/// as if the entry were unknown: it is a filter for resets Nova does not make, not a proof.
pub fn boot_note_read(words: [u32; 3], reset_cause: u8, own: Option<u32>) -> NoteRead {
    note_read(words, own.filter(|_| matches!(reset_cause, 3 | 7)))
}

/// What this boot tells the charger of the sleeping controller it may find: a valid note, or else a
/// loss of Nova's supply (`m5-manual-start` D11), power-on (1) or brown-out (15) on esp32 and
/// esp32s3. The charger judges the rest: the option, the badges, the stored start, the reading.
pub fn boot_hint(note: NoteRead, reset_cause: u8) -> Option<StartHint> {
    if note == NoteRead::Valid {
        Some(StartHint::OwnPause)
    } else {
        matches!(reset_cause, 1 | 15).then_some(StartHint::SupplyDip)
    }
}

/// Valid only for the magic, a matching check word, a number that is not 0 and is `own`.
fn note_read(words: [u32; 3], own: Option<u32>) -> NoteRead {
    let [magic, number, check] = words;
    if magic != NOTE_MAGIC || check != !(NOTE_MAGIC ^ number) {
        NoteRead::None
    } else if number != 0 && own == Some(number) {
        NoteRead::Valid
    } else {
        NoteRead::Stale
    }
}

#[cfg(test)]
mod tests;
