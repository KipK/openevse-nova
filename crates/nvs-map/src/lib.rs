//! Nova's configuration records in the `nvs` partition (change `m1-firmware-integration`,
//! design D7, D8; spec `config-storage`). Shared by the firmware, which runs it on its parked
//! flash, and the host tool `tools/nova-nvs`, which runs it on [`RamFlash`] to build partition
//! images, so both write the same format.
//!
//! - [`find_nvs`]: the `nvs` partition from the partition table at 0x8000, by subtype;
//!   [`FlashRegions`]: the partition kind of a sector, for the erase counters.
//! - [`find_history_sectors`], [`HistoryScan`], [`HistoryStore`]: the rows of the session history
//!   in two sectors of the data partition.
//! - [`find_certificate_sector`], [`CertificateArea`]: the broker certificate in one more sector.
//! - [`find_pack_area`], [`PackScan`], [`Packs`], [`Addition`]: the language packs, in as many
//!   places as the data partition holds.
//! - [`RecordMap`]: a `sequential-storage` map of record envelopes (m1-config D2) with the
//!   read-only latch of design D7.
//! - [`OtaScan`], [`active_entry`], [`confirmed`]: the `otadata` entries and app slots, to confirm
//!   the running image (design D9); [`OutsideFlash`]: the flash outside the map's range, for it.
//! - [`BootScan`]: the first-boot rule (format upstream data, never Nova's map).
//! - [`RamFlash`]: an in-RAM NOR flash with the target's geometry.
//!
//! `no_std` with `alloc` (the map's read cache, [`CacheAdmit`]), no `unsafe`: it builds and is tested on the host (L1).
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

extern crate alloc;

mod app_image;
mod boot;
mod cache;
mod certificate;
mod history;
mod map;
mod ota_plan;
mod otadata;
mod packs;
mod partition;
mod ram;

pub use app_image::{
    AppDescriptor, ChipTarget, Parser as ImageParser, Refusal as ImageRefusal,
    Verified as VerifiedImage, CHIP_ESP32, CHIP_ESP32S3, NOVA_PROJECT,
};
pub use boot::{BootContent, BootScan};
pub use cache::{
    always, CacheAdmit, CacheClock, CLOCK_EVERY as CACHE_CLOCK_EVERY, HOT_LINES as CACHE_HOT_LINES,
    LINE as CACHE_LINE, MAX_LINES as CACHE_MAX_LINES, RETRY_READS as CACHE_RETRY_READS,
    SLOT_TABLE_BYTES as CACHE_SLOT_TABLE_BYTES, YIELD_MAX_READS as CACHE_YIELD_MAX_READS,
};
#[cfg(feature = "probe")]
pub use cache::{CacheProbe, Probe};
pub use certificate::{Certificate, CertificateArea, CERTIFICATE_SECTOR};
pub use history::{HistoryScan, HistoryStore};
pub use map::{map_code, MapError, OutsideFlash, OutsideFlashError, RecordMap, DATA_BUFFER_LEN};
pub use ota_plan::{
    switch_ops, Op, OpKind, OtaPlan, PlanError, CHUNK as OTA_CHUNK,
    OPS_PER_SECTOR as OTA_OPS_PER_SECTOR,
};
pub use ota_plan::{
    Action as OtaAction, Progress as OtaProgress, StepError as OtaStepError, Stepper as OtaStepper,
    RESTART_AFTER_SWITCH_MS,
};
pub use otadata::{
    active_entry, confirmed, parse_entry, seq_crc, switch_entry, EntryRewrite, ImageState,
    OtaEntry, OtaLayout, OtaLayoutError, OtaScan, OwnEntry, Standing, StateWrite, SwitchEntry,
    MAX_OTA_SLOTS, OTADATA_SIZE, OTA_ENTRY_LEN, STATE_OFFSET,
};
pub use packs::{
    Addition, Pack, PackArea, PackFailed, PackNext, PackOp, PackRef, PackScan, PackSource, Packs,
    Places as PackPlaces, PACK_PLACES_MAX, PACK_READ, PACK_WRITE,
};
#[cfg(feature = "test-util")]
pub use partition::find_scratch_sector;
pub use partition::{
    find_certificate_sector, find_history_sectors, find_nvs, find_pack_area, FlashRegions,
    HistoryArea, NvsLookupError, NvsPartition, PartitionKind, PARTITION_TABLE_LEN,
    PARTITION_TABLE_OFFSET,
};
pub use ram::{FlashStats, RamFlash, RamFlashError};
pub use sequential_storage::map::MapConfigError;

/// Word size of the target flash (esp-storage `FlashStorage`: read and write unit). The map's
/// layout depends on it, so [`RamFlash`] and the firmware's flash wrapper use this value.
pub const FLASH_WORD: usize = 4;
/// Erase unit of the target flash, one map page.
pub const FLASH_SECTOR: usize = 4096;
