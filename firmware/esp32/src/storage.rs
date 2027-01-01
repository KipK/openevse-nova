//! The configuration storage at boot (design D2 boot order, D7, D8; spec `config-storage`;
//! task 2.3): partition table at 0x8000 → `nvs` by subtype → the two sectors of the session history
//! (change `m4-session-history`, design D3: read, never erased here) → first-boot classification and
//! format → the record map on `ParkedFlash` → every record read → `ConfigManager::load` → the mark
//! of the broker certificate (change `m6-mqtt-tls`, design D2).
//!
//! Runs before core 1 starts, so the format and the reads need no hold (they use the raw
//! `FlashStorage`, or `ParkedFlash`'s read path, which holds core 1 only when it runs).
//!
//! Fail-safe rules: no usable `nvs`, a read error, a format that failed, a map that does not load
//! (corruption, design D7), or records of an earlier format only (`config::storage_not_converted`)
//! → the storage is read-only (no write or erase ever reaches the partition) and every record is
//! unreadable (m1-config D4: gate closed, recovery required, no claim). Only blank or upstream data
//! is formatted, and upstream data whose format a power cut stopped (`nvs_map::BootScan`); a blank
//! partition needs no erase.

use core::sync::atomic::{AtomicBool, Ordering};

use alloc::vec;
use alloc::vec::Vec;

use config::{
    ConfigManager, HISTORY_SECTORS, NVS_SECTOR_SIZE, Op, OpResult, RecordBytes, RecordKey,
    storage_not_converted,
};
use esp_hal::peripherals::FLASH;
use esp_storage::{FlashStorage, FlashStorageError};
use log::{info, warn};
use nvs_map::{
    BootContent, BootScan, CertificateArea, FlashRegions, HistoryScan, HistoryStore, MapError,
    NvsPartition, PARTITION_TABLE_LEN, PARTITION_TABLE_OFFSET, PackArea, RecordMap,
    find_certificate_sector, find_history_sectors, find_nvs, find_pack_area,
};

use crate::config_task;
use crate::flash::ParkedFlash;

pub type Records = RecordMap<ParkedFlash>;

/// The read-only refusal was logged (`perform`).
static READ_ONLY_LOGGED: AtomicBool = AtomicBool::new(false);
/// The storage fault of the collection guard (design D17), logged once.
static FAULT_LOGGED: AtomicBool = AtomicBool::new(false);
/// The map is absent or read-only until the next restart: the state warning
/// `storage_read_only` (design D17). Set by `boot` and `perform`, never cleared.
static READ_ONLY: AtomicBool = AtomicBool::new(false);

/// Whether the settings storage is read-only until the next restart (the state warning).
pub fn read_only() -> bool {
    READ_ONLY.load(Ordering::Relaxed)
}

/// What the `config` task takes over (the map) and what it builds from (the manager).
pub struct Storage {
    /// `None` without a usable `nvs` partition: every operation then fails.
    pub map: Option<Records>,
    /// The flash side of the session history; `None` without a map or a place for it.
    pub history: Option<HistoryStore>,
    /// The sector of the broker certificate; `None` without a map or a place for it, and then a
    /// certificate is refused.
    pub certificate: Option<CertificateArea>,
    /// The sectors of the language packs; `None` without a map or a place for them.
    pub packs: Option<PackArea>,
    /// Built in its static (`config_task::load`), not yet in its slot (`config_task::install`).
    pub config: &'static mut ConfigManager,
    /// The sequence of the `otadata` entry this image booted from (`None`: none selects it), for
    /// the hand-over note (`main`, design A33).
    pub own_seq: Option<u32>,
}

/// The factory MAC address of the unit, the station's.
pub fn base_mac() -> [u8; 6] {
    match esp_hal::efuse::base_mac_address().as_bytes() {
        &[a, b, c, d, e, f] => [a, b, c, d, e, f],
        _ => [0; 6],
    }
}

/// The last three bytes of the base MAC address, the `<id>` of `nova-<id>` (m1-config D4).
pub fn device_id() -> [u8; 3] {
    let [.., a, b, c] = base_mac();
    [a, b, c]
}

/// The boot sequence of the module doc. Call before core 1 starts.
pub async fn boot(flash: FLASH<'static>, device_id: [u8; 3]) -> Storage {
    let mut flash = FlashStorage::new(flash).multicore_auto_park();
    let mut scratch = Scratch::new();
    let mut records: Vec<(RecordKey, RecordBytes)> = Vec::new();
    let located = locate(&mut flash, scratch.sector());
    // Before anything else runs (core 1, the radio): the self-mark of a freshly switched image
    // (design D7 of m1-ota). The table is still in the scratch sector.
    #[cfg(feature = "fail-boot")]
    crate::fail_boot::before_self_mark();
    let own_seq =
        crate::validity::self_mark_at_boot(&mut flash, &scratch.sector()[..PARTITION_TABLE_LEN]);
    // Before `read_history` and `open`, which reuse the buffer that holds the partition table.
    let (certificate, packs) = u32::try_from(flash.capacity()).map_or((None, None), |size| {
        let table = &scratch.sector()[..PARTITION_TABLE_LEN];
        (
            find_certificate_sector(table, size),
            find_pack_area(table, size),
        )
    });
    let scan = read_history(&mut flash, scratch.sector());
    let mut map = match located {
        Some(part) => open(flash, part, scratch.sector(), &mut records).await,
        None => None,
    };
    drop(scratch);
    let config = match &map {
        Some(map) if !map.is_read_only() => {
            let stored: Vec<(RecordKey, &[u8])> =
                records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
            config_task::load(&stored, device_id)
        }
        // Present and empty: unreadable, not absent (absent would mean a fresh unit).
        _ => config_task::load(&RecordKey::ALL.map(|k| (k, &[][..])), device_id),
    };
    let history = match (scan, &map) {
        (Some(scan), Some(_)) => {
            let (store, rows) = scan.finish();
            config.restore_history(store.storage(), rows);
            Some(store)
        }
        _ => {
            warn!("history: no data partition or no nvs: sessions are kept until a restart only");
            None
        }
    };
    let certificate = match (certificate, &mut map) {
        (Some(area), Some(map)) => {
            config.restore_certificate(Some(certificate_marked(area, map)));
            Some(area)
        }
        _ => {
            warn!("certificate: no place for one");
            None
        }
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
    READ_ONLY.store(
        map.as_ref().is_none_or(|m| m.is_read_only()),
        Ordering::Relaxed,
    );
    Storage {
        packs: packs.filter(|_| map.is_some()),
        map,
        history,
        certificate,
        config,
        own_seq,
    }
}

/// Reads the two sectors of the session history. `buf` holds the partition table on entry, then each
/// sector. `None` without a place for them. A read error ends the read: the store then only erases,
/// in a factory reset.
#[inline(never)]
fn read_history(flash: &mut FlashStorage, buf: &mut [u8]) -> Option<HistoryScan> {
    let flash_size = u32::try_from(flash.capacity()).ok()?;
    let area = find_history_sectors(&buf[..PARTITION_TABLE_LEN], flash_size)?;
    let mut scan = HistoryScan::new(area);
    for sector in 0..HISTORY_SECTORS {
        if let Err(e) = flash.read_nor(area.sector_offset(sector), buf) {
            warn!("history: read failed ({e:?}): nothing is written before a factory reset");
            break;
        }
        scan.add(buf);
    }
    Some(scan)
}

/// Whether a broker certificate is stored. Not awaited in [`boot`], whose future is static memory: a
/// read of the flash never waits.
#[inline(never)]
fn certificate_marked(area: CertificateArea, map: &mut Records) -> bool {
    embassy_futures::block_on(area.marked(&mut map.outside()))
}

/// One `ConfigManager` operation: its result for `done`. Logs the run-time latch once,
/// when this operation is the one that found the corruption (design D7), and a refusal of the
/// read-only map once (the manager retries every second).
pub async fn perform(map: Option<&mut Records>, op: &Op) -> OpResult {
    let Some(map) = map else {
        return OpResult::unlatched(false);
    };
    let (result, error) = map.perform(op).await;
    if map.is_read_only() {
        READ_ONLY.store(true, Ordering::Relaxed);
    }
    // Design D17: stored or not, the map is now read-only.
    if map.storage_fault() && !FAULT_LOGGED.swap(true, Ordering::Relaxed) {
        warn!(
            "nvs: storage fault during {op:?}: a garbage collection lost or changed another record, or reads kept failing; read-only until reboot ({})",
            if result.ok {
                "this setting stored"
            } else {
                "this setting not saved"
            }
        );
    }
    match error {
        None => {}
        Some(MapError::ReadOnly) => {
            if !READ_ONLY_LOGGED.swap(true, Ordering::Relaxed) {
                warn!("nvs: read-only, {op:?} refused: settings not saved until reboot");
            }
        }
        Some(MapError::Corrupted) => {
            warn!(
                "nvs: storage corrupted during {op:?}: read-only until reboot, settings not saved"
            );
        }
        Some(e) => warn!("nvs: {op:?} failed: {e:?}"),
    }
    result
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
    map.set_cache_yield(CACHE_YIELD_BUDGET_US, cache_clock_us);
    #[cfg(feature = "test-hooks")]
    map.set_cache_probe(crate::hooks::cache_probe);
    if !sound {
        map.set_read_only();
    } else if let Err(e) = map.load(|key, bytes| records.push((key, bytes))).await {
        warn!(
            "nvs: storage corrupted ({e:?}): read-only until a USB erase, every record unreadable"
        );
    } else if storage_not_converted(records.iter().map(|(k, b)| (*k, b.as_slice()))) {
        warn!("nvs: records of an earlier format only: read-only, every record unreadable");
        map.set_read_only();
    }
    Some(map)
}

/// Free heap the map's read cache leaves (design D7, D14). Its first `CACHE_HOT_LINES` lines
/// (12 KiB) and its slot table, what a collecting store needs to read each page about once, leave
/// the HTTP floor plus `CACHE_HTTP_HEADROOM`, so the requests that arrive during the store still
/// get their buffers above the floor (an Off on a fresh connection must not be dropped for a
/// faster store). The other 16 lines, which take a collecting store from about 230 reads to 49,
/// leave 16 KiB above the floor. Below that each read goes to the flash, as before.
pub(crate) const CACHE_HOT_RESERVE: usize = crate::http::HEAP_FLOOR_BYTES + CACHE_HTTP_HEADROOM;
const CACHE_MORE_RESERVE: usize = crate::http::HEAP_FLOOR_BYTES + 16 * 1024;
/// Two plain requests on fresh connections during one store, each with its reply buffer. Plus
/// `ALLOC_SLACK` for the allocator's block headers. Not covered (D7 residual): three or more fresh
/// connections at once, and fragmentation (the admission compares the total free bytes of every
/// region, not the largest block).
const CACHE_HTTP_HEADROOM: usize =
    2 * (crate::http::HTTP_BUFFER + api::render::STATE_BUF) + ALLOC_SLACK;
const ALLOC_SLACK: usize = 512;
// The headroom also covers a WebSocket upgrade (the UI reopening its event stream) and then an Off,
// whose answer fits the small reply buffer, so it needs only its request buffer.
const _: () = assert!(
    CACHE_HTTP_HEADROOM
        >= crate::events::UPGRADE_PEAK_BYTES + crate::http::HTTP_BUFFER + ALLOC_SLACK
);
const CACHE_HOT_BYTES: usize = nvs_map::CACHE_HOT_LINES * nvs_map::CACHE_LINE;

/// How long the map runs between two yields of the `config` task (design D7): a collecting store
/// makes about 69,000 read calls, so the core-0 executor runs its other tasks (HTTP, Wi-Fi, the
/// watchdog feed) during the collection instead of after it. The budget runs from the `config`
/// task's last real resume (a yield, or a paced write or erase that pended), so a stretch without
/// an await is at most 10 ms plus the one flash call that ran in it without pending (a sector
/// erase, about 50 ms; nvs-map `cache` module doc); with a stuck clock, 4,096 reads at the latest
/// (about 40 ms cached, 200 ms uncached on the ESP32). By time,
/// not by read count: on silicon a yield lets the waiting HTTP requests run, a few ms each, so a
/// yield every 256 reads (269 per collecting store) cost 975 ms of a 2.1 s store at L3 under
/// HTTP polling. 10 ms keeps the lag far under the 100 ms core-0 lag bound of the L2 tests and
/// under the 47 ms the sector erase holds core 0 anyway.
const CACHE_YIELD_BUDGET_US: u32 = 10_000;

/// The map's yield clock (nvs-map `CacheClock`), in µs, wrapping.
fn cache_clock_us() -> u32 {
    // Truncated on purpose: the map only takes differences of less than a second.
    embassy_time::Instant::now().as_micros() as u32
}

/// The read cache's heap admission (nvs-map `CacheAdmit`): the cache holds heap only during a map
/// call, and frees it before the call returns. Reads the allocator directly, so `heap::min_free`
/// stays the low-water mark of everything else (test images record the free heap the cache saw,
/// `/debug/stats` `flash.cache_heap_free_worst`).
fn cache_admit(held: usize, more: usize) -> bool {
    let free = esp_alloc::HEAP.free();
    #[cfg(feature = "test-hooks")]
    if !crate::hooks::cache_admit(free, held, more) {
        return false;
    }
    let reserve = if held + more <= CACHE_HOT_BYTES {
        CACHE_HOT_RESERVE
    } else {
        CACHE_MORE_RESERVE
    };
    free.saturating_sub(more) >= reserve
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
