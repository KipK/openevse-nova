//! Image validity (change `m1-firmware-integration`, design D9 "Image validity", task 6.3): the
//! `config` task, the one flash owner, marks the running OTA slot valid once the image has been
//! healthy for 30 s, so a rollback-capable bootloader keeps it at the next reboot.
//!
//! The decision is `api::validity::ImageValidity` (L1). This module samples its inputs about
//! once a second from the `config` task's loop ([`Marker::poll`], [`Marker::deadline`]): the
//! control core's turn counter, whether the HTTP server listens, whether the network came up,
//! the boot status of every record, and whether the record map is writable (read-only from boot
//! or latched at run time means no mark, design D7). No task of its own: one more would grow the
//! statics of a stack that has little margin over its 32 KB floor (design D14).
//!
//! The `otadata` logic is `nvs_map::otadata` (L1): the partition table is read one 32-byte entry
//! at a time, then the two 32-byte `otadata` entries, all through `ParkedFlash::read` (no table
//! buffer, no 4 KiB stack buffer: the library `esp-bootloader-esp-idf` reads through both). The
//! active entry is the one the bootloader boots by; its slot must be the running one (the cache
//! MMU's first entry, as ESP-IDF and the library read it), and its state must await confirmation
//! (`New` or `PendingVerify`). Then, through `RecordMap::outside` (a flash that refuses the
//! map's own sectors), one `ParkedFlash::erase` of that entry's sector and one
//! `ParkedFlash::write` of the 32 bytes with the state set to `Valid`, the sequence, label and
//! CRC as they were: **one mark costs one erase of one 4 KiB `otadata` sector**, at most one
//! mark per boot, none when the state is settled (`Valid`, or `Undefined` from a bootloader
//! without rollback). Each is a normal flash operation of design D7 (spacing, one core-1 turn,
//! core 1 parked inside the critical section), so a user write that arrives meanwhile waits for
//! at most the three operations (about 0.6 s worst case).
//!
//! Power cut between the erase and the write: the selected entry is blank or has a bad CRC, so
//! the bootloader ignores it and boots by the other `otadata` sector if that holds a valid
//! entry, else the factory app, else `ota_0` (not necessarily the previous slot). The window is
//! the erase plus the write (about 60 to 120 ms), against the 11 ms of a single 4 KiB program.
//! Availability only.
//! A write that fails after the erase is tried once more at once.
//!
//! Restart in that window (task 10.1, global safety review): [`OTADATA_REWRITE`] is set from just
//! before the erase through the read-back, and `restart_task` does not reset while it is set (it
//! checks it again after its log flush, with no `.await` before the reset; both tasks run on the
//! core-0 executor). So a restart lands before the erase or after the read-back, never between.
//!
//! One attempt per boot, success or not: a failing flash must not turn into an erase loop.
//! Reboot: everything here starts again from the stored state.

use core::sync::atomic::{AtomicBool, Ordering};

use alloc::boxed::Box;

use api::validity::{Denied, Health, ImageValidity, Verdict};
use config::{RecordKey, RecordStatus};
use embassy_time::{Duration, Instant};
use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};
use log::{info, warn};
use nvs_map::{
    ImageState, OTA_ENTRY_LEN, OtaLayoutError, OtaScan, OutsideFlash, OutsideFlashError,
    PARTITION_TABLE_LEN, PARTITION_TABLE_OFFSET, active_entry, confirmed, parse_entry,
};

use crate::config_task::with_config;
use crate::flash::{FlashError, ParkedFlash};
use crate::storage::Records;

/// Set by every HTTP task just before its first `accept` (a TCP socket listens from that call).
pub static HTTP_LISTENING: AtomicBool = AtomicBool::new(false);

/// The selected `otadata` entry is being rewritten (from its erase through its read-back): the
/// restart waits (module doc). Written only by [`Rewrite`].
pub static OTADATA_REWRITE: AtomicBool = AtomicBool::new(false);

/// Holds [`OTADATA_REWRITE`] for its lifetime, so every exit of the mark releases the restart.
struct Rewrite;

impl Rewrite {
    fn begin() -> Self {
        OTADATA_REWRITE.store(true, Ordering::Release);
        Rewrite
    }
}

impl Drop for Rewrite {
    fn drop(&mut self) {
        OTADATA_REWRITE.store(false, Ordering::Release);
    }
}

const SAMPLE_PERIOD: Duration = Duration::from_secs(1);
const SECTOR: u32 = nvs_map::FLASH_SECTOR as u32;
const ENTRY: usize = OTA_ENTRY_LEN;

type Flash<'a> = OutsideFlash<'a, ParkedFlash>;
type FlashFailure = OutsideFlashError<FlashError>;

/// What the mark found or did.
#[derive(Debug)]
enum Outcome {
    /// The entry awaited confirmation and reads back `Valid`.
    Marked(ImageState),
    /// The state needs no change.
    Settled(ImageState),
    /// Not an OTA unit (no `otadata`, fewer than two slots), or no entry selects a slot (a USB
    /// flash leaves `otadata` blank): nothing to confirm.
    NoOtaSlot,
    /// The table's `otadata` or the selected slot cannot be used.
    Unusable(&'static str),
    /// The slot `otadata` selects is not the one running (the bootloader fell back): not ours to
    /// mark. Flash offsets of the selected slot and of the running one.
    NotTheRunningSlot { selected: u32, booted: u32 },
    /// A flash read, erase or write failed.
    Failed(&'static str, FlashFailure),
    /// The entry did not read back as `Valid`.
    NotConfirmed,
}

/// The gate and its sampling clock; lives in the `config` task.
pub struct Marker {
    gate: Option<ImageValidity>,
    next_sample: Instant,
}

impl Marker {
    pub const fn new() -> Self {
        Marker {
            gate: Some(ImageValidity::new()),
            next_sample: Instant::MIN,
        }
    }

    /// When the `config` task must wake to sample again; `None` once the question is closed.
    pub fn deadline(&self) -> Option<Instant> {
        self.gate.is_some().then_some(self.next_sample)
    }

    /// Sample once if a second has passed; mark or deny when the gate says so.
    pub async fn poll(&mut self, map: &mut Option<Records>) {
        let now = Instant::now();
        let Some(gate) = self.gate.as_mut().filter(|_| now >= self.next_sample) else {
            return;
        };
        self.next_sample = now + SAMPLE_PERIOD;
        let health = Health {
            core1_turns: crate::shared::CORE1_ALIVE.load(Ordering::Acquire),
            http_listening: HTTP_LISTENING.load(Ordering::Acquire),
            network_up: crate::wifi::network_came_up(),
            records_readable: with_config(|c| {
                RecordKey::ALL
                    .iter()
                    .all(|k| !matches!(c.boot_status(*k), RecordStatus::Unreadable(_)))
            })
            .unwrap_or(false),
            storage_writable: map.as_ref().is_some_and(|m| !m.is_read_only()),
        };
        match gate.sample(now.as_millis(), health) {
            Verdict::Wait => {}
            Verdict::Never(why) => {
                self.gate = None;
                match why {
                    Denied::UnreadableRecord => {
                        warn!("image: not marked valid: a stored record is unreadable")
                    }
                    Denied::StorageReadOnly => {
                        warn!("image: not marked valid: the storage is read-only or absent")
                    }
                }
            }
            Verdict::Mark => {
                self.gate = None;
                if let Some(map) = map {
                    // The mark's state (scan, layout, buffers) lives in a heap block for the
                    // length of the call, not in the `config` task's future (design D14: that
                    // is static memory, with little margin over the stack floor).
                    match crate::http::try_box_with(map.outside(), mark) {
                        Ok(call) => report(Box::into_pin(call).await),
                        Err(_) => warn!("image: no memory for the mark, not marked valid"),
                    }
                }
            }
        }
    }
}

fn report(outcome: Outcome) {
    match outcome {
        Outcome::Marked(from) => info!(
            "image: running slot marked valid after 30 s of healthy running (otadata {from:?} -> Valid, one sector erased)"
        ),
        Outcome::Settled(state) => info!("image: otadata state {state:?}, nothing to mark"),
        Outcome::NoOtaSlot => info!("image: no OTA slot selected in otadata, nothing to mark"),
        Outcome::Unusable(what) => warn!("image: not marked valid: {what}"),
        Outcome::NotTheRunningSlot { selected, booted } => warn!(
            "image: the slot otadata selects ({selected:#x}) is not the running one ({booted:#x}), not marked valid"
        ),
        Outcome::Failed(step, e) => {
            warn!("image: marking the running slot valid failed at {step}: {e:?}")
        }
        Outcome::NotConfirmed => warn!("image: the otadata entry did not read back as valid"),
    }
}

/// Flash offset of the app partition the cache MMU maps first: the running image's, in 64 KB
/// pages as ESP-IDF's `mmu_hal` and esp-bootloader-esp-idf 0.6.0 read it. esp-emu runs this on
/// esp32s3 (L2); the classic chip's register is L3.
fn booted_offset() -> u32 {
    #[cfg(feature = "esp32")]
    const MMU_ENTRY_0: usize = 0x3FF1_0000;
    #[cfg(feature = "esp32s3")]
    const MMU_ENTRY_0: usize = 0x600C_5000;
    // SAFETY: a read of a fixed memory-mapped word that exists on this chip and has no side effect.
    let entry = unsafe { (MMU_ENTRY_0 as *const u32).read_volatile() };
    (entry & 0xFF) << 16
}

async fn read(
    flash: &mut Flash<'_>,
    at: u32,
    buf: &mut [u8; ENTRY],
    step: &'static str,
) -> Result<(), Outcome> {
    flash
        .read(at, buf)
        .await
        .map_err(|e| Outcome::Failed(step, e))
}

/// The whole mark, see the module doc.
async fn mark(mut flash: Flash<'_>) -> Outcome {
    #[cfg(feature = "test-hooks")]
    let started = Instant::now();
    let outcome = match try_mark(&mut flash).await {
        Ok(outcome) | Err(outcome) => outcome,
    };
    // Test images: how long a user Off arriving now waits for the mark (task 7.2).
    #[cfg(feature = "test-hooks")]
    info!(
        "image: the mark held the config task {} us",
        started.elapsed().as_micros()
    );
    outcome
}

async fn try_mark(flash: &mut Flash<'_>) -> Result<Outcome, Outcome> {
    let mut raw = [0u8; ENTRY];
    // The partition table, one entry at a time, to the end marker.
    let mut scan = OtaScan::new();
    for i in 0..(PARTITION_TABLE_LEN / ENTRY) as u32 {
        read(
            flash,
            PARTITION_TABLE_OFFSET + i * ENTRY as u32,
            &mut raw,
            "table read",
        )
        .await?;
        if !scan.add(&raw) {
            break;
        }
    }
    let layout = match scan.layout() {
        Ok(layout) => layout,
        Err(OtaLayoutError::NotOta) => return Ok(Outcome::NoOtaSlot),
        Err(OtaLayoutError::Unusable { .. }) => {
            return Ok(Outcome::Unusable("the otadata partition is unusable"));
        }
    };
    // The two entries; the active one is what the bootloader boots by.
    let mut entries = [[0u8; ENTRY]; 2];
    for (sector, entry) in entries.iter_mut().enumerate() {
        read(flash, layout.entry_offset(sector), entry, "otadata read").await?;
    }
    let Some((sector, active)) = active_entry([parse_entry(&entries[0]), parse_entry(&entries[1])])
    else {
        return Ok(Outcome::NoOtaSlot);
    };
    let Some(selected) = layout.slot_offset(active.seq) else {
        return Ok(Outcome::Unusable("the selected slot has no partition"));
    };
    let booted = booted_offset();
    if booted != selected {
        return Ok(Outcome::NotTheRunningSlot { selected, booted });
    }
    let Some(new) = confirmed(&entries[sector]) else {
        return Ok(Outcome::Settled(active.state));
    };
    // The one erase and the write: the sector holds the entry alone (as ESP-IDF writes it).
    let at = layout.entry_offset(sector);
    let _rewrite = Rewrite::begin();
    flash
        .erase(at, at + SECTOR)
        .await
        .map_err(|e| Outcome::Failed("otadata erase", e))?;
    #[cfg(feature = "test-hooks")]
    crate::hooks::after_otadata_erase().await;
    let mut written = flash.write(at, &new).await;
    if written.is_err() {
        // The sector is blank until this succeeds: do not leave it.
        written = flash.write(at, &new).await;
    }
    written.map_err(|e| Outcome::Failed("otadata write", e))?;
    read(flash, at, &mut raw, "otadata read-back").await?;
    match parse_entry(&raw) {
        Some(e) if e.seq == active.seq && e.state == ImageState::Valid => {
            Ok(Outcome::Marked(active.state))
        }
        _ => Ok(Outcome::NotConfirmed),
    }
}
