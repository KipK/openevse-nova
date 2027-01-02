//! The hand-over note (change `m2-pause-across-restart`, design D3 to D6): three words in RTC slow
//! memory that tell the next boot, after a restart, a panic or a watchdog reset, that the sleeping
//! controller it finds is Nova's own gate pause. The decisions are the `api::handover` functions;
//! this module only owns the memory. A fourth word, beside them and with no link to them, tells the next
//! start that an encrypted MQTT attempt was under way ([`mark_attempt`], change `m6-mqtt-tls` D6).
//!
//! - Control loop: [`keep`], after every `poll_transmit`. The only one that sets the note: it needs
//!   the `Charger`, which nothing else can reach once the control loop runs.
//! - Network side: [`clear`], before a command is queued (`command_queue`) and at an update's switch
//!   before the first `otadata` erase (`ota.rs`). It never sets the note.
//! - Boot: [`take`], then [`judge`].
//!
//! One persistent static, the only one of the image: `build.sh` fails unless it sits at
//! `_rtc_slow_persistent_start` and fills the whole `.rtc_slow.persistent` section, so the address is
//! the same in every image. No `unsafe`: the static is not `mut` (esp-hal implements `Persistable`
//! for `portable_atomic` atomics).
//!
//! Zeroed by esp-hal only on a power-on reset; kept across `software_reset()`, watchdog and panic
//! resets. Garbage is rejected by the magic and check words.
//!
//! Plain loads and stores only, never an atomic read-modify-write (`swap`, `fetch_*`,
//! `compare_exchange`): on the classic ESP32 those compile to the `s32c1i` compare-and-swap loop,
//! which is only known to work on internal SRAM.

use api::handover::{boot_hint, boot_note_read, note_stores, note_to_keep};
use api::mqtt::reconnect::ATTEMPT_MARK;
use evse_core::charger::{Charger, StartHint};
use log::info;
use portable_atomic::{AtomicU32, Ordering};

use crate::shared::SLOTS;

#[esp_hal::ram(unstable(rtc_slow, persistent))]
static NOTE: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

/// The sequence of the `otadata` entry this image booted from, 0 for none (a sequence is never 0).
/// Written by [`judge`] before the control loop starts, then only read.
static OWN_ENTRY: AtomicU32 = AtomicU32::new(0);

/// Test images only (`no-handover-note` implies `test-hooks`, which `build.rs` refuses in release):
/// behave as an image from before the note existed, for the downgrade test. It neither reads, sets
/// nor clears the words, and logs nothing about them.
const IGNORED: bool = cfg!(feature = "no-handover-note");

fn load() -> [u32; 3] {
    let [magic, number, check, _] = &NOTE;
    [magic, number, check].map(|cell| cell.load(Ordering::SeqCst))
}

/// The word of the MQTT task, which alone uses it: an encrypted attempt is under way, or not any more.
/// Written only on a change: `watch` says it again at each look.
pub fn mark_attempt(under_way: bool) {
    let word = if under_way { ATTEMPT_MARK } else { 0 };
    if attempt_word() != word {
        NOTE[3].store(word, Ordering::SeqCst);
    }
}

/// That word as the last run left it, or anything after an image that did not know it.
pub fn attempt_word() -> u32 {
    NOTE[3].load(Ordering::SeqCst)
}

/// Makes the words the note for the entry `number`, or three zeros. False when they already were.
fn put(number: Option<u32>) -> bool {
    let Some(stores) = note_stores(load(), number) else {
        return false;
    };
    for (index, word) in stores {
        if let Some(cell) = NOTE.get(index) {
            cell.store(word, Ordering::SeqCst);
        }
    }
    true
}

/// Control loop, after every `poll_transmit` and before the frame it gave is written: the note is
/// set while the charger offers its pause and no command is on its way, and clear otherwise.
///
/// Decided and stored in one critical section of `Slots`, so that no command is queued and no
/// switch recorded in between. Both cores wait on that section: nothing else goes in it, and a
/// change is logged after it.
pub fn keep(charger: &Charger) {
    if IGNORED {
        return;
    }
    let offer = charger.own_pause_to_hand_over();
    let own = Some(OWN_ENTRY.load(Ordering::Relaxed)).filter(|&seq| seq != 0);
    let changed = SLOTS.with_note_view(|view| {
        let number = note_to_keep(offer, view, own);
        put(number).then_some(number)
    });
    match changed {
        Some(Some(number)) => info!("control: hand-over note set (entry {number})"),
        Some(None) => info!("control: hand-over note clear"),
        None => {}
    }
}

/// Network side: no note from here on. The caller has opened the command's slot or recorded the
/// switch, so the control loop does not set the old note again.
pub fn clear() {
    if !IGNORED && put(None) {
        info!("network: hand-over note clear");
    }
}

/// What [`take`] found.
#[must_use]
pub struct Taken {
    words: [u32; 3],
    reset_cause: u8,
}

/// Boot, right after `esp_hal::init`: reads the words and the reset cause, and clears the words, so
/// that no later boot finds this note, even if this one crashes before [`judge`]. Nothing races it:
/// the control loop has not started.
pub fn take() -> Taken {
    let reset_cause = crate::watchdog::reset_cause();
    if IGNORED {
        // Keeps the static in the image, where `build.sh` checks its address; reads nothing.
        core::hint::black_box(&NOTE);
        return Taken {
            words: [0; 3],
            reset_cause,
        };
    }
    let words = load();
    put(None);
    Taken { words, reset_cause }
}

impl Taken {
    /// Test images: `boot: hand-over words <number|none>` to the log UART, the only trace of the
    /// words in an image that crashes before [`judge`]. Written straight to `uart`: the logger's
    /// pipe is drained only once `main` yields, which such an image never does. So this line has no
    /// time stamp and comes before the boot banner.
    #[cfg(all(feature = "test-hooks", not(feature = "emu-console-uart0")))]
    pub fn log_words(&self, uart: &mut impl core::fmt::Write) {
        if IGNORED {
            return;
        }
        let _ = match self.words {
            [0, 0, 0] => write!(uart, "boot: hand-over words none\r\n"),
            [_, number, _] => write!(uart, "boot: hand-over words {number}\r\n"),
        };
    }
}

/// Boot, once `storage::boot` gave `own_entry` and before the `Charger` and the RAPI UART exist:
/// the hint for a valid note, or for a loss of supply. Also keeps `own_entry` for [`keep`].
pub fn judge(taken: Taken, own_entry: Option<u32>) -> Option<StartHint> {
    if IGNORED {
        return None;
    }
    OWN_ENTRY.store(own_entry.unwrap_or(0), Ordering::Relaxed);
    let read = boot_note_read(taken.words, taken.reset_cause, own_entry);
    info!("boot: hand-over note {}", read.as_str());
    boot_hint(read, taken.reset_cause)
}
