//! The hand-over note (change `m2-ota-not-while-charging`, design D5, A17, A18): three words in
//! RTC slow memory that survive the software reset of an update's switch. The decisions are the
//! `api::handover` functions; this module only owns the memory.
//!
//! One persistent static, the only one of the image: `build.sh` fails unless it sits at
//! `_rtc_slow_persistent_start` and fills the whole `.rtc_slow.persistent` section (design A18,
//! task 3.6), so the address is the same in every build and image of this change. No `unsafe`:
//! the static is not `mut` (esp-hal implements `Persistable` for `portable_atomic` atomics).
//!
//! Zeroed by esp-hal only on a power-on reset; kept across `software_reset()`, watchdog and
//! panic resets. A brownout can leave garbage, which the magic and check words reject.

#[cfg(not(feature = "no-handover-note"))]
use api::handover::{NoteRead, note_read};
use evse_core::charger::StartHint;
use log::info;
use portable_atomic::AtomicU32;
#[cfg(not(feature = "no-handover-note"))]
use portable_atomic::Ordering;

#[esp_hal::ram(unstable(rtc_slow, persistent))]
static NOTE: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

/// The restart's last step: stores `words` (a note or three zeros), the magic word last. Nothing
/// awaits between this and the reset.
#[cfg(not(feature = "no-handover-note"))]
pub fn write(words: [u32; 3]) {
    for (cell, word) in NOTE.iter().zip(words.iter()).rev() {
        cell.store(*word, Ordering::SeqCst);
    }
}

/// The boot's read, and the clear: the words are zero after this, whatever they were, so a
/// second boot never finds the same note (design D5 "Read").
///
/// Plain loads, then plain stores, never an atomic read-modify-write (`swap`, `fetch_*`,
/// `compare_exchange`): on the classic ESP32 those compile to the `s32c1i` compare-and-swap loop,
/// which is only known to work on internal SRAM, and a loop that never ends here would hang every
/// boot before the `Charger` exists. Probe 0.1b proved plain loads and stores on RTC slow memory
/// only. Nothing races them: core 1 has not started and nothing else touches the note.
#[cfg(not(feature = "no-handover-note"))]
fn take() -> [u32; 3] {
    let mut words = [0u32; 3];
    for (cell, word) in NOTE.iter().zip(words.iter_mut()) {
        *word = cell.load(Ordering::SeqCst);
    }
    // The magic first, so a boot cut in the middle leaves no valid note.
    for cell in &NOTE {
        cell.store(0, Ordering::SeqCst);
    }
    words
}

/// At boot, after the self-mark gave `own_seq` and before the `Charger` and the RAPI UART exist
/// (design A33): reads and clears the words, logs `boot: hand-over note <valid|none|stale>`, and
/// gives the hint for a valid note, the entry this image booted from being the one that the
/// switch of the note wrote (design I13).
#[cfg(not(feature = "no-handover-note"))]
pub fn boot_hint(own_seq: Option<u32>) -> Option<StartHint> {
    let read = note_read(take(), own_seq);
    info!("boot: hand-over note {}", read.as_str());
    (read == NoteRead::Valid).then_some(StartHint::UpdateHandover)
}

// Test images only (`no-handover-note` implies `test-hooks`, which `build.rs` refuses in release): the
// image of an older release, for the downgrade test of design I13 (task 6.6). It neither reads nor clears
// the note at boot (no `boot: hand-over note` line, no hint) and never writes it at a restart, so the
// words that an earlier image left stay as they are. `black_box(&NOTE)` takes the address and reads
// nothing: it keeps the static in the image, where `build.sh` checks its address.

/// The restart's last step on this image: the note is left untouched.
#[cfg(feature = "no-handover-note")]
pub fn write(_words: [u32; 3]) {
    core::hint::black_box(&NOTE);
    info!("restart: no-handover-note image, the note is left as it is");
}

/// The boot on this image: the note is neither read nor cleared, and there is no hint.
#[cfg(feature = "no-handover-note")]
pub fn boot_hint(_own_seq: Option<u32>) -> Option<StartHint> {
    core::hint::black_box(&NOTE);
    None
}
