//! Image validity (change `m1-firmware-integration`, design D9 "Image validity", task 6.3; change
//! `m1-ota`, design D7 "self-mark"): the running OTA slot is marked valid once the image has been
//! healthy for 30 s, and an image that an OTA switch just selected rolls itself back if it never
//! gets there, whatever the bootloader supports.
//!
//! **The scheme.** A switch writes the new `otadata` entry with state `Undefined` (`0xFFFFFFFF`),
//! which every bootloader boots. Very early in boot ([`self_mark_at_boot`], before core 1 and the
//! radio) the image writes `Invalid` (3) over that word, in place: a flash program only clears
//! bits, so no erase and the CRC (over the sequence alone) is unchanged. ESP-IDF's
//! `bootloader_common_ota_select_invalid` is `seq == 0xFFFFFFFF || state == 3 || state == 4`, with
//! or without `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`, so from then on the bootloader skips this
//! entry and boots the previous image: a panic, a watchdog reset or a power cut before the mark
//! returns to it (probed with the bundled bootloader, design D7). At 30 s the mark writes `Valid` (2)
//! over the `3`: one bit moves. No cut can leave a state that boots nothing (`nvs_map::otadata`,
//! L1 properties). `New` and `PendingVerify`, the states a rollback-capable bootloader or an
//! upstream `/update` with rollback leaves, cannot be changed in place; they keep the erase and
//! rewrite below, and the rollback is that bootloader's.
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
//! running slot is the cache MMU's first entry, as ESP-IDF and the library read it;
//! `OtaLayout::standing` finds the entry that selects it, the bootloader's or one this image
//! invalidated. Through `RecordMap::outside` (a flash that refuses the map's own sectors):
//!
//! - `Invalid` (or an `Undefined` whose invalidation was refused): one 4-byte `ParkedFlash::write`
//!   of `Valid`, no erase;
//! - `New` or `PendingVerify`: one `ParkedFlash::erase` of that entry's sector and one write of the
//!   32 bytes with the state `Valid`, the sequence, label and CRC as they were (**one erase of one
//!   4 KiB `otadata` sector**);
//! - `Valid`, or `Undefined` with no previous image: nothing.
//!
//! **Published OTA state** (change `m1-ota`, design D4, task 3.2): the first sample, whatever the
//! gate's verdict, makes one read-only scan (the table, the two entries, the running slot, the
//! flash capacity; retried a second apart, at most five times in all, while it fails) and
//! publishes it ([`crate::ota::publish`]): the upload route reads only that.
//! When the running image is already confirmed (`OtaLayout::image_confirmed`, design D7 "Gates":
//! `Valid`, `Undefined` with no previous image, no live entry; or a unit nothing can roll back, with
//! no OTA layout or running from no OTA slot, which takes no upload either: safety review 4.6 S3)
//! it also calls `ConfigManager::image_confirmed` and wakes the `config` task; otherwise the mark
//! does, and flips the published `confirmed` (a mark that finds the image needing no mark by the
//! same rule also calls it, for a boot whose five scans all failed). Until then the manager writes
//! only rollback-safe records (`config::formats`).
//!
//! At most one mark per boot. Each is a normal flash operation of design D7 (spacing, one core-1
//! turn, core 1 parked inside the critical section), so a user write that arrives meanwhile waits
//! for at most the three operations (about 0.6 s worst case).
//!
//! Power cut between the erase and the write (the rewrite path only): the selected entry is blank or
//! has a bad CRC, so the bootloader ignores it and boots by the other `otadata` sector if that holds a
//! valid entry, else the factory app, else `ota_0` (not necessarily the previous slot). The window is
//! the erase plus the write (about 60 to 120 ms), against the 11 ms of a single 4 KiB program.
//! Availability only. A write that fails after the erase is tried once more at once.
//!
//! Restart in that window (task 10.1, global safety review): [`OTADATA_REWRITE`] is set from just
//! before the erase through the read-back, and `restart_task` does not reset while it is set (it
//! checks it again after its log flush, with no `.await` before the reset; both tasks run on the
//! core-0 executor). So a restart lands before the erase or after the read-back, never between.
//! The in-place write needs no such guard: every cut of it is safe.
//!
//! One attempt per boot, success or not: a failing flash must not turn into an erase loop.
//! Reboot: everything here starts again from the stored state. An image that never marks itself (a
//! read-only map, an unreadable record, no network by 90 s) is, at its next restart, replaced by the
//! previous image: the rollback that a rollback-capable bootloader gives for the same reason.

use core::sync::atomic::{AtomicBool, Ordering};

use alloc::boxed::Box;

use api::validity::{Denied, Health, ImageValidity, Verdict, http_listening};
use config::{RecordKey, RecordStatus};
use embassy_time::{Duration, Instant};
use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};
use esp_storage::FlashStorage;
use log::{info, warn};
use nvs_map::{
    ImageState, OTA_ENTRY_LEN, OtaLayout, OtaLayoutError, OtaScan, OutsideFlash, OutsideFlashError,
    PARTITION_TABLE_LEN, PARTITION_TABLE_OFFSET, active_entry, confirmed, parse_entry,
};

use crate::config_task::{CONFIG_WAKE, with_config};
use crate::flash::{FlashError, ParkedFlash};
use crate::ota::{self, Published};
use crate::storage::Records;

/// Set by every HTTP task just before its first `accept` (a TCP socket listens from that call).
/// On a unit reached by its access point only, `ap_service::http_listening` decides instead.
pub static HTTP_LISTENING: AtomicBool = AtomicBool::new(false);

/// The selected `otadata` entry is being rewritten (from its erase through its read-back): the
/// restart waits (module doc). Written only by [`Rewrite`].
pub static OTADATA_REWRITE: AtomicBool = AtomicBool::new(false);

/// Holds [`OTADATA_REWRITE`] for its lifetime, so every exit of the mark (or of a firmware
/// switch, `crate::ota`) releases the restart.
pub(crate) struct Rewrite;

impl Rewrite {
    pub(crate) fn begin() -> Self {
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
    /// The entry awaited confirmation and reads back `Valid`; `erased` is the rewrite path.
    Marked { from: ImageState, erased: bool },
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
    /// Scans of the OTA state left: one at the first sample, retried a sample period apart
    /// while it fails (safety review of the glue, item 6), then none.
    scans_left: u8,
    next_scan: Instant,
}

/// Scans of the OTA state per boot, at most.
const SCAN_TRIES: u8 = 5;

impl Marker {
    pub const fn new() -> Self {
        Marker {
            gate: Some(ImageValidity::new()),
            next_sample: Instant::MIN,
            scans_left: SCAN_TRIES,
            next_scan: Instant::MIN,
        }
    }

    /// When the `config` task must wake to sample again; `None` once the question is closed.
    pub fn deadline(&self) -> Option<Instant> {
        self.gate.is_some().then_some(self.next_sample)
    }

    /// Sample once if a second has passed; mark or deny when the gate says so. The first call
    /// publishes the OTA state (module doc).
    pub async fn poll(&mut self, map: &mut Option<Records>) {
        if self.scans_left > 0 && Instant::now() >= self.next_scan {
            self.scans_left -= 1;
            self.next_scan = Instant::now() + SAMPLE_PERIOD;
            let done = match map.as_mut() {
                Some(map) => publish_ota_state(map).await,
                None => true,
            };
            if done {
                self.scans_left = 0;
            }
        }
        let now = Instant::now();
        let Some(gate) = self.gate.as_mut().filter(|_| now >= self.next_sample) else {
            return;
        };
        self.next_sample = now + SAMPLE_PERIOD;
        let health = Health {
            core1_turns: crate::shared::CORE1_ALIVE.load(Ordering::Acquire),
            http_listening: http_listening(
                crate::wifi::station_joined(),
                HTTP_LISTENING.load(Ordering::Acquire),
                crate::ap_service::http_listening(),
            ),
            network_up: crate::wifi::network_came_up(),
            records_readable: with_config(|c| {
                // The meter and the MQTT settings are optional: an unreadable one never blocks
                // the mark (m2-phases-energy-meter D4, A14; m2-mqtt-client D7).
                RecordKey::ALL
                    .iter()
                    .filter(|k| k.gates_image_mark())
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
                        Ok(call) => {
                            let (outcome, confirmed_at_boot) = Box::into_pin(call).await;
                            let marked = matches!(outcome, Outcome::Marked { .. });
                            report(outcome);
                            if marked {
                                ota::mark_confirmed();
                            }
                            // Also for an image that needed no mark, in case every scan of the
                            // OTA state failed: one confirmed as the mark read it
                            // (`Standing::confirmed`) or one nothing can roll back (no OTA
                            // layout, no OTA slot running: safety review 4.6 S3), whatever the
                            // outcome's name (`Settled`, `NoOtaSlot`, `Unusable`).
                            if marked || confirmed_at_boot {
                                image_confirmed();
                            }
                        }
                        Err(_) => warn!("image: no memory for the mark, not marked valid"),
                    }
                }
            }
        }
    }
}

/// The running image is confirmed: records of new formats may be written (`config::formats`),
/// at once (a config turn).
fn image_confirmed() {
    with_config(|c| c.image_confirmed());
    CONFIG_WAKE.signal(());
}

/// The scan of the module doc, published on the heap for good. `false` when it could not be
/// read or published (the `Marker` tries again, within its five scans); without a publication
/// every upload is refused 409 `ota_unavailable`.
async fn publish_ota_state(map: &mut Records) -> bool {
    let scanned = match crate::http::try_box_with(map.outside(), scan) {
        Ok(call) => Box::into_pin(call).await,
        Err(_) => {
            warn!("ota: no memory to read the OTA state, updates unavailable");
            return false;
        }
    };
    let published = match scanned {
        Ok(published) => published,
        Err(outcome) => {
            warn!("ota: the OTA state could not be read, updates unavailable");
            report(outcome);
            return false;
        }
    };
    let confirmed = published.state().confirmed;
    let Ok(published) = crate::http::try_box_with(published, |p| p) else {
        warn!("ota: no memory to publish the OTA state, updates unavailable");
        return false;
    };
    ota::publish(Box::leak(published));
    if confirmed {
        image_confirmed();
    }
    true
}

/// What the scan and the mark both read (module doc).
struct OtaView {
    layout: OtaLayout,
    entries: [[u8; ENTRY]; 2],
    /// Flash offset of the running image (`booted_offset`).
    booted: u32,
}

impl OtaView {
    /// The running image's `ota_N` index; `None` when it runs from no OTA slot.
    fn running(&self) -> Option<usize> {
        self.layout.slot_index_at(self.booted)
    }
}

/// The partition table one 32-byte entry at a time to its end marker, then the two `otadata`
/// entries. `Ok(Err(_))`: the table has no usable OTA layout.
async fn read_ota(flash: &mut Flash<'_>) -> Result<Result<OtaView, OtaLayoutError>, Outcome> {
    let mut raw = [0u8; ENTRY];
    let mut table = OtaScan::new();
    for i in 0..(PARTITION_TABLE_LEN / ENTRY) as u32 {
        let at = PARTITION_TABLE_OFFSET + i * ENTRY as u32;
        read(flash, at, &mut raw, "table read").await?;
        if !table.add(&raw) {
            break;
        }
    }
    let layout = match table.layout() {
        Ok(layout) => layout,
        Err(e) => return Ok(Err(e)),
    };
    let mut entries = [[0u8; ENTRY]; 2];
    for (sector, entry) in entries.iter_mut().enumerate() {
        read(flash, layout.entry_offset(sector), entry, "otadata read").await?;
    }
    Ok(Ok(OtaView {
        layout,
        entries,
        booted: booted_offset(),
    }))
}

/// The read-only scan behind the published OTA state (design D4 of `m1-ota`).
async fn scan(mut flash: Flash<'_>) -> Result<Published, Outcome> {
    let capacity = u32::try_from(flash.capacity()).unwrap_or(u32::MAX);
    let view = match read_ota(&mut flash).await? {
        Ok(view) => view,
        Err(e) => {
            info!("ota: not an OTA layout ({e:?}): updates unavailable");
            // Nothing can roll back a unit with no OTA layout: its image counts as confirmed for
            // the record formats (design D7 "Gates", safety review 4.6 S3). Not an unusable one.
            let confirmed = e == OtaLayoutError::NotOta;
            return Ok(Published::new(None, None, capacity, confirmed, false));
        }
    };
    let running = view.running();
    let confirmed = view.layout.image_confirmed(&view.entries, running);
    let failed = running.is_some_and(|r| view.layout.standing(&view.entries, r).last_update_failed);
    let published = Published::new(
        Some(view.layout),
        running.map(|_| view.booted),
        capacity,
        confirmed,
        failed,
    );
    // Plain numbers, no `Debug` of an `Option` or a tuple: those cost more code than the line is worth.
    let target = published.state().target.map_or(0, |t| t.offset);
    info!(
        "ota: {} OTA slots, running ota_{}, target at {target:#x}, otadata {}, image {}, flash {capacity} B",
        view.layout.slot_count(),
        running.map_or(-1, |r| r as i32),
        if view.entries.iter().flatten().all(|&b| b == 0xFF) {
            "blank"
        } else {
            "written"
        },
        if confirmed {
            "confirmed"
        } else {
            "not confirmed until the mark"
        },
    );
    Ok(published)
}

fn report(outcome: Outcome) {
    match outcome {
        Outcome::Marked { from, erased: true } => info!(
            "image: running slot marked valid after 30 s of healthy running (otadata {from:?} -> Valid, one sector erased)"
        ),
        Outcome::Marked {
            from,
            erased: false,
        } => info!(
            "image: running slot marked valid after 30 s of healthy running (otadata {from:?} -> Valid, written in place, no erase)"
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
pub(crate) fn booted_offset() -> u32 {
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

/// The whole mark, see the module doc. The flag is `Standing::confirmed` of the entries as this
/// call read them: the image needed no mark (it was confirmed at boot), whatever the outcome.
async fn mark(mut flash: Flash<'_>) -> (Outcome, bool) {
    #[cfg(feature = "test-hooks")]
    let started = Instant::now();
    let mut confirmed_at_boot = false;
    let outcome = match try_mark(&mut flash, &mut confirmed_at_boot).await {
        Ok(outcome) | Err(outcome) => outcome,
    };
    // Test images: how long a user Off arriving now waits for the mark (task 7.2).
    #[cfg(feature = "test-hooks")]
    info!(
        "image: the mark held the config task {} us",
        started.elapsed().as_micros()
    );
    (outcome, confirmed_at_boot)
}

async fn try_mark(flash: &mut Flash<'_>, confirmed_at_boot: &mut bool) -> Result<Outcome, Outcome> {
    let mut raw = [0u8; ENTRY];
    // A unit that cannot roll back needs no mark and counts as confirmed (safety review 4.6 S3).
    let view = match read_ota(flash).await? {
        Ok(view) => view,
        Err(OtaLayoutError::NotOta) => {
            *confirmed_at_boot = true;
            return Ok(Outcome::NoOtaSlot);
        }
        Err(OtaLayoutError::Unusable { .. }) => {
            return Ok(Outcome::Unusable("the otadata partition is unusable"));
        }
    };
    let Some(running) = view.running() else {
        *confirmed_at_boot = true;
        return Ok(Outcome::Unusable("the running image is in no OTA slot"));
    };
    let OtaView {
        layout,
        entries,
        booted,
    } = view;
    // The entry that selects the running slot (`standing`): the bootloader's active entry, or one
    // this image invalidated at boot, which the bootloader ignores.
    let standing = layout.standing(&entries, running);
    *confirmed_at_boot = standing.confirmed();
    if let Some(write) = standing.validate() {
        // `Invalid` -> `Valid` (or `Undefined` -> `Valid`): only bits are cleared, no erase. Torn or
        // failed, the word is still one the bootloader reads (module doc).
        let own = standing.own.map_or(ImageState::Undefined, |own| own.state);
        flash
            .write(write.at, &write.word)
            .await
            .map_err(|e| Outcome::Failed("otadata state write", e))?;
        read(
            flash,
            layout.entry_offset(write.sector),
            &mut raw,
            "otadata read-back",
        )
        .await?;
        return Ok(match parse_entry(&raw) {
            Some(e) if e.state == ImageState::Valid => Outcome::Marked {
                from: own,
                erased: false,
            },
            _ => Outcome::NotConfirmed,
        });
    }
    let Some(sector) = standing.needs_rewrite() else {
        return Ok(match standing.own {
            Some(own) => Outcome::Settled(own.state),
            None if standing.no_entry => Outcome::NoOtaSlot,
            None => {
                let selected = active_entry(entries.each_ref().map(parse_entry))
                    .and_then(|(_, e)| layout.slot_offset(e.seq))
                    .unwrap_or(0);
                Outcome::NotTheRunningSlot { selected, booted }
            }
        });
    };
    let active = parse_entry(&entries[sector]).ok_or(Outcome::NotConfirmed)?;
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
        Some(e) if e.seq == active.seq && e.state == ImageState::Valid => Ok(Outcome::Marked {
            from: active.state,
            erased: true,
        }),
        _ => Ok(Outcome::NotConfirmed),
    }
}

/// Early in boot, before core 1 and the radio start (called from `storage::boot` with the partition
/// table it just read): if the entry that selects the running slot is `Undefined` and a previous
/// image would boot without it, write `Invalid` over its state word (module doc). Also logs the
/// failed update an older image finds after the bootloader fell back. Blocking, on the raw
/// `FlashStorage` like the rest of the boot sequence: nothing else touches the flash yet. One
/// attempt; a failure leaves the entry `Undefined` (the image then boots as before, and the mark
/// finishes the job). Returns the sequence of the `otadata` entry that selects the running slot
/// (`None` when none does).
pub fn self_mark_at_boot(flash: &mut FlashStorage<'static>, table: &[u8]) -> Option<u32> {
    // Word-aligned buffers: esp-storage reads an unaligned buffer through a 4 KiB stack copy.
    #[repr(C, align(4))]
    struct Entry([u8; ENTRY]);
    #[repr(C, align(4))]
    struct Word([u8; 4]);
    let mut scan = OtaScan::new();
    for entry in table.as_chunks::<ENTRY>().0 {
        if !scan.add(entry) {
            break;
        }
    }
    let layout = scan.layout().ok()?;
    let mut words = [Entry([0; ENTRY]), Entry([0; ENTRY])];
    for (sector, entry) in words.iter_mut().enumerate() {
        if flash
            .read_nor(layout.entry_offset(sector), &mut entry.0)
            .is_err()
        {
            warn!("image: otadata unreadable at boot, nothing invalidated");
            return None;
        }
    }
    let entries = [words[0].0, words[1].0];
    let running = layout.slot_index_at(booted_offset())?;
    let standing = layout.standing(&entries, running);
    // The sequence of the entry this image booted from: the hand-over note names it (change
    // `m2-ota-not-while-charging`, design A33). The marks below write a state word or rewrite the
    // entry with the same sequence, never another one.
    let own_seq = standing.own.map(|o| o.seq);
    if standing.last_update_failed {
        warn!(
            "image: the last update failed: its otadata entry is invalid, this is the previous image"
        );
    }
    // The fallback must at least look like an image: the bootloader checks its header magic (0xE9).
    let mut bootable = |slot: usize| {
        let mut header = Word([0; 4]);
        layout
            .slot(slot)
            .is_some_and(|(at, _)| flash.read_nor(at, &mut header.0).is_ok() && header.0[0] == 0xE9)
    };
    if let Some(write) = standing.invalidate(&mut bootable) {
        let mut back = Word([0; 4]);
        let done = flash.write_nor(write.at, &Word(write.word).0).is_ok()
            && flash.read_nor(write.at, &mut back.0).is_ok()
            && back.0 == write.word;
        report_invalidation(done, "in place");
    } else if let Some(rewrite) = standing.invalidate_by_rewrite(&entries, &mut bootable) {
        // `New` left by a bootloader without rollback: one erase and one write (the mark is then in
        // place). A cut leaves the old entry or one the bootloader ignores (nvs_map::otadata).
        let at = rewrite.at;
        let new = Entry(rewrite.bytes);
        let mut back = Entry([0; ENTRY]);
        // A write that fails after the erase is tried once more (the sector is blank until one
        // succeeds); after a failed erase the sector's content is unknown, so no write at all.
        let written = flash.erase(at, at + SECTOR).is_ok()
            && (flash.write_nor(at, &new.0).is_ok() || flash.write_nor(at, &new.0).is_ok());
        let done = written && flash.read_nor(at, &mut back.0).is_ok() && back.0 == new.0;
        report_invalidation(done, "by rewriting the entry");
    }
    own_seq
}

fn report_invalidation(done: bool, how: &str) {
    if done {
        info!(
            "image: otadata entry invalidated {how} until the healthy mark (a crash or power cut before it boots the previous image)"
        );
    } else {
        warn!("image: otadata entry could not be invalidated, this image boots as before");
    }
}
