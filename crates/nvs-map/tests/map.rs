//! The record map and its read-only latch (change `m1-firmware-integration`, task 2.3, design
//! D7; spec `config-storage` "Foreign data is formatted, Nova data never is"). L1, on an
//! in-RAM flash with the target's geometry.
//!
//! Damage is made the way sequential-storage 8.0.2 lays out a page: a marker word at each end
//! (written = at least 4 zero bits), so "half erased" = start marker erased, end marker set.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{classify_nvs, NvsContent, RecordKey, NVS_SECTOR_SIZE};
use nvs_map::{FlashStats, MapError, RamFlash, RecordMap};
use proptest::prelude::*;
use sequential_storage::cache::Cache;
use sequential_storage::map::{MapConfig, MapStorage};

const SECTORS: usize = 5;
const LEN: usize = SECTORS * NVS_SECTOR_SIZE;

type Map = RecordMap<RamFlash<Vec<u8>>>;

/// `RamFlash` never pends, so one poll finishes any map call.
fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn map_on(bytes: Vec<u8>) -> Map {
    let len = u32::try_from(bytes.len()).unwrap();
    RecordMap::new(RamFlash::new(bytes), 0..len).unwrap()
}

fn blank() -> Map {
    map_on(vec![0xFF; LEN])
}

fn store(
    map: &mut Map,
    key: RecordKey,
    bytes: &[u8],
) -> Result<(), MapError<nvs_map::RamFlashError>> {
    block_on(map.store(key, bytes))
}

fn fetch(map: &mut Map, key: RecordKey) -> Option<Vec<u8>> {
    block_on(map.fetch(key)).unwrap().map(|b| b.to_vec())
}

fn bytes(map: &mut Map) -> Vec<u8> {
    map.flash().bytes().to_vec()
}

fn stats(map: &mut Map) -> FlashStats {
    map.flash().stats()
}

/// Installer, user and credentials records in a healthy map: page 0 partially open (newest
/// data), page 1 the open buffer page, pages 2..5 open.
fn commissioned() -> Map {
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x11; 30]).unwrap();
    store(&mut map, RecordKey::Credentials, &[0x44; 70]).unwrap();
    map
}

fn set_word(map: &mut Map, page: usize, at_end: bool, value: u8) {
    let start = page * NVS_SECTOR_SIZE + if at_end { NVS_SECTOR_SIZE - 4 } else { 0 };
    map.flash().bytes_mut()[start..start + 4].fill(value);
}

#[test]
fn records_round_trip_and_erase_reads_absent() {
    let mut map = commissioned();
    assert_eq!(fetch(&mut map, RecordKey::Installer), Some(vec![0x22; 40]));
    assert_eq!(fetch(&mut map, RecordKey::System), None);
    store(&mut map, RecordKey::User, &[0x12; 512]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x12; 512]));
    block_on(map.erase(RecordKey::User)).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), None);
    assert_eq!(
        fetch(&mut map, RecordKey::Credentials),
        Some(vec![0x44; 70])
    );

    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.len())))).unwrap();
    assert_eq!(
        seen,
        [(RecordKey::Installer, 40), (RecordKey::Credentials, 70)]
    );
    assert!(!map.is_read_only());
}

#[test]
fn records_that_are_empty_or_too_long_never_reach_the_flash() {
    let mut map = blank();
    for bad in [&[][..], &[0u8; 513][..]] {
        assert_eq!(
            store(&mut map, RecordKey::User, bad),
            Err(MapError::BadRecord)
        );
    }
    assert_eq!(stats(&mut map), FlashStats::default());
}

/// Spec "Corruption found at run time" (task 2.3 [L1]): the first store that finds the map
/// corrupted latches read-only, the second is refused without any flash call, and the bytes
/// stay as they were.
#[test]
fn scenario_corruption_found_at_run_time() {
    let mut map = commissioned();
    // The buffer page after the partially open page reads as closed: sequential-storage takes
    // this for an interrupted migration.
    set_word(&mut map, 1, false, 0);
    set_word(&mut map, 1, true, 0);
    let damaged = bytes(&mut map);

    let before = stats(&mut map);
    assert_eq!(
        store(&mut map, RecordKey::User, &[0x10; 30]),
        Err(MapError::Corrupted)
    );
    assert!(map.is_read_only());
    let after_first = stats(&mut map);
    assert_eq!(
        (after_first.writes, after_first.erases),
        (before.writes, before.erases)
    );
    assert_eq!(bytes(&mut map), damaged, "the first error wrote nothing");

    assert_eq!(
        store(&mut map, RecordKey::User, &[0x10; 30]),
        Err(MapError::ReadOnly)
    );
    assert_eq!(
        block_on(map.erase(RecordKey::Installer)),
        Err(MapError::ReadOnly)
    );
    assert_eq!(
        stats(&mut map),
        after_first,
        "no flash call at all after the latch"
    );
    assert_eq!(bytes(&mut map), damaged);
}

/// Why the guard exists: on the same bytes, sequential-storage alone "repairs" the map by
/// erasing the newest page and loses the installer record (design D7: claim reopened).
#[test]
fn the_crate_alone_would_erase_records_on_that_damage() {
    let mut map = commissioned();
    set_word(&mut map, 1, false, 0);
    set_word(&mut map, 1, true, 0);
    let mut raw = MapStorage::<u8, _, _>::new(
        RamFlash::new(bytes(&mut map)),
        MapConfig::new(0..LEN as u32),
        Cache::new_uncached(),
    );
    let mut buf = [0u8; 520];
    block_on(raw.store_item(&mut buf, &1u8, &&[0x10u8; 30][..])).unwrap();
    assert!(raw.flash().stats().erases > 0);
    let installer = block_on(raw.fetch_item::<&[u8]>(&mut buf, &2u8)).unwrap();
    assert_eq!(installer, None, "the installer record is gone");
}

/// A read never writes: when a lookup runs into a half-erased page, the crate's repair (an
/// erase) is refused, the map latches and the bytes are unchanged.
#[test]
fn a_read_that_triggers_the_repair_latches_without_writing() {
    let mut map = commissioned();
    set_word(&mut map, 0, false, 0xFF);
    set_word(&mut map, 0, true, 0);
    let damaged = bytes(&mut map);
    let before = stats(&mut map);
    assert_eq!(
        block_on(map.fetch(RecordKey::Installer)),
        Err(MapError::Corrupted)
    );
    assert!(map.is_read_only());
    let after = stats(&mut map);
    assert_eq!((after.writes, after.erases), (before.writes, before.erases));
    assert_eq!(bytes(&mut map), damaged);
}

/// Spec "Corrupted Nova storage" at the map level: a map that needs repair at boot does not
/// load, turns read-only, and nothing is written or erased.
#[test]
fn boot_on_a_half_erased_page_is_read_only_and_writes_nothing() {
    let mut map = commissioned();
    set_word(&mut map, 3, true, 0);
    let damaged = bytes(&mut map);
    let writes = stats(&mut map).writes;
    let mut seen = 0;
    assert_eq!(
        block_on(map.load(|_, _| seen += 1)),
        Err(MapError::Corrupted)
    );
    assert_eq!(seen, 0);
    assert!(map.is_read_only());
    assert_eq!(
        (stats(&mut map).writes, stats(&mut map).erases),
        (writes, 0)
    );
    assert_eq!(bytes(&mut map), damaged);
    assert_eq!(
        store(&mut map, RecordKey::User, &[1; 8]),
        Err(MapError::ReadOnly)
    );
}

#[test]
fn a_map_without_any_open_page_is_corrupted() {
    let mut map = commissioned();
    for page in 0..SECTORS {
        set_word(&mut map, page, false, 0);
        set_word(&mut map, page, true, 0);
    }
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
}

/// sequential-storage skips an item whose data fails its CRC without reporting it: the
/// previous version of the record becomes visible. Recorded here so a crate bump that changes
/// it is noticed (design D7 residual).
#[test]
fn a_damaged_newest_item_falls_back_to_the_previous_version() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    let flash = map.flash().bytes_mut();
    let at = flash
        .windows(41)
        .position(|w| w[0] == 1 && w[1..].iter().all(|&b| b == 2))
        .unwrap();
    flash[at + 20] = 0x00;
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x01; 40]));
    assert!(!map.is_read_only());
}

#[test]
fn a_flash_error_is_reported_and_not_latched() {
    let mut map = commissioned();
    map.flash().fail_writes = true;
    assert!(matches!(
        store(&mut map, RecordKey::User, &[0x10; 30]),
        Err(MapError::Flash(_))
    ));
    assert!(!map.is_read_only());
    map.flash().fail_writes = false;
    store(&mut map, RecordKey::User, &[0x10; 30]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x10; 30]));
}

/// Many writes cycle every page through garbage collection: the newest record of every key
/// survives and the map never reads as corrupted.
#[test]
fn garbage_collection_keeps_the_newest_records() {
    let mut map = blank();
    let mut last: [Option<Vec<u8>>; 5] = Default::default();
    for i in 0..3000usize {
        let key = RecordKey::ALL[i % 5];
        let len = 1 + (i * 37) % 512;
        let value = vec![(i % 251) as u8; len];
        store(&mut map, key, &value).unwrap();
        last[i % 5] = Some(value);
    }
    for (key, value) in RecordKey::ALL.into_iter().zip(&last) {
        assert_eq!(fetch(&mut map, key).as_ref(), value.as_ref());
    }
    assert!(stats(&mut map).erases > 20, "pages were recycled");
    assert!(!map.is_read_only());
}

fn sectors(map: &mut Map) -> Vec<Vec<u8>> {
    map.flash()
        .bytes()
        .chunks(NVS_SECTOR_SIZE)
        .map(<[u8]>::to_vec)
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Task 2.2/2.3: whatever Nova stores, no sector of its map passes for upstream ESP-IDF
    /// NVS, so the first-boot rule never formats Nova's own data.
    #[test]
    fn nova_map_sectors_never_classify_as_upstream(
        writes in prop::collection::vec((0usize..5, prop::collection::vec(any::<u8>(), 1..=512)), 1..120)
    ) {
        let mut map = blank();
        for (key, value) in &writes {
            store(&mut map, RecordKey::ALL[*key], value).unwrap();
        }
        let all = sectors(&mut map);
        for sector in &all {
            prop_assert_ne!(classify_nvs([sector.as_slice()]), NvsContent::Upstream);
        }
        prop_assert_eq!(classify_nvs(all.iter().map(Vec::as_slice)), NvsContent::Other);
    }

    /// Whatever the partition holds, the boot read never writes or erases it.
    #[test]
    fn boot_read_of_any_bytes_never_writes(
        seed in prop::collection::vec(any::<u8>(), 64),
        erased_pages in prop::collection::vec(any::<bool>(), SECTORS),
    ) {
        let mut flash = vec![0xFF; LEN];
        for (i, b) in flash.iter_mut().enumerate() {
            *b = seed[i % 64] ^ (i as u8).rotate_left(3);
        }
        for (page, erased) in erased_pages.iter().enumerate() {
            if *erased {
                flash[page * NVS_SECTOR_SIZE..(page + 1) * NVS_SECTOR_SIZE].fill(0xFF);
            }
        }
        let mut map = map_on(flash.clone());
        let res = block_on(map.load(|_, _| {}));
        prop_assert_eq!(res.is_err(), map.is_read_only());
        prop_assert_eq!((stats(&mut map).writes, stats(&mut map).erases), (0, 0));
        prop_assert_eq!(bytes(&mut map), flash);
    }
}
