//! The configuration storage at boot (design D2 boot order, D7, D8; spec `config-storage`;
//! task 2.3): partition table at 0x8000 → `nvs` by subtype → first-boot classification and
//! format → the record map on `ParkedFlash` → every record read → `ConfigManager::load`.
//!
//! Runs before core 1 starts, so the format and the reads need no hold (they use the raw
//! `FlashStorage`, or `ParkedFlash`'s read path, which holds core 1 only when it runs).
//!
//! Fail-safe rules: no usable `nvs`, a read error, a format that failed, or a map that does not
//! load (corruption, design D7) → the storage is read-only (no write or erase ever reaches the
//! partition) and every record is unreadable (m1-config D4: gate closed, recovery required, no
//! claim). Only blank or upstream data is formatted, and upstream data whose format a power
//! cut stopped (`nvs_map::BootScan`); a blank partition needs no erase.

use core::sync::atomic::{AtomicBool, Ordering};

use alloc::vec;
use alloc::vec::Vec;

use config::{ConfigManager, NVS_SECTOR_SIZE, Op, RecordBytes, RecordKey};
use esp_hal::peripherals::FLASH;
use esp_storage::{FlashStorage, FlashStorageError};
use log::{info, warn};
use nvs_map::{
    BootContent, BootScan, FlashRegions, MapError, NvsPartition, PARTITION_TABLE_LEN,
    PARTITION_TABLE_OFFSET, RecordMap, find_nvs,
};

use crate::flash::ParkedFlash;

pub type Records = RecordMap<ParkedFlash>;

/// The read-only refusal was logged (`perform`).
static READ_ONLY_LOGGED: AtomicBool = AtomicBool::new(false);

/// What the `config` task takes over (the map) and what it builds from (the manager).
pub struct Storage {
    /// `None` without a usable `nvs` partition: every operation then fails.
    pub map: Option<Records>,
    pub config: ConfigManager,
}

/// The last three bytes of the base MAC address, the `<id>` of `nova-<id>` (m1-config D4).
pub fn device_id() -> [u8; 3] {
    match esp_hal::efuse::base_mac_address().as_bytes() {
        [.., a, b, c] => [*a, *b, *c],
        _ => [0; 3],
    }
}

/// The boot sequence of the module doc. Call before core 1 starts.
pub async fn boot(flash: FLASH<'static>, device_id: [u8; 3]) -> Storage {
    let mut flash = FlashStorage::new(flash).multicore_auto_park();
    let mut scratch = Scratch::new();
    let mut records: Vec<(RecordKey, RecordBytes)> = Vec::new();
    let map = match locate(&mut flash, scratch.sector()) {
        Some(part) => open(flash, part, scratch.sector(), &mut records).await,
        None => None,
    };
    drop(scratch);
    let config = match &map {
        Some(map) if !map.is_read_only() => {
            let stored: Vec<(RecordKey, &[u8])> =
                records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
            ConfigManager::load(&stored, device_id)
        }
        // Present and empty: unreadable, not absent (absent would mean a fresh unit).
        _ => ConfigManager::load(&RecordKey::ALL.map(|k| (k, &[][..])), device_id),
    };
    info!(
        "config: commissioned={} installer_max_ma={} pin={:?} mode={:?} storage={}",
        config.is_commissioned(),
        config.accepted_installer_max_ma(),
        config.pin_status(),
        config.boot_settings().mode,
        match &map {
            Some(map) if !map.is_read_only() => "writable",
            _ => "read-only",
        }
    );
    for key in RecordKey::ALL {
        info!("config: {:?} {:?}", key, config.boot_status(key));
    }
    Storage { map, config }
}

/// One `ConfigManager` operation: `true` is `done(ok = true)`. Logs the run-time latch once,
/// when this operation is the one that found the corruption (design D7), and a refusal of the
/// read-only map once (the manager retries every second).
pub async fn perform(map: Option<&mut Records>, op: &Op) -> bool {
    let Some(map) = map else {
        return false;
    };
    match map.perform(op).await {
        Ok(()) => true,
        Err(MapError::ReadOnly) => {
            if !READ_ONLY_LOGGED.swap(true, Ordering::Relaxed) {
                warn!("nvs: read-only, {op:?} refused: settings not saved until reboot");
            }
            false
        }
        Err(MapError::Corrupted) => {
            warn!(
                "nvs: storage corrupted during {op:?}: read-only until reboot, settings not saved"
            );
            false
        }
        Err(e) => {
            warn!("nvs: {op:?} failed: {e:?}");
            false
        }
    }
}

/// The `nvs` partition; also gives the erase counters the partition kind of every sector.
fn locate(flash: &mut FlashStorage, buf: &mut [u8]) -> Option<NvsPartition> {
    let table = &mut buf[..PARTITION_TABLE_LEN];
    if let Err(e) = flash.read_nor(PARTITION_TABLE_OFFSET, table) {
        warn!("nvs: partition table read failed ({e:?}): every record unreadable");
        return None;
    }
    crate::flash::set_regions(FlashRegions::from_table(table));
    match find_nvs(table) {
        Ok(part) => Some(part),
        Err(e) => {
            warn!("nvs: no usable nvs partition ({e:?}): every record unreadable");
            None
        }
    }
}

/// The partition's verdict, sector by sector in address order (`nvs_map::BootScan`).
fn classify(
    flash: &mut FlashStorage,
    part: NvsPartition,
    buf: &mut [u8],
) -> Result<BootContent, FlashStorageError> {
    let mut scan = BootScan::default();
    for sector in 0..part.sectors() {
        flash.read_nor(part.offset + sector * NVS_SECTOR_SIZE as u32, buf)?;
        scan.add(buf);
    }
    Ok(scan.content())
}

async fn open(
    mut flash: FlashStorage<'static>,
    part: NvsPartition,
    buf: &mut [u8],
    records: &mut Vec<(RecordKey, RecordBytes)>,
) -> Option<Records> {
    let at = part.offset;
    let sound = match classify(&mut flash, part, buf) {
        Ok(found @ (BootContent::Upstream | BootContent::FormatCut)) => {
            if found == BootContent::Upstream {
                info!("nvs: upstream ESP-IDF NVS at {at:#x}, formatting");
            } else {
                info!("nvs: an upstream format cut short at {at:#x}, formatting again");
            }
            let erased = flash.erase(at, at + part.size);
            for sector in part.range().step_by(NVS_SECTOR_SIZE) {
                crate::flash::count_erase(sector);
            }
            if let Err(e) = erased {
                warn!("nvs: format failed ({e:?})");
            }
            erased.is_ok()
        }
        Ok(BootContent::Blank) => {
            info!("nvs: blank at {at:#x}");
            true
        }
        Ok(BootContent::Map) => {
            info!("nvs: Nova map (or damage) at {at:#x}");
            true
        }
        Err(e) => {
            warn!("nvs: read failed ({e:?})");
            false
        }
    };
    // `new` refuses fewer than three sectors (the map needs them, nvs-map `RecordMap`).
    let mut map = match RecordMap::new(ParkedFlash::new(flash), part.range()) {
        Ok(map) => map,
        Err(e) => {
            warn!("nvs: map refused the partition ({e:?}): every record unreadable");
            return None;
        }
    };
    map.set_cache_admit(cache_admit);
    map.set_cache_yield_every(CACHE_YIELD_READS);
    if !sound {
        map.set_read_only();
    } else if let Err(e) = map.load(|key, bytes| records.push((key, bytes))).await {
        warn!(
            "nvs: storage corrupted ({e:?}): read-only until a USB erase, every record unreadable"
        );
    }
    Some(map)
}

/// Free heap the map's read cache leaves (design D7): the HTTP floor plus 16 KiB, so a store never
/// pushes the HTTP buffers or the radio's allocations under their floor. At rest (≈ 105 KB free on
/// the classic chip) the cache gets the whole 20 KiB map; under load it gets fewer lines, down to
/// none (each read then goes to the flash, as before).
const CACHE_HEAP_RESERVE: usize = crate::http::HEAP_FLOOR_BYTES + 16 * 1024;

/// Map read calls between two yields of the `config` task (design D7): a collecting store makes
/// about 60,000, nearly all answered from the cache in a few microseconds each, so the core-0
/// executor runs its other tasks (HTTP, Wi-Fi, the watchdog feed) every millisecond or so instead
/// of waiting for the whole collection.
const CACHE_YIELD_READS: u16 = 256;

/// The read cache's heap admission (nvs-map `CacheAdmit`): the cache holds heap only during a map
/// call, and frees it before the call returns.
fn cache_admit(_held: usize, more: usize) -> bool {
    crate::heap::free().saturating_sub(more) >= CACHE_HEAP_RESERVE
}

/// A word-aligned 4 KiB buffer on the heap for the boot reads, freed once they are done (no
/// 4 KiB copy on the main stack inside esp-storage, design D14).
struct Scratch(Vec<u8>);

impl Scratch {
    fn new() -> Self {
        Scratch(vec![0; NVS_SECTOR_SIZE + 3])
    }

    fn sector(&mut self) -> &mut [u8] {
        let skip = self.0.as_ptr().align_offset(4).min(3);
        &mut self.0[skip..skip + NVS_SECTOR_SIZE]
    }
}
