//! The configuration storage at boot (design D2 boot order, D7, D8; spec `config-storage`;
//! task 2.3): partition table at 0x8000 → `nvs` by subtype → first-boot classification and
//! format → the record map on `ParkedFlash` → every record read → `ConfigManager::load`.
//!
//! Runs before core 1 starts, so the format and the reads need no parking (they use the raw
//! `FlashStorage`, or `ParkedFlash`'s read path, which parks only a running core 1).
//!
//! Fail-safe rules: no usable `nvs`, a read error, a format that failed, or a map that does not
//! load (corruption, design D7) → the storage is read-only (no write or erase ever reaches the
//! partition) and every record is unreadable (m1-config D4: gate closed, recovery required, no
//! claim). Only blank or upstream data is formatted; a blank partition needs no erase. A
//! format cut short by a power cut is finished at the next boot: a partition where no sector
//! holds data the record map reads (`nvs_map::holds_map_data`; erased, upstream or partly
//! erased sectors only) is formatted again, so it never latches. A sector of Nova's map in use
//! always holds map data, so Nova's records are never formatted.

use alloc::vec;
use alloc::vec::Vec;

use config::{
    ConfigManager, NVS_SECTOR_SIZE, NvsContent, Op, RecordBytes, RecordKey, classify_nvs,
};
use esp_hal::peripherals::FLASH;
use esp_storage::{FlashStorage, FlashStorageError};
use log::{info, warn};
use nvs_map::{
    MapError, NvsPartition, PARTITION_TABLE_LEN, PARTITION_TABLE_OFFSET, RecordMap, find_nvs,
    holds_map_data,
};

use crate::flash::ParkedFlash;

pub type Records = RecordMap<ParkedFlash>;

/// What the `config` task (task 2.4) takes over.
#[allow(dead_code)] // read by the config task, task 2.4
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
        "config: commissioned={} installer_max_ma={} pin={:?} storage={}",
        config.is_commissioned(),
        config.accepted_installer_max_ma(),
        config.pin_status(),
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
/// when this operation is the one that found the corruption (design D7).
#[allow(dead_code)] // called by the config task, task 2.4
pub async fn perform(map: Option<&mut Records>, op: &Op) -> bool {
    let Some(map) = map else {
        return false;
    };
    match map.perform(op).await {
        Ok(()) => true,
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

fn locate(flash: &mut FlashStorage, buf: &mut [u8]) -> Option<NvsPartition> {
    let table = &mut buf[..PARTITION_TABLE_LEN];
    let found = match flash.read_nor(PARTITION_TABLE_OFFSET, table) {
        Ok(()) => find_nvs(table),
        Err(e) => {
            warn!("nvs: partition table read failed ({e:?}): every record unreadable");
            return None;
        }
    };
    match found {
        Ok(part) => Some(part),
        Err(e) => {
            warn!("nvs: no usable nvs partition ({e:?}): every record unreadable");
            None
        }
    }
}

/// The partition's verdict, sector by sector (the fold of `classify_nvs` over all of them: any
/// "other" sector wins, then any upstream one), then the module doc's rule for "other": with
/// no sector holding map data it is formatted too (`Interrupted`).
fn classify(
    flash: &mut FlashStorage,
    part: NvsPartition,
    buf: &mut [u8],
) -> Result<Content, FlashStorageError> {
    let (mut verdict, mut other) = (NvsContent::Blank, false);
    for sector in 0..part.sectors() {
        flash.read_nor(part.offset + sector * NVS_SECTOR_SIZE as u32, buf)?;
        match classify_nvs([&*buf]) {
            NvsContent::Other if holds_map_data(buf) => return Ok(Content::Map),
            NvsContent::Other => other = true,
            NvsContent::Upstream => verdict = NvsContent::Upstream,
            NvsContent::Blank => {}
        }
    }
    Ok(match (other, verdict) {
        (true, _) => Content::Interrupted,
        (false, NvsContent::Upstream) => Content::Upstream,
        (false, _) => Content::Blank,
    })
}

/// What the boot does with the partition.
enum Content {
    /// Erased: open the map as is.
    Blank,
    /// The upstream firmware's NVS: format.
    Upstream,
    /// No sector the map reads, but not blank or upstream either (a format cut short): format.
    Interrupted,
    /// Nova's map, or damage: open it, never format it.
    Map,
}

async fn open(
    mut flash: FlashStorage<'static>,
    part: NvsPartition,
    buf: &mut [u8],
    records: &mut Vec<(RecordKey, RecordBytes)>,
) -> Option<Records> {
    let at = part.offset;
    let sound = match classify(&mut flash, part, buf) {
        Ok(found @ (Content::Upstream | Content::Interrupted)) => {
            if matches!(found, Content::Upstream) {
                info!("nvs: upstream ESP-IDF NVS at {at:#x}, formatting");
            } else {
                info!("nvs: no map data at {at:#x} (a format cut short?), formatting");
            }
            let erased = flash.erase(at, at + part.size);
            if let Err(e) = erased {
                warn!("nvs: format failed ({e:?})");
            }
            erased.is_ok()
        }
        Ok(Content::Blank) => {
            info!("nvs: blank at {at:#x}");
            true
        }
        Ok(Content::Map) => {
            info!("nvs: Nova map (or damage) at {at:#x}");
            true
        }
        Err(e) => {
            warn!("nvs: read failed ({e:?})");
            false
        }
    };
    // `find_nvs` returns aligned ranges of two sectors or more, which `new` accepts.
    let mut map = match RecordMap::new(ParkedFlash::new(flash), part.range()) {
        Ok(map) => map,
        Err(e) => {
            warn!("nvs: map refused the partition ({e:?}): every record unreadable");
            return None;
        }
    };
    if !sound {
        map.set_read_only();
    } else if let Err(e) = map.load(|key, bytes| records.push((key, bytes))).await {
        warn!(
            "nvs: storage corrupted ({e:?}): read-only until a USB erase, every record unreadable"
        );
    }
    Some(map)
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
