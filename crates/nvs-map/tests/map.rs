//! The record map and its read-only latch (change `m1-firmware-integration`, task 2.3, design
//! D7; spec `config-storage` "Foreign data is formatted, Nova data never is"). L1, on an
//! in-RAM flash with the target's geometry.
//!
//! Damage is made the way sequential-storage 8.0.2 lays out a page: a marker word at each end
//! (written = at least 4 zero bits), so "half erased" = start marker erased, end marker set.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{
    classify_nvs, encode, validate_installer_max, ConfigManager, NvsContent, Record, RecordKey,
    RecordStatus, NVS_SECTOR_SIZE,
};
use nvs_map::{holds_map_data, FlashStats, MapError, RamFlash, RecordMap};
use proptest::prelude::*;
use sequential_storage::cache::Cache;
use sequential_storage::map::{MapConfig, MapStorage};

const SECTORS: usize = 5;
const LEN: usize = SECTORS * NVS_SECTOR_SIZE;
/// sequential-storage 8.0.2 item header length, before the item data.
const HEADER: usize = 8;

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

/// What the boot read gives for `key`: `None` absent, `Some(vec![])` unreadable.
fn fetch(map: &mut Map, key: RecordKey) -> Option<Vec<u8>> {
    let mut seen = None;
    block_on(map.load(|k, b| {
        if k == key {
            seen = Some(b.to_vec());
        }
    }))
    .unwrap();
    seen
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
    // The empty buffer page after the partially open page reads as closed. sequential-storage
    // takes this for an interrupted migration and would erase the partially open page, the
    // only copy of the records; no power cut leaves it (those records are no copies of the
    // closed page), so the adapter's repairs do not apply.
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
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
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

/// Where the newest item holding `key` → `value` starts (its header), to damage it.
fn item_header(map: &mut Map, key: RecordKey, value: &[u8]) -> usize {
    let mut item = vec![key as u8];
    item.extend_from_slice(value);
    let data = map
        .flash()
        .bytes()
        .windows(item.len())
        .rposition(|w| w == item.as_slice())
        .unwrap();
    data - HEADER
}

/// The check: a damaged item followed by an intact one cannot be a torn write (the crate
/// writes items in address order), so it is corruption, latched before anything is written.
#[test]
fn a_damaged_item_before_an_intact_one_latches_before_any_write() {
    let mut map = commissioned();
    let at = item_header(&mut map, RecordKey::Installer, &[0x22; 40]);
    map.flash().bytes_mut()[at + HEADER + 20] = 0x00;
    let damaged = bytes(&mut map);
    let before = stats(&mut map);

    assert_eq!(
        store(&mut map, RecordKey::User, &[0x10; 30]),
        Err(MapError::Corrupted)
    );
    assert!(map.is_read_only());
    let after = stats(&mut map);
    assert_eq!((after.writes, after.erases), (before.writes, before.erases));
    assert_eq!(bytes(&mut map), damaged);
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
}

/// The check: on a closed page every item must be intact, the newest one included. The crate
/// alone would show the previous installer record, or none.
#[test]
fn a_damaged_item_on_a_closed_page_latches_at_boot() {
    let mut map = commissioned();
    for i in 0..8u8 {
        store(&mut map, RecordKey::User, &[i; 512]).unwrap();
    }
    let page0_end = &map.flash().bytes()[NVS_SECTOR_SIZE - 4..NVS_SECTOR_SIZE];
    assert_ne!(page0_end, [0xFF; 4], "page 0 is closed");
    let at = item_header(&mut map, RecordKey::Installer, &[0x22; 40]);
    assert!(at < NVS_SECTOR_SIZE, "the installer item is on page 0");
    map.flash().bytes_mut()[at + HEADER + 39] ^= 0x01;
    let damaged = bytes(&mut map);

    let mut seen = 0;
    assert_eq!(
        block_on(map.load(|_, _| seen += 1)),
        Err(MapError::Corrupted)
    );
    assert_eq!(seen, 0);
    assert_eq!(stats(&mut map).erases, 0);
    assert_eq!(bytes(&mut map), damaged);
}

/// The check: an open page holds erased bytes only.
#[test]
fn an_open_page_that_is_not_blank_latches_at_boot() {
    let mut map = commissioned();
    map.flash().bytes_mut()[3 * NVS_SECTOR_SIZE + 100] = 0x7F;
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
    assert!(map.is_read_only());
}

/// A torn newest item (a power cut in the middle of its store, or bit rot of the newest
/// acknowledged one: the two look the same) makes its key unreadable, never its previous
/// version; the map stays writable and the next store of the key reads back (design D7).
#[test]
fn a_torn_newest_item_reads_as_unreadable() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    let at = item_header(&mut map, RecordKey::User, &[0x02; 40]);
    map.flash().bytes_mut()[at + HEADER + 20..at + HEADER + 44].fill(0xFF);
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).unwrap();
    assert_eq!(seen, [(RecordKey::User, vec![])]);
    store(&mut map, RecordKey::User, &[0x03; 40]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x03; 40]));
    assert!(!map.is_read_only());
}

/// The next store first marks the torn item erased (its CRC word set to 0, as the crate's own
/// `erase_data`), so the items after it do not follow damage: later stores and the next boot
/// see a sound map. (Before this, the second store after a torn item latched.)
#[test]
fn a_torn_item_is_marked_erased_before_the_next_store() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    let at = item_header(&mut map, RecordKey::User, &[0x02; 40]);
    map.flash().bytes_mut()[at + HEADER + 20..at + HEADER + 44].fill(0xFF);
    let header = map.flash().bytes()[at..at + HEADER].to_vec();
    let writes = stats(&mut map).writes;

    store(&mut map, RecordKey::User, &[0x03; 40]).unwrap();
    let now = &map.flash().bytes()[at..at + HEADER];
    assert_eq!(now[..4], [0; 4], "the CRC word is 0: an erased item");
    assert_eq!(now[4..], header[4..], "the length is kept");
    // One neutralizing write (one word); the user poison: header, one data word; then the
    // crate's item: header, the aligned 40 of its 41 data bytes (key + value), the last
    // partial word.
    assert_eq!(stats(&mut map).writes, writes + 1 + 2 + 3);

    store(&mut map, RecordKey::User, &[0x04; 40]).unwrap();
    let mut map = map_on(bytes(&mut map));
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).unwrap();
    assert_eq!(seen, [(RecordKey::User, vec![0x04; 40])]);
    store(&mut map, RecordKey::User, &[0x05; 40]).unwrap();
    assert!(!map.is_read_only());
}

/// The check: a power cut tears one item only. Two damaged items at the tail of the partially
/// open page cannot be a power cut: latched before anything is written.
#[test]
fn two_damaged_items_at_the_tail_latch_before_any_write() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    store(&mut map, RecordKey::System, &[0x03; 40]).unwrap();
    for (key, value) in [
        (RecordKey::User, [0x02; 40]),
        (RecordKey::System, [0x03; 40]),
    ] {
        let at = item_header(&mut map, key, &value);
        map.flash().bytes_mut()[at + HEADER + 30] = 0x00;
    }
    let damaged = bytes(&mut map);
    let writes = stats(&mut map).writes;
    assert_eq!(
        store(&mut map, RecordKey::User, &[0x10; 30]),
        Err(MapError::Corrupted)
    );
    assert_eq!(stats(&mut map).writes, writes);
    assert_eq!(bytes(&mut map), damaged);
    assert_eq!(
        block_on(map_on(damaged).load(|_, _| {})),
        Err(MapError::Corrupted)
    );
}

/// Every acknowledged store is read back: a flash that reports success without keeping the
/// bytes gives `ReadBack`, not latched, and the old record still reads.
#[test]
fn a_store_the_flash_did_not_keep_is_reported_and_not_latched() {
    let mut map = commissioned();
    map.flash().drop_writes = true;
    assert_eq!(
        store(&mut map, RecordKey::User, &[0x10; 30]),
        Err(MapError::ReadBack)
    );
    assert_eq!(
        block_on(map.erase(RecordKey::Installer)),
        Err(MapError::ReadBack)
    );
    assert!(!map.is_read_only());
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x11; 30]));
    assert_eq!(fetch(&mut map, RecordKey::Installer), Some(vec![0x22; 40]));

    map.flash().drop_writes = false;
    store(&mut map, RecordKey::User, &[0x10; 30]).unwrap();
    block_on(map.erase(RecordKey::Installer)).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x10; 30]));
    assert_eq!(fetch(&mut map, RecordKey::Installer), None);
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

/// How many bytes a store of `value` under `key` writes on a map holding `image`.
fn bytes_written(image: &[u8], key: RecordKey, value: &[u8]) -> usize {
    let mut map = map_on(image.to_vec());
    map.flash().cut_after = Some(usize::MAX);
    store(&mut map, key, value).unwrap();
    usize::MAX - map.flash().cut_after.unwrap()
}

/// The image a power cut leaves after the first `kept` bytes a store writes.
fn cut_store(image: &[u8], key: RecordKey, value: &[u8], kept: usize) -> Vec<u8> {
    let mut map = map_on(image.to_vec());
    map.flash().cut_after = Some(kept);
    assert!(store(&mut map, key, value).is_err(), "cut at {kept}");
    bytes(&mut map)
}

/// What a boot read: each record found, in load order (empty: unreadable).
type Seen = Vec<(RecordKey, Vec<u8>)>;

/// Boot on `image`: the map loads (never latches) and is returned with what it read.
fn boot(image: Vec<u8>, what: &str) -> (Map, Seen) {
    let mut map = map_on(image);
    let mut seen = Vec::new();
    assert_eq!(
        block_on(map.load(|key, b| seen.push((key, b.to_vec())))),
        Ok(()),
        "{what}"
    );
    (map, seen)
}

/// After a cut: further stores all succeed, and after a reboot every record reads as its last
/// acknowledged value and the map stays writable.
fn stores_then_reboot(mut map: Map, what: &str) {
    let len = 300;
    let later: [(RecordKey, Vec<u8>); 4] = [
        (RecordKey::User, vec![0x61; 17]),
        (RecordKey::System, vec![0x33; 20]),
        (RecordKey::Credentials, vec![0x45; len]),
        (RecordKey::User, vec![0x62; 5]),
    ];
    for (key, value) in &later {
        assert_eq!(store(&mut map, *key, value), Ok(()), "{what}");
    }
    let (mut map, seen) = boot(bytes(&mut map), what);
    assert_eq!(
        seen,
        [
            (RecordKey::User, vec![0x62; 5]),
            (RecordKey::Installer, vec![0x22; 40]),
            (RecordKey::System, vec![0x33; 20]),
            (RecordKey::Credentials, vec![0x45; len]),
        ],
        "{what}"
    );
    assert_eq!(
        store(&mut map, RecordKey::Provisioning, &[7; 9]),
        Ok(()),
        "{what}"
    );
    assert!(!map.is_read_only(), "{what}");
}

/// The user record a boot after a cut store reads: the old one, the new one or unreadable
/// (torn), never anything else; the other records unchanged.
fn old_or_new(seen: &[(RecordKey, Vec<u8>)], new: &[u8], what: &str) {
    let (key, user) = &seen[0];
    assert_eq!(*key, RecordKey::User, "{what}");
    assert!(
        user == &[0x11; 30] || user == new || user.is_empty(),
        "{what}"
    );
    assert_eq!(
        seen[1..],
        [
            (RecordKey::Installer, vec![0x22; 40]),
            (RecordKey::Credentials, vec![0x44; 70]),
        ],
        "{what}"
    );
}

/// The check: a cut in a header damages that header's words only. Damaged words reaching
/// past one header at the tail are not a power cut: latched at boot, nothing written.
#[test]
fn damage_longer_than_a_header_at_the_tail_latches() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    let at = item_header(&mut map, RecordKey::User, &[0x01; 40]);
    // The free spot after the item: header, then 41 data bytes rounded up to a word.
    let free = at + HEADER + 44;
    assert_eq!(map.flash().bytes()[free..free + 16], [0xFF; 16]);
    map.flash().bytes_mut()[free..free + 16].fill(0x12);
    let damaged = bytes(&mut map);
    let mut map = map_on(damaged.clone());
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
    assert_eq!(stats(&mut map).writes, 0);
    assert_eq!(bytes(&mut map), damaged);

    // A cut inside the first word of a header leaves this: not latched, neutralized.
    let mut torn = damaged;
    torn[free + 4..free + 16].fill(0xFF);
    let (mut map, _) = boot(torn, "one header");
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x03; 40]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x03; 40]));
}

/// Power cuts are a normal event (design D7): a cut at any byte of a store never latches,
/// neither at the next boot nor after further stores and another reboot, and every record
/// reads as its last acknowledged value. Every cut position, for lengths around the word size
/// and the largest record. (Without the neutralizing of the torn item, the second store after
/// a cut latched.)
#[test]
fn scenario_power_cut_during_a_store_then_more_stores_never_latch() {
    let base = bytes(&mut commissioned());
    for len in [1usize, 2, 3, 4, 5, 188, 511, 512] {
        let value = vec![0x5A; len];
        let total = bytes_written(&base, RecordKey::User, &value);
        for cut in 0..total {
            let what = format!("len {len} cut {cut}/{total}");
            let (map, seen) = boot(cut_store(&base, RecordKey::User, &value, cut), &what);
            old_or_new(&seen, &value, &what);
            stores_then_reboot(map, &what);
        }
    }
}

/// A cut while the next store neutralizes the torn item (its first write, at most a header) is
/// as safe: the same torn item, or an erased one, at every byte.
#[test]
fn a_power_cut_while_neutralizing_a_torn_item_never_latches() {
    let base = bytes(&mut commissioned());
    let next = [0x61u8; 17];
    for len in [1usize, 4, 5, 188, 512] {
        let value = vec![0x5A; len];
        let total = bytes_written(&base, RecordKey::User, &value);
        for cut in 0..total {
            let torn = cut_store(&base, RecordKey::User, &value, cut);
            let total2 = bytes_written(&torn, RecordKey::User, &next);
            for cut2 in 0..total2.min(HEADER + 4) {
                let what = format!("len {len} cut {cut}/{total} then {cut2}/{total2}");
                let image = cut_store(&torn, RecordKey::User, &next, cut2);
                let (map, seen) = boot(image, &what);
                if seen[0].1 != next {
                    old_or_new(&seen, &value, &what);
                }
                stores_then_reboot(map, &what);
            }
        }
    }
}

/// An erased (neutralized) item goes through page closing and garbage collection like any
/// other: thousands of stores later the newest records read and the map never latches.
#[test]
fn a_neutralized_item_goes_through_garbage_collection() {
    let base = bytes(&mut commissioned());
    let value = [0x5A; 100];
    let (mut map, _) = boot(cut_store(&base, RecordKey::User, &value, 60), "cut");
    let mut last: [Option<Vec<u8>>; 5] = Default::default();
    for i in 0..1500usize {
        let key = RecordKey::ALL[i % 5];
        let value = vec![(i % 251) as u8; 1 + (i * 37) % 512];
        store(&mut map, key, &value).unwrap();
        last[i % 5] = Some(value);
    }
    assert!(stats(&mut map).erases > 10, "pages were recycled");
    let (mut map, _) = boot(bytes(&mut map), "after");
    for (key, value) in RecordKey::ALL.into_iter().zip(&last) {
        assert_eq!(fetch(&mut map, key).as_ref(), value.as_ref());
    }
}

/// The open pages of `image` (markers not written) holding some programmed byte.
fn dirty_open_pages(image: &[u8]) -> Vec<usize> {
    let states: Vec<char> = page_states(image).chars().collect();
    image
        .chunks(NVS_SECTOR_SIZE)
        .enumerate()
        .filter(|(i, p)| states[*i] == 'O' && p.iter().any(|b| *b != 0xFF))
        .map(|(i, _)| i)
        .collect()
}

/// Page states as sequential-storage reads the markers: Open, Partially open, Closed, Half
/// erased; the first page again at the end (the pages are a ring).
fn page_states(image: &[u8]) -> String {
    let marked = |w: &[u8]| w.iter().map(|b| b.count_zeros()).sum::<u32>() >= 4;
    image
        .chunks(NVS_SECTOR_SIZE)
        .map(
            |p| match (marked(&p[..4]), marked(&p[NVS_SECTOR_SIZE - 4..])) {
                (false, false) => 'O',
                (true, false) => 'P',
                (true, true) => 'C',
                (false, true) => 'H',
            },
        )
        .cycle()
        .take(image.len() / NVS_SECTOR_SIZE + 1)
        .collect()
}

/// The image just before a store that runs a garbage collection with the installer record to
/// migrate (it sits on the page the collection empties), that store, and what the image reads.
fn before_gc() -> (Vec<u8>, RecordKey, Vec<u8>, Seen) {
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    for i in 0.. {
        let image = bytes(&mut map);
        let erases = stats(&mut map).erases;
        let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
        let value = vec![(i % 251) as u8; 1 + (i * 37) % 512];
        store(&mut map, key, &value).unwrap();
        if stats(&mut map).erases > erases {
            let (_, seen) = boot(image.clone(), "before");
            return (image, key, value, seen);
        }
    }
    unreachable!()
}

/// After a cut in a store of `key` → `value` on an image that read `before`: the other
/// records as before (the installer above all), `key` old, new or unreadable; then stores,
/// a reboot, every record as last acknowledged.
fn after_cut(
    map: Map,
    seen: &[(RecordKey, Vec<u8>)],
    before: &[(RecordKey, Vec<u8>)],
    key: RecordKey,
    value: &[u8],
    what: &str,
) {
    let old = before.iter().find(|(k, _)| *k == key).map(|e| e.1.clone());
    for (k, v) in seen {
        if *k == key {
            assert!(
                Some(v) == old.as_ref() || v == value || v.is_empty(),
                "{what}"
            );
        } else {
            assert!(before.contains(&(*k, v.clone())), "{what}: {k:?}");
        }
    }
    assert_eq!(
        seen.len(),
        before.len() + usize::from(old.is_none() && seen.iter().any(|e| e.0 == key)),
        "{what}"
    );
    let mut map = map;
    let mut last: Seen = before.to_vec();
    for (k, v) in [
        (key, vec![0x71; 33]),
        (RecordKey::Provisioning, vec![0x72; 300]),
        (RecordKey::User, vec![0x73; 7]),
    ] {
        assert_eq!(store(&mut map, k, &v), Ok(()), "{what}");
        last.retain(|e| e.0 != k);
        last.push((k, v));
    }
    let (mut map, mut seen) = boot(bytes(&mut map), what);
    seen.sort_by_key(|e| e.0 as u8);
    last.sort_by_key(|e| e.0 as u8);
    assert_eq!(seen, last, "{what}");
    assert!(!map.is_read_only(), "{what}");
    assert_eq!(
        store(&mut map, RecordKey::System, &[5; 5]),
        Ok(()),
        "{what}"
    );
}

/// Spec "power cut during garbage collection" (design D7): a cut at every byte a collecting
/// store writes or erases (the closing marker, the new page's marker, the copy of the
/// installer record, the erase of the emptied page, the new item) never latches and never
/// loses the installer record. Covers the interrupted migration and the half-erased page.
#[test]
fn scenario_power_cut_during_garbage_collection_never_latches() {
    let (image, key, value, before) = before_gc();
    assert!(before
        .iter()
        .any(|e| e == &(RecordKey::Installer, vec![0x22; 40])));
    let total = bytes_written(&image, key, &value);
    let (mut migrate, mut half) = (0, 0);
    for cut in 0..total {
        let what = format!("gc cut {cut}/{total}");
        let torn = cut_store(&image, key, &value, cut);
        let states = page_states(&torn);
        migrate += usize::from(states.contains("PC"));
        half += usize::from(states.contains('H'));
        let (map, seen) = boot(torn, &what);
        after_cut(map, &seen, &before, key, &value, &what);
    }
    assert!(
        migrate > 0 && half > 0,
        "both repairs exercised: {migrate} {half}"
    );
}

/// A cut at every byte of the repairs themselves: the store after an interrupted migration
/// (the crate erases the copies, copies again, erases the emptied page), and the boot that
/// finishes erasing a half-erased page.
#[test]
fn a_power_cut_during_a_repair_never_latches() {
    let (image, key, value, _) = before_gc();
    let total = bytes_written(&image, key, &value);
    let cuts: Vec<Vec<u8>> = (0..total)
        .map(|cut| cut_store(&image, key, &value, cut))
        .collect();
    let state = |want: &'static str| cuts.iter().filter(move |t| page_states(t).contains(want));
    // Mid-migration: every copy written, the source page not yet read as erased.
    let migrating = state("PC").next_back().unwrap().clone();
    let (_, seen) = boot(migrating.clone(), "migrating");
    let next = [0x74u8; 21];
    let total2 = bytes_written(&migrating, RecordKey::Credentials, &next);
    let mut open_dirty = 0;
    for cut in 0..total2 {
        let what = format!("repair cut {cut}/{total2}");
        let torn = cut_store(&migrating, RecordKey::Credentials, &next, cut);
        let dirty = dirty_open_pages(&torn);
        open_dirty += dirty.len();
        let (mut map, seen2) = boot(torn, &what);
        // Its leftover copies would come back as the page fills: the boot erases it.
        let image = bytes(&mut map);
        for page in dirty {
            let data = &image[page * NVS_SECTOR_SIZE..(page + 1) * NVS_SECTOR_SIZE];
            assert!(data.iter().all(|b| *b == 0xFF), "{what}: page {page}");
        }
        after_cut(map, &seen2, &seen, RecordKey::Credentials, &next, &what);
    }
    assert!(open_dirty > 0, "the erase of the copies was cut");

    let half = state("H").next().unwrap().clone();
    let (_, seen) = boot(half.clone(), "half");
    for cut in 0..NVS_SECTOR_SIZE {
        let what = format!("finish-erase cut {cut}");
        let mut map = map_on(half.clone());
        map.flash().cut_after = Some(cut);
        assert!(block_on(map.load(|_, _| {})).is_err(), "{what}");
        let (map, seen2) = boot(bytes(&mut map), &what);
        assert_eq!(seen2, seen, "{what}");
        // No store was in flight: nothing may change.
        after_cut(
            map,
            &seen2,
            &seen,
            RecordKey::User,
            &seen[0].1.clone(),
            &what,
        );
    }
}

/// A page marker word with 1 to 3 zero bits (a cut inside its write) reads as not written,
/// as the crate reads it: no latch, and the page is used normally later.
#[test]
fn a_partly_written_marker_reads_as_not_written() {
    for zero_bits in 1..=3u32 {
        let mut map = commissioned();
        let partial = 0xFFu8 << zero_bits;
        // The start marker of the open buffer page, the end marker of the partially open one.
        map.flash().bytes_mut()[NVS_SECTOR_SIZE] = partial;
        map.flash().bytes_mut()[NVS_SECTOR_SIZE - 4] = partial;
        let (mut map, seen) = boot(bytes(&mut map), "marker");
        assert_eq!(seen.len(), 3);
        for i in 0..12u8 {
            store(&mut map, RecordKey::User, &[i; 500]).unwrap();
        }
        assert_eq!(page_states(&bytes(&mut map))[..2], *"CP");
        let (_, seen) = boot(bytes(&mut map), "after");
        assert_eq!(seen[0], (RecordKey::User, vec![11; 500]));

        // Neither is a sector whose first word has so few zero bits map data (format rule).
        let mut sector = vec![0xFF; NVS_SECTOR_SIZE];
        sector[0] = partial;
        assert!(!holds_map_data(&sector), "{zero_bits} zero bits");
        sector[1] = 0xFE;
        assert_eq!(holds_map_data(&sector), zero_bits == 3);
    }
}

fn installer(ma: u32) -> Vec<u8> {
    encode(&Record::Installer(validate_installer_max(ma).unwrap()))
        .unwrap()
        .to_vec()
}

/// The installer maximum and record status a boot on `image` gives `ConfigManager`.
fn installer_at_boot(image: Vec<u8>) -> (u32, RecordStatus) {
    let (_, seen) = boot(image, "boot");
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    let config = ConfigManager::load(&stored, [1, 2, 3]);
    (
        config.accepted_installer_max_ma(),
        config.boot_status(RecordKey::Installer),
    )
}

type Damage = fn(&mut [u8]);

/// Spec (m1-config: no stored bytes raise the current): the installer maximum lowered from
/// 32 A to 16 A, then that newest item damaged (bit rot, or a cut store: they look the same)
/// in its data, its key byte included. Every boot reads the fail-safe 0 mA, never 32 A:
/// before the next store, after it, after garbage collection has recycled every page, until
/// the installer record is stored again.
#[test]
fn scenario_installer_max_lowered_then_damaged_never_reads_the_higher_value() {
    let damages: [(&str, Damage); 3] = [
        ("payload bit", |d| d[6] ^= 0x10),
        // A cleared bit can come back as charge loss: the key byte 2 reads 3 (System).
        ("key bit", |d| d[0] |= 0x01),
        ("torn tail", |d| d[4..].fill(0xFF)),
    ];
    for (what, damage) in damages {
        let mut map = blank();
        store(&mut map, RecordKey::Installer, &installer(32_000)).unwrap();
        store(&mut map, RecordKey::User, &[0x11; 30]).unwrap();
        let lowered = installer(16_000);
        store(&mut map, RecordKey::Installer, &lowered).unwrap();
        assert_eq!(installer_at_boot(bytes(&mut map)).0, 16_000);

        let at = item_header(&mut map, RecordKey::Installer, &lowered);
        let len = 1 + lowered.len();
        damage(&mut map.flash().bytes_mut()[at + HEADER..at + HEADER + len]);
        let fail_safe = (0, RecordStatus::Unreadable(config::DecodeError::TooShort));
        assert_eq!(
            installer_at_boot(bytes(&mut map)),
            fail_safe,
            "{what}: boot"
        );

        let (mut map, _) = boot(bytes(&mut map), what);
        store(&mut map, RecordKey::User, &[0x12; 30]).unwrap();
        assert_eq!(
            installer_at_boot(bytes(&mut map)),
            fail_safe,
            "{what}: next store"
        );

        for i in 0..1500usize {
            let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
            store(&mut map, key, &vec![(i % 251) as u8; 1 + (i * 37) % 512]).unwrap();
        }
        assert!(stats(&mut map).erases > 10, "pages were recycled");
        assert_eq!(
            installer_at_boot(bytes(&mut map)),
            fail_safe,
            "{what}: after gc"
        );

        store(&mut map, RecordKey::Installer, &installer(20_000)).unwrap();
        assert_eq!(
            installer_at_boot(bytes(&mut map)).0,
            20_000,
            "{what}: stored again"
        );
    }
}

/// Boot format rule (firmware `storage`): an upstream partition whose format (an erase in
/// address order) was cut anywhere has no sector the map reads, so the next boot formats it
/// again; every sector of a Nova map in use holds map data.
#[test]
fn an_interrupted_format_leaves_no_sector_with_map_data() {
    let mut page = vec![0xFF; NVS_SECTOR_SIZE];
    let header = [
        0xFE, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x84, 0x2D, 0xBA, 0xB9,
    ];
    page[..32].copy_from_slice(&header);
    page[64..96].fill(0x5A);
    let upstream: Vec<u8> = [page.clone(), page, vec![0xFF; 3 * NVS_SECTOR_SIZE]].concat();
    assert_eq!(
        classify_nvs(upstream.chunks(NVS_SECTOR_SIZE)),
        NvsContent::Upstream
    );
    for cut in 0..LEN {
        let mut image = upstream.clone();
        image[..cut].fill(0xFF);
        for sector in image.chunks(NVS_SECTOR_SIZE) {
            assert!(
                classify_nvs([sector]) != NvsContent::Other || !holds_map_data(sector),
                "cut {cut}"
            );
        }
    }
    let nova = bytes(&mut commissioned());
    assert!(holds_map_data(&nova[..NVS_SECTOR_SIZE]));
    assert!(!holds_map_data(&nova[NVS_SECTOR_SIZE..2 * NVS_SECTOR_SIZE]));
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

    /// A real NOR cut inside a header write leaves any subset of its zero bits programmed
    /// (not a byte prefix): the boot and later stores still never latch.
    #[test]
    fn a_header_cut_with_any_bits_programmed_never_latches(
        mask in prop::array::uniform8(any::<u8>()),
        len in prop::sample::select(vec![1usize, 5, 188, 512]),
    ) {
        let base = bytes(&mut commissioned());
        let value = vec![0x5A; len];
        let mut map = map_on(base.clone());
        store(&mut map, RecordKey::User, &value).unwrap();
        let after = bytes(&mut map);
        let at = (0..LEN).find(|&i| base[i] != after[i]).unwrap();
        let mut torn = base.clone();
        for (i, m) in mask.iter().enumerate() {
            torn[at + i] = after[at + i] | m;
        }
        let what = format!("len {len} mask {mask:02x?}");
        let (map, seen) = boot(torn, &what);
        old_or_new(&seen, &value, &what);
        stores_then_reboot(map, &what);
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
