//! The record map and its read-only latch (change `m1-firmware-integration`, task 2.3, design
//! D7; spec `config-storage` "Foreign data is formatted, Nova data never is"). L1, on an
//! in-RAM flash with the target's geometry.
//!
//! Damage is made the way sequential-storage 8.0.2 lays out a page: a marker word at each end
//! (written = at least 4 zero bits), so "half erased" = start marker erased, end marker set.
use core::cell::Cell;
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{
    classify_nvs, encode, max_record_len, storage_not_converted, validate_installer, Completion,
    ConfigManager, Credentials, NvsContent, OpResult, Pages, PinRecord, PinStatus, Record,
    RecordKey, RecordStatus, StageError, Step, MAX_RECORD_LEN, NVS_SECTOR_SIZE,
};
use evse_core::charger::{Mode, UserSettings};
use nvs_map::{
    map_code, BootContent, BootScan, CacheAdmit, FlashStats, MapError, RamFlash, RecordMap,
    CACHE_LINE, DATA_BUFFER_LEN, FLASH_WORD,
};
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
    let mut map = RecordMap::new(RamFlash::new(bytes), 0..len).unwrap();
    map.set_cache_admit(ADMIT.get());
    if MARKED.get() {
        map.keep_every_kind();
    }
    map
}

thread_local! {
    /// The read cache's admission for the maps of this test thread (default: the whole map).
    static ADMIT: Cell<CacheAdmit> = Cell::new(nvs_map::always);
    /// Whether the maps of this test thread run on a marked image (every kind kept,
    /// m2-mqtt-client D7). Default: not yet marked, as every map is at boot.
    static MARKED: Cell<bool> = const { Cell::new(false) };
}

/// Runs `test` with every map on a marked image (`RecordMap::keep_every_kind`): the tests of
/// the first recovery rule of the check (every record has an item off the source page), which
/// cannot fire before the mark while the MQTT kind has no item (module doc of `map`).
fn marked<T>(test: impl FnOnce() -> T) -> T {
    MARKED.set(true);
    let res = test();
    MARKED.set(false);
    res
}

fn no_cache(_held: usize, _more: usize) -> bool {
    false
}

fn cache_lines<const N: usize>(held: usize, more: usize) -> bool {
    more != CACHE_LINE || held + more <= N * CACHE_LINE
}

/// Runs `test` with no read cache, one line (every new line evicts), a partial cache and the
/// whole map (design D7, safety review of task 9.4: the outcome must not depend on the heap).
fn with_every_cache(test: impl Fn(&str)) {
    let admits: [(&str, CacheAdmit); 4] = [
        ("no cache", no_cache),
        ("1 line", cache_lines::<1>),
        ("12 lines", cache_lines::<12>),
        ("whole map", nvs_map::always),
    ];
    for (name, admit) in admits {
        ADMIT.set(admit);
        test(name);
    }
    ADMIT.set(nvs_map::always);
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

/// The largest user record.
const USER_MAX: usize = max_record_len(RecordKey::User);

/// The value of store number `i`, of `key`: its length varies up to the limit of the kind.
fn varied(key: RecordKey, i: usize) -> Vec<u8> {
    vec![(i % 251) as u8 + 1; 1 + (i * 37) % max_record_len(key)]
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
    store(&mut map, RecordKey::User, &[0x12; USER_MAX]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x12; USER_MAX]));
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
    for bad in [&[][..], &[1u8; USER_MAX + 1][..]] {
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
    // A damaged item followed by intact ones: no power cut leaves it (the crate writes in
    // address order), so it is corruption.
    let at = item_header(&mut map, RecordKey::Installer, &[0x22; 40]);
    map.flash().bytes_mut()[at + HEADER + 10] ^= 0x01;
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

/// Why the guard exists: on an empty buffer page that reads closed (no power cut leaves it),
/// sequential-storage alone "repairs" the map by erasing the newest page and loses the
/// installer record (design D7: claim reopened). The check instead erases that page, which
/// holds no record.
#[test]
fn the_crate_alone_would_erase_records_on_that_damage() {
    marked(the_crate_alone_would_erase_records_on_that_damage_marked);
}

fn the_crate_alone_would_erase_records_on_that_damage_marked() {
    let mut map = commissioned();
    set_word(&mut map, 1, false, 0);
    set_word(&mut map, 1, true, 0);
    let mut raw = MapStorage::<u8, _, _>::new(
        RamFlash::new(bytes(&mut map)),
        MapConfig::new(0..LEN as u32),
        Cache::new_uncached(),
    );
    let mut buf = [0u8; DATA_BUFFER_LEN];
    let user = map_code(RecordKey::User);
    block_on(raw.store_item(&mut buf, &user, &&[0x10u8; 30][..])).unwrap();
    assert!(raw.flash().stats().erases > 0);
    let installer = map_code(RecordKey::Installer);
    let installer = block_on(raw.fetch_item::<&[u8]>(&mut buf, &installer)).unwrap();
    assert_eq!(installer, None, "the installer record is gone");

    // The check erases that empty page, then stores; the installer record stays.
    store(&mut map, RecordKey::User, &[0x10; 30]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::Installer), Some(vec![0x22; 40]));
    assert!(!map.is_read_only());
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

/// The data of the item that stores `key` → `value`: the key code (the crate's key), the
/// framed value (the code again, zero pad bytes, the record, the trailer), one byte longer
/// than a multiple of the flash word.
fn item_data(key: RecordKey, value: &[u8]) -> Vec<u8> {
    let code = map_code(key);
    let pad = (2 + value.len()).next_multiple_of(FLASH_WORD) - 2 - value.len();
    [&[code, code][..], &vec![0; pad], value, &[0]].concat()
}

/// Where the newest item holding `key` → `value` starts (its header), to damage it.
fn item_header(map: &mut Map, key: RecordKey, value: &[u8]) -> usize {
    let item = item_data(key, value);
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
    for i in 1..9u8 {
        store(&mut map, RecordKey::System, &[i; MAX_RECORD_LEN]).unwrap();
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

/// A torn newest item (a store cut before its last byte: never acknowledged) reads as the
/// previous version, as the crate reads it; the map stays writable and the next store of the
/// key reads back (design D7).
#[test]
fn a_torn_newest_item_reads_as_its_previous_version() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    let at = item_header(&mut map, RecordKey::User, &[0x02; 40]);
    map.flash().bytes_mut()[at + HEADER + 20..at + HEADER + 48].fill(0xFF);
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).unwrap();
    assert_eq!(seen, [(RecordKey::User, vec![0x01; 40])]);
    store(&mut map, RecordKey::User, &[0x03; 40]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x03; 40]));
    assert!(!map.is_read_only());
}

/// The newest item damaged after it was written (its last byte programmed, its CRC failing:
/// bit rot) makes its key unreadable, never its previous version, and no other key, until
/// the key is stored again (design D7).
#[test]
fn a_damaged_newest_item_reads_as_unreadable() {
    let mut map = blank();
    store(&mut map, RecordKey::Credentials, &[0x44; 70]).unwrap();
    store(&mut map, RecordKey::User, &[0x01; 40]).unwrap();
    store(&mut map, RecordKey::User, &[0x02; 40]).unwrap();
    let at = item_header(&mut map, RecordKey::User, &[0x02; 40]);
    map.flash().bytes_mut()[at + HEADER + 20] ^= 0x04;
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).unwrap();
    let unreadable = [
        (RecordKey::User, vec![]),
        (RecordKey::Credentials, vec![0x44; 70]),
    ];
    assert_eq!(seen, unreadable);
    store(&mut map, RecordKey::System, &[0x03; 40]).unwrap();
    let (mut map, seen) = boot(bytes(&mut map), "after");
    assert_eq!(
        seen,
        [
            &unreadable[..1],
            &[(RecordKey::System, vec![0x03; 40])],
            &unreadable[1..]
        ]
        .concat()
    );
    store(&mut map, RecordKey::User, &[0x04; 40]).unwrap();
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x04; 40]));
    assert!(!map.is_read_only());
}

/// Up to 4 bits flipped in the two key bytes of the newest record, as many as turn a code into
/// another: the CRC tells whose it was, so it never reads as its older version, nor as absent when it
/// has none (the badges then, before the image mark: free access). Every other record reads as
/// before, or is unreadable too (the key bytes may name it). The next store, which erases that CRC,
/// changes nothing of it, one refused halfway included.
#[test]
fn flipped_key_bytes_never_read_as_the_older_version() {
    use RecordKey::{Credentials, Installer, Rfid, System, User};
    for (key, older) in [(User, true), (Installer, true), (Rfid, false)] {
        let mut map = commissioned();
        let mut before = vec![(Credentials, vec![0x44; 70])];
        before.extend([(Installer, vec![0x22; 40]), (User, vec![0x11; 30])]);
        before.retain(|(k, _)| *k != key);
        assert_eq!(fetch(&mut map, key).is_some(), older);
        store(&mut map, key, &[0x66; 30]).unwrap();
        let at = item_header(&mut map, key, &[0x66; 30]) + HEADER;
        let image = bytes(&mut map);
        for flips in (1..=u16::MAX).filter(|f| f.count_ones() <= 4) {
            let mut damaged = image.clone();
            let [f0, f1] = flips.to_le_bytes();
            damaged[at] ^= f0;
            damaged[at + 1] ^= f1;
            let what = format!("{key:?}, flips {flips:04x}");
            let (mut map, seen) = boot(damaged, &what);
            // The write after the one that erases the CRC is refused, then the store made again.
            map.flash().cut_after = Some(4);
            store(&mut map, System, &[0x33; 20]).expect_err(&what);
            map.flash().cut_after = None;
            store(&mut map, System, &[0x33; 20]).expect(&what);
            let (_, after) = boot(bytes(&mut map), &what);
            // Stored again, it is readable for good.
            store(&mut map, key, &[0x77; 30]).expect(&what);
            store(&mut map, System, &[0x34; 20]).expect(&what);
            assert_eq!(fetch(&mut map, key), Some(vec![0x77; 30]), "{what}");
            for seen in [seen, after] {
                assert!(seen.contains(&(key, vec![])), "{what}: {seen:02x?}");
                for (k, old) in &before {
                    let now = seen.iter().find(|(s, _)| s == k).expect(&what);
                    assert!(now.1.is_empty() || now.1 == *old, "{what}: {k:?}");
                }
            }
        }
    }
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
    map.flash().bytes_mut()[at + HEADER + 20..at + HEADER + 48].fill(0xFF);
    let header = map.flash().bytes()[at..at + HEADER].to_vec();
    let writes = stats(&mut map).writes;

    store(&mut map, RecordKey::User, &[0x03; 40]).unwrap();
    let now = &map.flash().bytes()[at..at + HEADER];
    assert_eq!(now[..4], [0; 4], "the CRC word is 0: an erased item");
    assert_eq!(now[4..], header[4..], "the length is kept");
    // One neutralizing write (one word), no poison (a cut store loses nothing); then the
    // crate's item: header, the aligned 44 of its 45 data bytes, the last word (the trailer).
    assert_eq!(stats(&mut map).writes, writes + 1 + 3);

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
/// bytes gives `ReadBack`, not latched, and the old record still reads; with every read cache.
#[test]
fn a_store_the_flash_did_not_keep_is_reported_and_not_latched() {
    with_every_cache(|_| a_store_the_flash_did_not_keep());
}

fn a_store_the_flash_did_not_keep() {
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
    with_every_cache(|_| a_flash_error());
}

fn a_flash_error() {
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
    let mut last: [Option<Vec<u8>>; RecordKey::ALL.len()] = Default::default();
    for i in 0..3000usize {
        let key = RecordKey::ALL[i % RecordKey::ALL.len()];
        let value = varied(key, i);
        store(&mut map, key, &value).unwrap();
        last[i % RecordKey::ALL.len()] = Some(value);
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
    let len = 120;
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

/// The user record a boot after a cut store reads: the old one or the new one, never
/// unreadable or anything else; the other records unchanged.
fn old_or_new(seen: &[(RecordKey, Vec<u8>)], new: &[u8], what: &str) {
    let (key, user) = &seen[0];
    assert_eq!(*key, RecordKey::User, "{what}");
    assert!(user == &[0x11; 30] || user == new, "{what}");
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
    // The free spot after the item: header, then 45 data bytes rounded up to a word.
    let free = at + HEADER + 48;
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
/// and the largest user record. (Without the neutralizing of the torn item, the second store after
/// a cut latched.)
#[test]
fn scenario_power_cut_during_a_store_then_more_stores_never_latch() {
    let base = bytes(&mut commissioned());
    for len in [1usize, 2, 3, 4, 5, 188, 381, 382, 383, USER_MAX] {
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
    for len in [1usize, 4, 5, 188, 382, USER_MAX] {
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
    let mut last: [Option<Vec<u8>>; RecordKey::ALL.len()] = Default::default();
    for i in 0..1500usize {
        let key = RecordKey::ALL[i % RecordKey::ALL.len()];
        let value = varied(key, i);
        store(&mut map, key, &value).unwrap();
        last[i % RecordKey::ALL.len()] = Some(value);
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
        let value = varied(key, i);
        store(&mut map, key, &value).unwrap();
        if stats(&mut map).erases > erases {
            let (_, seen) = boot(image.clone(), "before");
            return (image, key, value, seen);
        }
    }
    unreachable!()
}

/// After a cut in a store of `key` → `value` on an image that read `before`: the other
/// records as before (the installer above all), `key` old or new, never unreadable; then
/// stores, a reboot, every record as last acknowledged.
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
            assert!(Some(v) == old.as_ref() || v == value, "{what}");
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
        (RecordKey::Provisioning, vec![0x72; 120]),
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

fn calls(map: &mut Map) -> u32 {
    let s = stats(map);
    s.reads + s.writes + s.erases
}

/// Design D7 as built: the firmware's `ParkedFlash` refuses a call (`IoTimeout`, nothing
/// changed) when core 1 is not held in time. Each read, write and erase of a collecting store
/// refused in turn: the map never latches, the other records (the migrated installer one above
/// all) read as before and the stored key old or new, the next store on the same instance
/// succeeds, and a reboot reads it. With every read cache: a refused line fill is a refused read.
#[test]
fn a_refused_call_in_a_collecting_store_never_latches_or_loses_a_record() {
    with_every_cache(a_refused_call_in_a_collecting_store);
}

fn a_refused_call_in_a_collecting_store(cache: &str) {
    let (image, key, value, before) = before_gc();
    let old = before.iter().find(|e| e.0 == key).map(|e| e.1.clone());
    let (total, kinds) = {
        let mut map = map_on(image.clone());
        let (s0, c0) = (stats(&mut map), calls(&mut map));
        store(&mut map, key, &value).unwrap();
        let s1 = stats(&mut map);
        (
            calls(&mut map) - c0,
            (
                s1.reads - s0.reads,
                s1.writes - s0.writes,
                s1.erases - s0.erases,
            ),
        )
    };
    assert!(kinds.0 > 0 && kinds.1 > 0 && kinds.2 > 0, "{kinds:?}");
    println!("{cache}: {total} calls (reads, writes, erases {kinds:?}), each refused in turn");
    let mut failed = 0;
    for n in 0..total {
        let what = format!("{cache}: refused call {n}/{total}");
        let mut map = map_on(image.clone());
        let base = calls(&mut map);
        map.flash().fail_call = Some(base + n);
        let res = store(&mut map, key, &value);
        failed += usize::from(res.is_err());
        assert!(!map.is_read_only(), "{what}: {res:?}");
        map.flash().fail_call = None;

        let mut seen: Seen = Vec::new();
        assert_eq!(
            block_on(map.load(|k, b| seen.push((k, b.to_vec())))),
            Ok(()),
            "{what}"
        );
        for (k, v) in &seen {
            if *k == key {
                let new_ok = v == &value;
                assert!(
                    new_ok || (res.is_err() && Some(v) == old.as_ref()),
                    "{what}"
                );
            } else {
                assert!(before.contains(&(*k, v.clone())), "{what}: {k:?}");
            }
        }
        for (k, v) in before.iter().filter(|e| e.0 != key) {
            assert!(seen.contains(&(*k, v.clone())), "{what}: {k:?} lost");
        }

        assert_eq!(store(&mut map, key, &[0x5A; 21]), Ok(()), "{what}");
        assert_eq!(fetch(&mut map, key), Some(vec![0x5A; 21]), "{what}");
        let (map, seen) = boot(bytes(&mut map), &what);
        assert!(!map.is_read_only(), "{what}");
        assert!(seen.contains(&(key, vec![0x5A; 21])), "{what}");
        assert!(
            seen.contains(&(RecordKey::Installer, vec![0x22; 40])),
            "{what}"
        );
    }
    assert!(failed > 0, "some refusals failed the store");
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
    let migrating = migrating(&cuts);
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
        for i in 1..13u8 {
            store(&mut map, RecordKey::User, &[i; USER_MAX]).unwrap();
        }
        assert_eq!(page_states(&bytes(&mut map))[..2], *"CP");
        let (_, seen) = boot(bytes(&mut map), "after");
        assert_eq!(seen[0], (RecordKey::User, vec![12; USER_MAX]));

        // Neither is a sector whose first word has so few zero bits a map page (format rule).
        let mut sector = vec![0xFF; NVS_SECTOR_SIZE];
        sector[0] = partial;
        assert_eq!(boot_content(&sector), BootContent::FormatCut, "{zero_bits}");
        sector[1] = 0xFE;
        let expected = if zero_bits == 3 {
            BootContent::Map
        } else {
            BootContent::FormatCut
        };
        assert_eq!(boot_content(&sector), expected, "{zero_bits} + 1");
    }
}

fn installer(ma: u32) -> Vec<u8> {
    encode(&Record::Installer(validate_installer(ma, 1).unwrap()))
        .unwrap()
        .to_vec()
}

/// The user record of a unit in mode Off, nothing else set.
fn user_off() -> Vec<u8> {
    let off = UserSettings {
        mode: Mode::Off,
        permanent_ma: 16_000,
        temporary: None,
    };
    encode(&Record::User(off.into())).unwrap().to_vec()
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

/// Design m2-load-shedding D8, T5: a power cut at any byte of the first store of shedding settings
/// over a record without them, collecting or not, boots with the whole old record or the whole new one:
/// never "settings lost", never the new limits without the settings.
#[test]
fn a_power_cut_while_storing_shedding_settings_keeps_the_old_or_the_new_record() {
    let without = config::validate_installer(32_000, 3).unwrap();
    let limit = config::validate_shedding(&config::SheddingInput {
        enabled: true,
        power_limit_w: Some(9_000),
        current_limit_ma: None,
        refresh_delay_s: 60,
        fallback: "stop",
        rise_filter_s: 60,
    })
    .unwrap();
    // An unsaved decrease is stored with them.
    let with = config::validate_installer(16_000, 3)
        .unwrap()
        .with_shedding(limit);
    let old = encode(&Record::Installer(without)).unwrap();
    let new = encode(&Record::Installer(with)).unwrap();
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &old).unwrap();
    let plain = bytes(&mut map);
    let collecting = (0..1_000u32)
        .find_map(|i| {
            let image = bytes(&mut map);
            let mut probe = map_on(image.clone());
            store(&mut probe, RecordKey::Installer, &new).unwrap();
            let filler = vec![0x33; 1 + (i as usize * 37) % 200];
            store(&mut map, RecordKey::System, &filler).unwrap();
            (stats(&mut probe).erases > 0).then_some(image)
        })
        .expect("a store that collects");
    for (what, image) in [("plain", plain), ("collecting", collecting)] {
        let total = bytes_written(&image, RecordKey::Installer, &new);
        let mut seen_both = [false; 2];
        for cut in 0..total {
            let mut map = map_on(image.clone());
            map.flash().cut_after = Some(cut);
            assert!(store(&mut map, RecordKey::Installer, &new).is_err());
            let (_, seen) = boot(bytes(&mut map), what);
            let stored: Vec<(RecordKey, &[u8])> =
                seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
            let config = ConfigManager::load(&stored, [1, 2, 3]);
            let at_boot = (config.accepted_installer_max_ma(), config.shedding());
            let is_new = at_boot == (16_000, limit);
            assert!(
                is_new || at_boot == (32_000, evse_core::shedding::Settings::DISABLED),
                "{what}, cut {cut}/{total}: {at_boot:?}"
            );
            assert_eq!(config.installer_phases(), 3);
            seen_both[usize::from(is_new)] = true;
        }
        assert!(seen_both[0], "{what}: no cut kept the old record");
    }
}

type Damage = fn(&mut [u8]);

/// Spec (m1-config: no stored bytes raise the current): the installer maximum lowered from
/// 32 A to 16 A, then that newest item damaged after it was written (bit rot: its last byte
/// still programmed) in its data, its key bytes and its trailer included. Every boot reads
/// the fail-safe 0 mA, never 32 A: before the next store, after it, after garbage collection
/// has recycled every page, until the installer record is stored again.
#[test]
fn scenario_installer_max_lowered_then_damaged_never_reads_the_higher_value() {
    let damages: [(&str, Damage); 5] = [
        ("payload bit", |d| d[6] ^= 0x10),
        // Charge loss sets bits: the crate's key byte 0x05 reads 0x07.
        ("map key bit", |d| d[0] |= 0x02),
        ("value key bit", |d| d[1] |= 0x08),
        // The trailer alone damaged reads as written (unfinished, module doc of `map`).
        ("trailer and payload bits", |d| {
            *d.last_mut().unwrap() |= 0x01;
            d[6] ^= 0x10;
        }),
        ("bits everywhere but the trailer", |d| {
            let last = d.len() - 1;
            d[..last].fill(0xFF);
        }),
    ];
    for (what, damage) in damages {
        let mut map = blank();
        store(&mut map, RecordKey::Installer, &installer(32_000)).unwrap();
        store(&mut map, RecordKey::User, &[0x11; 30]).unwrap();
        let lowered = installer(16_000);
        store(&mut map, RecordKey::Installer, &lowered).unwrap();
        assert_eq!(installer_at_boot(bytes(&mut map)).0, 16_000);

        let at = item_header(&mut map, RecordKey::Installer, &lowered);
        let len = item_data(RecordKey::Installer, &lowered).len();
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
            store(&mut map, key, &varied(key, i)).unwrap();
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

/// The golden records of `config`: what `ConfigManager` reads as a
/// commissioned, claimed unit; the provisioning and energy records as plain bytes.
fn records() -> [(RecordKey, Vec<u8>); RecordKey::ALL.len()] {
    [
        (
            RecordKey::User,
            include_bytes!("../../config/tests/golden/user_80.bin").to_vec(),
        ),
        (
            RecordKey::Installer,
            include_bytes!("../../config/tests/golden/installer_80.bin").to_vec(),
        ),
        (
            RecordKey::System,
            include_bytes!("../../config/tests/golden/system_80.bin").to_vec(),
        ),
        (
            RecordKey::Credentials,
            include_bytes!("../../config/tests/golden/credentials_80.bin").to_vec(),
        ),
        (RecordKey::Provisioning, vec![0x50; 20]),
        (RecordKey::Energy, vec![0x60; 33]),
        // The largest MQTT record (550 B): the longest frame the map stores.
        (RecordKey::Mqtt, vec![0x70; 550]),
        (
            RecordKey::Vehicle,
            include_bytes!("../../config/tests/golden/vehicle_80.bin").to_vec(),
        ),
        (
            RecordKey::Rfid,
            include_bytes!("../../config/tests/golden/rfid_80.bin").to_vec(),
        ),
        (
            RecordKey::InputToken,
            include_bytes!("../../config/tests/golden/input_token_80.bin").to_vec(),
        ),
    ]
}

/// A map holding [`records`], each stored twice (an older version, then this one).
fn all_records() -> Map {
    let mut map = blank();
    for (key, value) in records() {
        store(&mut map, key, &[0x0F; 12]).unwrap();
        store(&mut map, key, &value).unwrap();
    }
    map
}

fn pin_status(seen: &[(RecordKey, Vec<u8>)]) -> PinStatus {
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, [1, 2, 3]).pin_status()
}

/// The image a power cut leaves after the first `kept` bytes an erase writes; `None` once
/// the erase completes.
fn cut_erase(image: &[u8], key: RecordKey, kept: usize) -> Option<Vec<u8>> {
    let mut map = map_on(image.to_vec());
    map.flash().cut_after = Some(kept);
    block_on(map.erase(key)).is_err().then(|| bytes(&mut map))
}

/// Spec "Power cut during a write" for every record (review of 2.3): a cut at every byte of a
/// store, of an erase (the tombstone), and of the factory reset's last erase (credentials,
/// the installer record already gone) never leaves a record unreadable, never "recovery
/// required": the record reads old or new (absent), the others unchanged, and later stores
/// and a reboot read every record as last acknowledged.
#[test]
fn scenario_power_cut_during_a_store_or_erase_of_any_record_never_makes_it_unreadable() {
    let base = bytes(&mut all_records());
    let (_, before) = boot(base.clone(), "base");
    assert_eq!(pin_status(&before), PinStatus::Claimed);
    for (key, old) in records() {
        // A valid record (no other system or credentials record is at hand: the same bytes
        // again, the cut then lands in a store of them).
        let new = match key {
            RecordKey::User => user_off(),
            RecordKey::Installer => installer(16_000),
            RecordKey::Provisioning => vec![0x51; 25],
            _ => old.clone(),
        };
        let total = bytes_written(&base, key, &new);
        let stores = (0..total).map(|cut| (cut, cut_store(&base, key, &new, cut), Some(&new)));
        let erases = (0..).map_while(|cut| cut_erase(&base, key, cut).map(|i| (cut, i, None)));
        for (cut, image, new) in stores.chain(erases) {
            let op = if new.is_some() { "store" } else { "erase" };
            let what = format!("{key:?} {op} cut {cut}");
            let (map, seen) = boot(image, &what);
            assert!(seen.iter().all(|(_, b)| !b.is_empty()), "{what}: {seen:?}");
            for (k, v) in &records() {
                let now = seen.iter().find(|e| e.0 == *k).map(|e| &e.1);
                if *k == key {
                    assert!(now == Some(v) || now == new, "{what}");
                } else {
                    assert_eq!(now, Some(v), "{what}");
                }
            }
            if key != RecordKey::Credentials || seen.iter().any(|e| e.0 == key) {
                assert_eq!(pin_status(&seen), PinStatus::Claimed, "{what}");
            }
            stores_then_reboot_all(map, &what);
        }
    }

    // The factory reset: installer, user and system already erased, then credentials.
    let mut map = all_records();
    for key in [RecordKey::Installer, RecordKey::User, RecordKey::System] {
        block_on(map.erase(key)).unwrap();
    }
    let reset = bytes(&mut map);
    for cut in 0.. {
        let Some(image) = cut_erase(&reset, RecordKey::Credentials, cut) else {
            break;
        };
        let what = format!("reset cut {cut}");
        let (_, seen) = boot(image, &what);
        assert!(seen.iter().all(|(_, b)| !b.is_empty()), "{what}");
        assert_ne!(pin_status(&seen), PinStatus::RecoveryRequired, "{what}");
    }
}

/// After a cut: stores of every record succeed, and a reboot reads them all.
fn stores_then_reboot_all(mut map: Map, what: &str) {
    let mut last = Vec::new();
    for (i, key) in RecordKey::ALL.into_iter().enumerate() {
        let value = vec![0x60 + i as u8; (3 + 50 * i).min(max_record_len(key))];
        assert_eq!(store(&mut map, key, &value), Ok(()), "{what}");
        last.push((key, value));
    }
    let (map, seen) = boot(bytes(&mut map), what);
    assert_eq!(seen, last, "{what}");
    assert!(!map.is_read_only(), "{what}");
}

/// Spec (m1-config "Lost credentials never reopen the claim", "no stored bytes raise the
/// current"): the newest item of a record damaged after it was written (its last byte
/// programmed) makes that record unreadable, never its previous version, and no other one:
/// damage in its data, in one of its two key bytes, in its trailer. Credentials then report
/// recovery required (rot is no power cut). It stays so after another store, until stored
/// again.
#[test]
fn a_damaged_newest_item_of_any_record_makes_only_that_record_unreadable() {
    let damages: [(&str, Damage); 6] = [
        ("data bit", |d| d[4] ^= 0x01),
        // A set bit in the low nibble makes a code that holds other codes' bits.
        ("map key bit set", |d| {
            d[0] |= !d[0] & 0x0F & (!d[0] & 0x0F).wrapping_neg()
        }),
        ("map key bit cleared", |d| d[0] &= d[0] - 1),
        ("value key bit set", |d| {
            d[1] |= !d[1] & 0x0F & (!d[1] & 0x0F).wrapping_neg()
        }),
        ("value key bit cleared", |d| d[1] &= d[1] - 1),
        // A trailer partly written with the CRC failing: the key bytes name the record.
        ("trailer and data bits", |d| {
            *d.last_mut().unwrap() |= 0x80;
            d[4] ^= 0x01;
        }),
    ];
    for (key, value) in records() {
        for (how, damage) in damages {
            let what = format!("{key:?} {how}");
            let mut map = all_records();
            let newest = [value.clone(), vec![0x33]].concat();
            store(&mut map, key, &newest).unwrap();
            let at = item_header(&mut map, key, &newest);
            let len = item_data(key, &newest).len();
            damage(&mut map.flash().bytes_mut()[at + HEADER..at + HEADER + len]);
            let expect = |seen: &Seen| {
                for (k, v) in records() {
                    let now = seen.iter().find(|e| e.0 == k).map(|e| e.1.clone());
                    if k == key {
                        assert_eq!(now, Some(vec![]), "{what}");
                    } else {
                        assert_eq!(now, Some(v), "{what}: {k:?}");
                    }
                }
            };
            let (mut map, seen) = boot(bytes(&mut map), &what);
            expect(&seen);
            if key == RecordKey::Credentials {
                assert_eq!(pin_status(&seen), PinStatus::RecoveryRequired, "{what}");
            }
            let other = if key == RecordKey::User {
                RecordKey::System
            } else {
                RecordKey::User
            };
            let other_value = records().into_iter().find(|e| e.0 == other).unwrap().1;
            store(&mut map, other, &other_value).unwrap();
            let (mut map, seen) = boot(bytes(&mut map), &what);
            expect(&seen);
            store(&mut map, key, &value).unwrap();
            let (_, seen) = boot(bytes(&mut map), &what);
            assert_eq!(seen, records(), "{what}");
        }
    }
}

/// Sector `p` of `image`.
fn sector(image: &[u8], p: usize) -> &[u8] {
    &image[p * NVS_SECTOR_SIZE..(p + 1) * NVS_SECTOR_SIZE]
}

/// Third safety review of 2.3: a garbage collection during the store that lowers the
/// installer maximum from 32 A to 16 A, whose erase of the source page did not take (the
/// flash reported success) or took in part (random bits). That store read back 16 A; every
/// boot after it reads 16 A, never the 32 A left on the source page, and stays writable. (The
/// check took the 16 A item for damage among copies and erased its page: 32 A came back.)
#[test]
fn a_source_erase_that_did_not_take_never_reads_an_older_value() {
    marked(a_source_erase_that_did_not_take_marked);
}

fn a_source_erase_that_did_not_take_marked() {
    let lowered = installer(16_000);
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &installer(32_000)).unwrap();
    let mut collections = 0;
    for i in 0..4000usize {
        let image = bytes(&mut map);
        let mut probe = map_on(image.clone());
        store(&mut probe, RecordKey::Installer, &lowered).unwrap();
        // Only the stores that collect lower the installer maximum; the others store User, an
        // item of the same size.
        let user = vec![(i % 200) as u8 + 1; lowered.len()];
        store(&mut map, RecordKey::User, &user).unwrap();
        if stats(&mut probe).erases == 0 {
            continue;
        }
        collections += 1;
        let after = bytes(&mut probe);
        let source = (0..SECTORS)
            .find(|p| {
                sector(&after, *p).iter().all(|b| *b == 0xFF)
                    && sector(&image, *p) != sector(&after, *p)
            })
            .unwrap();
        let mut skipped = after;
        skipped[source * NVS_SECTOR_SIZE..(source + 1) * NVS_SECTOR_SIZE]
            .copy_from_slice(sector(&image, source));
        let partly = erase_cut(&skipped, source, 4, i as u64);
        for (how, torn) in [("not taken", skipped), ("taken in part", partly)] {
            let what = format!("erase {how}, store {i}");
            assert_eq!(installer_at_boot(torn.clone()).0, 16_000, "{what}");
            let (mut map, _) = boot(torn, &what);
            store(&mut map, RecordKey::User, &[0x31; 30]).unwrap();
            assert_eq!(installer_at_boot(bytes(&mut map)).0, 16_000, "{what}: next");
            assert!(!map.is_read_only(), "{what}");
        }
        if collections == 3 {
            return;
        }
    }
    panic!("only {collections} collections");
}

/// The first image a power cut leaves once `op` on `image` has written the item with data
/// `item` whole (nothing after it), and where that data starts.
fn cut_after_item(image: &[u8], op: impl Fn(&mut Map), item: &[u8]) -> (Vec<u8>, usize) {
    for kept in 0..2 * NVS_SECTOR_SIZE {
        let mut map = map_on(image.to_vec());
        map.flash().cut_after = Some(kept);
        op(&mut map);
        let now = bytes(&mut map);
        if let Some(at) = now.windows(item.len()).rposition(|w| w == item) {
            if image[at..at + item.len()] != *item {
                return (now, at);
            }
        }
    }
    panic!("the item is never written");
}

/// A second valid record of each key, where one is at hand (no other system record: the same
/// bytes again).
fn new_records() -> [(RecordKey, Vec<u8>); RecordKey::ALL.len()] {
    let pin = PinRecord {
        alg: 1,
        iterations: 10_000,
        salt: [0x5A; 16],
        hash: [0xA5; 32],
    };
    let credentials = Record::Credentials(Credentials {
        installer_pin: pin,
        open_pages: Pages::DEFAULT,
    });
    [
        (RecordKey::User, user_off()),
        (RecordKey::Installer, installer(16_000)),
        (RecordKey::System, records()[2].1.clone()),
        (
            RecordKey::Credentials,
            encode(&credentials).unwrap().to_vec(),
        ),
        (RecordKey::Provisioning, vec![0x51; 25]),
        (RecordKey::Energy, vec![0x61; 33]),
        (RecordKey::Mqtt, vec![0x71; 550]),
        (RecordKey::Vehicle, vec![0x62; 70]),
        (RecordKey::Rfid, vec![0x93; 520]),
        (RecordKey::InputToken, vec![0xC3; 38]),
    ]
}

/// [`records`] with `key`'s record replaced by `record` (`None`: absent), in load order.
fn records_with(key: RecordKey, record: &Option<Vec<u8>>) -> Seen {
    records()
        .into_iter()
        .filter_map(|(k, v)| {
            if k == key {
                record.clone().map(|r| (k, r))
            } else {
                Some((k, v))
            }
        })
        .collect()
}

/// A record other than `key`, and a value for it.
fn other_than(key: RecordKey) -> (RecordKey, Vec<u8>) {
    match key {
        RecordKey::Provisioning => (RecordKey::User, vec![0x52; 15]),
        _ => (RecordKey::Provisioning, vec![0x52; 15]),
    }
}

/// What, on which image, which operation, the data of the item it writes, the record before
/// and after.
type CutCase<'a> = (
    &'a str,
    Vec<u8>,
    &'a dyn Fn(&mut Map),
    Vec<u8>,
    [Option<Vec<u8>>; 2],
);

/// The images of a store of `key` → `new` on [`all_records`] with its trailer's word partly
/// programmed (every value of its bytes but 0x00 and 0xFF), and where that word is.
fn unfinished_stores(key: RecordKey, new: &[u8]) -> (Vec<Vec<u8>>, usize) {
    let image = bytes(&mut all_records());
    let op = |map: &mut Map| {
        let _ = store(map, key, new);
    };
    let item = item_data(key, new);
    let (whole, at) = cut_after_item(&image, op, &item);
    let trailer = at + item.len() - 1;
    let images = (0x01..0xFFu8)
        .map(|t| {
            let mut cut = whole.clone();
            cut[trailer..trailer + 4].fill(t);
            cut
        })
        .collect();
    (images, trailer)
}

/// Spec "Power cut during a PIN change" and "Power cut during a write" (fourth review of
/// 2.3): a cut in the program of the trailer's word, the store's last write, with any of its
/// bits programmed. The CRC vouches for every other byte: the record reads as the new value,
/// never unreadable, credentials never "recovery required"; the next store finishes the
/// trailer, and after a reboot every record reads as last acknowledged.
#[test]
fn scenario_power_cut_in_the_trailer_write_reads_the_new_value() {
    for (key, new) in new_records() {
        let (images, trailer) = unfinished_stores(key, &new);
        let expected = records_with(key, &Some(new.clone()));
        let (other, value) = other_than(key);
        for (i, image) in images.into_iter().enumerate() {
            let what = format!("{key:?} trailer word {:02x}", i + 1);
            let (mut map, seen) = boot(image, &what);
            assert_eq!(seen, expected, "{what}");
            assert_eq!(pin_status(&seen), PinStatus::Claimed, "{what}");
            store(&mut map, other, &value).unwrap();
            assert_eq!(map.flash().bytes()[trailer..trailer + 4], [0; 4], "{what}");
            let (_, seen) = boot(bytes(&mut map), &what);
            let mut last = expected.clone();
            last.retain(|e| e.0 != other);
            last.push((other, value.clone()));
            last.sort_by_key(|e| e.0 as u8);
            assert_eq!(seen, last, "{what}");
        }
    }
}

/// A cut at every byte of the store that finishes an unfinished trailer (its first write):
/// the record still reads as the new value, and later stores and a reboot read every record.
#[test]
fn a_power_cut_while_finishing_a_trailer_never_loses_the_new_value() {
    for (key, new) in new_records() {
        let (images, _) = unfinished_stores(key, &new);
        let image = &images[0x7E];
        let (other, value) = other_than(key);
        let old = records().into_iter().find(|e| e.0 == other).map(|e| e.1);
        for kept in 0..bytes_written(image, other, &value) {
            let what = format!("{key:?} finish cut {kept}");
            let (map, seen) = boot(cut_store(image, other, &value, kept), &what);
            for (k, v) in &seen {
                if *k == other {
                    assert!(Some(v) == old.as_ref() || *v == value, "{what}");
                } else {
                    let expected = records_with(key, &Some(new.clone()));
                    assert!(expected.contains(&(*k, v.clone())), "{what}: {k:?}");
                }
            }
            assert_eq!(pin_status(&seen), PinStatus::Claimed, "{what}");
            stores_then_reboot_all(map, &what);
        }
    }
}

/// Third safety review of 2.3: a cut while the flash programs one word of a small item (a
/// tombstone, a poison, a short record) or of a whole record, with any of its bits
/// programmed. In the words before the trailer's: a cut store, the previous version. In the
/// trailer's word, written alone after them (module doc of `map`): the value written (the
/// CRC passes with the trailer 0x00), never another record touched. (Key bytes and trailer
/// shared a word: `0b 0b 7f` made User, Credentials and Provisioning unreadable.)
#[test]
fn a_cut_in_any_word_of_a_small_item_names_no_other_record() {
    for ((key, value), (_, record)) in records().into_iter().zip(new_records()) {
        let (other, other_value) = other_than(key);
        let small = vec![0x0F, 0x0E];
        // The newest item, damaged after it was written: its record unreadable.
        let mut rotten = all_records();
        let newest = [value.clone(), vec![0x33]].concat();
        store(&mut rotten, key, &newest).unwrap();
        let at = item_header(&mut rotten, key, &newest);
        rotten.flash().bytes_mut()[at + HEADER + 4] ^= 0x01;
        let erase = |map: &mut Map| {
            let _ = block_on(map.erase(key));
        };
        let store_small = |map: &mut Map| {
            let _ = store(map, key, &small);
        };
        let store_record = |map: &mut Map| {
            let _ = store(map, key, &record);
        };
        // The poison of `key` comes first in the next store of another record.
        let store_other = |map: &mut Map| {
            let _ = store(map, other, &other_value);
        };
        let unreadable = Some(vec![]);
        let cases: [CutCase; 4] = [
            (
                "tombstone",
                bytes(&mut all_records()),
                &erase,
                item_data(key, &[]),
                [Some(value.clone()), None],
            ),
            (
                "short record",
                bytes(&mut all_records()),
                &store_small,
                item_data(key, &small),
                [Some(value.clone()), Some(small.clone())],
            ),
            (
                "record",
                bytes(&mut all_records()),
                &store_record,
                item_data(key, &record),
                [Some(value.clone()), Some(record.clone())],
            ),
            (
                "poison",
                bytes(&mut rotten),
                &store_other,
                item_data(key, &[0xA5]),
                [unreadable.clone(), unreadable.clone()],
            ),
        ];
        for (kind, image, op, item, [old, new]) in cases {
            let (whole, at) = cut_after_item(&image, op, &item);
            let trailer = at + item.len() - 1;
            let mut images = Vec::new();
            for t in 0..=0xFFu8 {
                let mut cut = whole.clone();
                cut[trailer..trailer + 4].fill(t);
                let want = if t == 0xFF { &old } else { &new };
                images.push((format!("{key:?} {kind}: trailer word {t:02x}"), cut, want));
            }
            for word in (at..trailer).step_by(4) {
                for seed in 0..32u8 {
                    let mut cut = whole.clone();
                    cut[word + 4..trailer + 4].fill(0xFF);
                    for (i, b) in cut[word..word + 4].iter_mut().enumerate() {
                        *b |= seed.wrapping_mul(37).rotate_left(i as u32);
                    }
                    images.push((format!("{key:?} {kind}: word {word} {seed}"), cut, &old));
                }
            }
            for (what, cut, want) in images {
                let (_, seen) = boot(cut, &what);
                assert_eq!(seen, records_with(key, want), "{what}");
            }
        }
    }
}

/// The map needs three pages (module doc): fewer is refused.
#[test]
fn a_map_of_fewer_than_three_pages_is_refused() {
    let page = NVS_SECTOR_SIZE as u32;
    let new = |pages: u32| RecordMap::new(RamFlash::new(vec![0xFF; LEN]), 0..pages * page).err();
    assert_eq!(new(2), Some(nvs_map::MapConfigError::RangeTooSmall));
    assert_eq!(new(3), None);
}

/// A used map: every record stored many times, pages recycled.
fn used_map() -> Vec<u8> {
    let mut map = blank();
    for i in 0..700usize {
        let key = RecordKey::ALL[i % RecordKey::ALL.len()];
        store(&mut map, key, &varied(key, i)).unwrap();
    }
    bytes(&mut map)
}

/// A NOR erase cut short leaves each bit of the sector either as it was or erased, at random
/// (not an erased prefix): a bit of `page` goes to 1 with a probability of `ones` / 8; with 0, one to
/// three bits of the whole page do.
fn erase_cut(image: &[u8], page: usize, ones: u32, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    let mut random = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    };
    let mut out = image.to_vec();
    let erased = &mut out[page * NVS_SECTOR_SIZE..(page + 1) * NVS_SECTOR_SIZE];
    if ones == 0 {
        for _ in 0..=seed % 3 {
            let bits = erased
                .iter()
                .map(|b| b.count_zeros() as usize)
                .sum::<usize>();
            let mut nth =
                usize::from_le_bytes([random(), random(), random(), 0, 0, 0, 0, 0]) % bits;
            for byte in erased.iter_mut() {
                let zeros = byte.count_zeros() as usize;
                if nth < zeros {
                    let bit = (0..8).filter(|b| *byte & 1 << b == 0).nth(nth).unwrap();
                    *byte |= 1 << bit;
                    break;
                }
                nth -= zeros;
            }
        }
        return out;
    }
    for byte in erased {
        *byte |= match ones {
            1 => random() & random() & random(),
            2 => random() & random(),
            4 => random(),
            6 => random() | random(),
            7 => random() | random() | random(),
            _ => 0xFF,
        };
    }
    out
}

/// The densities of [`erase_cut`] with their seeds: few bits in 256 cuts, more in 60 each.
fn erase_densities() -> impl Iterator<Item = (u32, u64)> {
    [(0, 256), (1, 60), (2, 60), (4, 60), (6, 60), (7, 60)]
        .into_iter()
        .flat_map(|(ones, seeds)| (0..seeds).map(move |seed| (ones, seed)))
}

/// The image a store of `key` → `value` leaves just before its `nth` erase begins (nothing
/// of it erased yet), and the page that erase empties.
fn before_erase(image: &[u8], key: RecordKey, value: &[u8], nth: u32) -> (Vec<u8>, usize) {
    let total = bytes_written(image, key, value);
    let page_of =
        |image: &[u8], p: usize| image[p * NVS_SECTOR_SIZE..(p + 1) * NVS_SECTOR_SIZE].to_vec();
    for cut in 0..total {
        let mut map = map_on(image.to_vec());
        map.flash().cut_after = Some(cut);
        let _ = store(&mut map, key, value);
        if stats(&mut map).erases >= nth {
            let before = bytes(&mut map);
            let after = cut_store(image, key, value, cut + NVS_SECTOR_SIZE);
            let page = (0..SECTORS)
                .find(|p| {
                    let now = page_of(&after, *p);
                    now.iter().all(|b| *b == 0xFF) && now != page_of(&before, *p)
                })
                .unwrap();
            return (before, page);
        }
    }
    unreachable!()
}

/// Mid-migration (among `cuts` of a collecting store): a copy written, so the source page
/// still holds a newest record and the crate's own repair runs at the next store.
fn migrating(cuts: &[Vec<u8>]) -> Vec<u8> {
    cuts.iter()
        .find(|t| {
            let Some(m) = page_states(t).find("PC") else {
                return false;
            };
            let page = &t[m * NVS_SECTOR_SIZE + 4..(m + 1) * NVS_SECTOR_SIZE];
            page.iter().filter(|b| **b != 0xFF).count() > 48
        })
        .unwrap()
        .clone()
}

/// The erase of the page a collection emptied, cut so early that both its markers read written and its
/// first damaged item has only key bytes hit: one bit set in one of them, or one in each. The CRC of
/// that item still passes with its code, but every record has its newest item on another page, so all
/// of them read as before: at the boot, after a store of another record, and after a restart.
#[test]
fn a_cut_erase_that_hits_key_bytes_only_loses_no_record() {
    marked(|| {
        let mut map = all_records();
        let (image, key, value) = (0..)
            .find_map(|i| {
                let (image, erases) = (bytes(&mut map), stats(&mut map).erases);
                let key = [RecordKey::System, RecordKey::Energy][i % 2];
                let value = varied(key, i);
                store(&mut map, key, &value).unwrap();
                (stats(&mut map).erases > erases).then_some((image, key, value))
            })
            .unwrap();
        let (source, page) = before_erase(&image, key, &value, 1);
        assert_eq!(page_states(&source).as_bytes()[page], b'C');
        let (_, before) = boot(source.clone(), "before the erase");
        assert!(before.len() == RecordKey::ALL.len() && before.iter().all(|e| !e.1.is_empty()));
        let mut items = 0;
        let mut at = page * NVS_SECTOR_SIZE + FLASH_WORD;
        while at + HEADER < (page + 1) * NVS_SECTOR_SIZE && source[at..at + 4] != [0xFF; 4] {
            let length = usize::from(u16::from_le_bytes([source[at + 4], source[at + 5]]));
            let data = at + HEADER;
            let zeros = |byte: u8| (0..8).map(|b| 1u8 << b).filter(move |b| byte & b == 0);
            let (first, second) = (source[data], source[data + 1]);
            let one = [(first, true), (second, false)].into_iter();
            let one = one.flat_map(|(b, map_key)| {
                zeros(b).map(move |bit| if map_key { (bit, 0) } else { (0, bit) })
            });
            let both = zeros(first).flat_map(|b| zeros(second).map(move |c| (b, c)));
            for (b, c) in one.chain(both) {
                let what = format!("item {items} {first:02x} {second:02x}, bits {b:02x} {c:02x}");
                let mut torn = source.clone();
                torn[data] |= b;
                torn[data + 1] |= c;
                let (mut map, seen) = boot(torn, &what);
                assert_eq!(seen, before, "{what}");
                store(&mut map, RecordKey::Provisioning, &[0x72; 20]).expect(&what);
                let mut last = before.clone();
                last[4] = (RecordKey::Provisioning, vec![0x72; 20]);
                let (_, seen) = boot(bytes(&mut map), &what);
                assert_eq!(seen, last, "{what}");
            }
            items += 1;
            at = data + length.next_multiple_of(FLASH_WORD);
        }
        assert!(items > 20, "{items}");
    });
}

/// The boundary of the garbage-collection repairs: a migration cut before the installer
/// record was copied, then bit rot on the page it is copied from. That page still holds the
/// installer's only version: latched at boot, nothing written (never "fresh unit").
#[test]
fn a_damaged_source_page_in_the_middle_of_a_migration_latches() {
    let (image, key, value, _) = before_gc();
    let total = bytes_written(&image, key, &value);
    let started = (0..total)
        .map(|cut| cut_store(&image, key, &value, cut))
        .find(|t| page_states(t).contains("PC"))
        .unwrap();
    let source = (page_states(&started).find("PC").unwrap() + 1) % SECTORS;
    let mut damaged = started.clone();
    damaged[source * NVS_SECTOR_SIZE + 40] ^= 0x01;
    let mut map = map_on(damaged.clone());
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
    assert_eq!(stats(&mut map).writes + stats(&mut map).erases, 0);
    assert_eq!(bytes(&mut map), damaged);
    // Undamaged, the same state boots and keeps the installer record.
    let (_, seen) = boot(started, "started");
    assert!(seen.contains(&(RecordKey::Installer, vec![0x22; 40])));
}

/// A real interrupted erase (review of 2.3): random bits of the page set, whatever its
/// markers then read. The erase of the page a garbage collection emptied (after the
/// migration: every record has an item elsewhere) and the crate's repair erasing the copies
/// page (the source page intact) are both finished at boot; then stores and a reboot read
/// every record as last acknowledged.
#[test]
fn scenario_power_cut_during_a_garbage_collection_erase_with_random_bits() {
    marked(random_bits_marked);
}

fn random_bits_marked() {
    let (image, key, value, before) = before_gc();
    let (source, page) = before_erase(&image, key, &value, 1);
    let mut closed = 0;
    for (ones, seed) in erase_densities() {
        let what = format!("source erase {ones}/8 seed {seed}");
        let torn = erase_cut(&source, page, ones, seed);
        closed += usize::from(page_states(&torn).as_bytes()[page] == b'C');
        let (mut map, seen) = boot(torn, &what);
        let now = bytes(&mut map);
        let erased = &now[page * NVS_SECTOR_SIZE..(page + 1) * NVS_SECTOR_SIZE];
        assert!(erased.iter().all(|b| *b == 0xFF), "{what}");
        after_cut(map, &seen, &before, key, &value, &what);
    }
    assert!(closed > 0, "some cut pages still read closed");

    // The crate's repair after an interrupted migration erases the copies page first.
    let cuts: Vec<Vec<u8>> = (0..bytes_written(&image, key, &value))
        .map(|cut| cut_store(&image, key, &value, cut))
        .collect();
    let migrating = migrating(&cuts);
    let (_, before) = boot(migrating.clone(), "migrating");
    let next = [0x74u8; 21];
    let (copies, page) = before_erase(&migrating, RecordKey::Credentials, &next, 1);
    for (ones, seed) in erase_densities() {
        let what = format!("copies erase {ones}/8 seed {seed}");
        let (map, seen) = boot(erase_cut(&copies, page, ones, seed), &what);
        after_cut(map, &seen, &before, RecordKey::Credentials, &next, &what);
    }
}

fn boot_content(partition: &[u8]) -> BootContent {
    let mut scan = BootScan::default();
    for sector in partition.chunks(NVS_SECTOR_SIZE) {
        scan.add(sector);
    }
    scan.content()
}

/// An upstream ESP-IDF NVS page (state "full", a valid header, some data).
fn upstream_page() -> Vec<u8> {
    let mut page = vec![0xFF; NVS_SECTOR_SIZE];
    let header = [
        0xFC, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
        0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x84, 0x2D, 0xBA, 0xB9,
    ];
    page[..32].copy_from_slice(&header);
    page[64..96].fill(0x5A);
    page
}

/// Spec "Format cut short" (review of 2.3): the format of an upstream partition (an erase in
/// address order) cut anywhere, the sector being erased left with an erased prefix or with
/// random bits set, is formatted again at the next boot; nothing else is: Nova's map (in use,
/// or with one page's erase cut), foreign data (two unknown sectors, or one after an upstream
/// sector).
#[test]
fn scenario_format_cut_short_is_formatted_again_and_nothing_else() {
    let mut upstream = [upstream_page(), upstream_page(), upstream_page()].concat();
    upstream.extend(vec![0xFF; 2 * NVS_SECTOR_SIZE]);
    assert_eq!(boot_content(&upstream), BootContent::Upstream);
    for cut in 0..3 * NVS_SECTOR_SIZE {
        let mut image = upstream.clone();
        image[..cut].fill(0xFF);
        let content = boot_content(&image);
        assert!(
            matches!(
                content,
                BootContent::Upstream | BootContent::FormatCut | BootContent::Blank
            ),
            "cut {cut}"
        );
    }
    for page in 0..3 {
        for ones in [0, 1, 2, 4, 6, 7] {
            for seed in 0..20 {
                let mut image = erase_cut(&upstream, page, ones, seed);
                image[..page * NVS_SECTOR_SIZE].fill(0xFF);
                let content = boot_content(&image);
                assert_ne!(
                    content,
                    BootContent::Map,
                    "page {page} {ones}/8 seed {seed}"
                );
            }
        }
    }
    assert_eq!(boot_content(&vec![0xFF; LEN]), BootContent::Blank);

    // Nova's map: in use, every record stored, or a page's erase cut with random bits.
    let used = used_map();
    assert_eq!(boot_content(&used), BootContent::Map);
    assert_eq!(boot_content(&bytes(&mut all_records())), BootContent::Map);
    for page in 0..SECTORS {
        for seed in 0..10 {
            let image = erase_cut(&used, page, 6, seed);
            assert_eq!(
                boot_content(&image),
                BootContent::Map,
                "page {page} seed {seed}"
            );
        }
    }
    // Foreign data: an upstream page of another NVS version, twice; or after an upstream
    // page (a format erases in address order: sectors before the cut are erased).
    let mut other = upstream_page();
    other[8] = 0xFD;
    let two = [
        other.clone(),
        other.clone(),
        vec![0xFF; 3 * NVS_SECTOR_SIZE],
    ]
    .concat();
    assert_eq!(boot_content(&two), BootContent::Map);
    let after = [upstream_page(), other, vec![0xFF; 3 * NVS_SECTOR_SIZE]].concat();
    assert_eq!(boot_content(&after), BootContent::Map);
}

/// What the crate alone reads for every record on `image` (the record, `None` for none or a
/// tombstone, empty for a poison), when it reads them without writing.
fn crate_reads(image: &[u8]) -> Option<Vec<(RecordKey, Option<Vec<u8>>)>> {
    let mut raw = MapStorage::<u8, _, _>::new(
        RamFlash::new(image.to_vec()),
        MapConfig::new(0..LEN as u32),
        Cache::new_uncached(),
    );
    let mut buf = [0u8; DATA_BUFFER_LEN];
    let mut out = Vec::new();
    for key in RecordKey::ALL {
        let code = map_code(key);
        let frame = block_on(raw.fetch_item::<&[u8]>(&mut buf, &code)).ok()?;
        let body = frame.and_then(|f| {
            let padded = f.get(1..f.len().saturating_sub(1)).unwrap_or_default();
            let pad = padded.iter().take_while(|b| **b == 0).count();
            match &padded[pad..] {
                [] => None,
                [0xA5] => Some(vec![]),
                body => Some(body.to_vec()),
            }
        });
        out.push((key, body));
    }
    let stats = raw.flash().stats();
    (stats.writes + stats.erases == 0).then_some(out)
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
        writes in prop::collection::vec((0..RecordKey::ALL.len(), prop::collection::vec(any::<u8>(), 1..=MAX_RECORD_LEN)), 1..120)
    ) {
        let mut map = blank();
        let mut stored = false;
        for (key, value) in &writes {
            let value = &value[..value.len().min(max_record_len(RecordKey::ALL[*key]))];
            if value.first() != Some(&0) && value != [0xA5] {
                store(&mut map, RecordKey::ALL[*key], value).unwrap();
                stored = true;
            }
        }
        // Every write filtered out leaves a blank map, which is `Blank`, not Nova's data.
        prop_assume!(stored);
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
        len in prop::sample::select(vec![1usize, 5, 188, 382, USER_MAX]),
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

    /// Whatever damage a used map gets, the boot read programs nothing, and erases at most
    /// one page: finishing an erase a power cut stopped. A map it finds corrupted gets no
    /// write and no erase at all.
    #[test]
    fn the_only_boot_write_is_finishing_an_erase(
        damage in prop::collection::vec((0..LEN, any::<u8>(), any::<bool>()), 0..6),
        erased in prop::option::of(0..SECTORS),
    ) {
        let mut flash = used_map();
        for (at, mask, set) in &damage {
            if *set { flash[*at] |= mask } else { flash[*at] &= !mask }
        }
        if let Some(page) = erased {
            flash[page * NVS_SECTOR_SIZE..(page + 1) * NVS_SECTOR_SIZE].fill(0xFF);
        }
        let mut map = map_on(flash.clone());
        let mut seen = Vec::new();
        let res = block_on(map.load(|k, b| seen.push((k, b.to_vec()))));
        let FlashStats { writes, erases, .. } = stats(&mut map);
        prop_assert_eq!(writes, 0);
        if res.is_err() {
            prop_assert!(map.is_read_only());
            prop_assert_eq!(erases, 0);
            prop_assert_eq!(bytes(&mut map), flash);
        } else {
            prop_assert!(erases <= 1);
            let now = bytes(&mut map);
            let changed: Vec<usize> = (0..SECTORS)
                .filter(|p| {
                    let page = *p * NVS_SECTOR_SIZE..(*p + 1) * NVS_SECTOR_SIZE;
                    now[page.clone()] != flash[page]
                })
                .collect();
            prop_assert!(changed.len() <= erases as usize);
            for p in changed {
                prop_assert!(now[p * NVS_SECTOR_SIZE..(p + 1) * NVS_SECTOR_SIZE].iter().all(|b| *b == 0xFF));
            }
            // The erase loses nothing: every record as the crate read it before, or
            // unreadable (its fail-safe).
            if let Some(before) = crate_reads(&flash) {
                for (key, value) in before {
                    let now = seen.iter().find(|e| e.0 == key).map(|e| e.1.clone());
                    prop_assert!(now == value || now == Some(vec![]), "{:?}: {:?}", key, now);
                }
            }
        }
    }
}

// ---- m2-mqtt-client D7 "Keys before the mark" (tasks 2.7, 2.8) ----

/// The key bytes (the crate's key, the frame's copy) of every item on `image`, erased and
/// torn items included, page by page; a page's walk ends at a header that cannot be one. A
/// header of length 0 (what the map writes over a header a cut tore) has no data: the walk
/// goes on after it.
fn item_keys(image: &[u8]) -> Vec<[u8; 2]> {
    let mut keys = Vec::new();
    for page in image.chunks(NVS_SECTOR_SIZE) {
        let mut at = FLASH_WORD;
        while at + HEADER + 2 <= NVS_SECTOR_SIZE - FLASH_WORD {
            let header = &page[at..at + HEADER];
            let length = usize::from(u16::from_le_bytes([header[4], header[5]]));
            if header.iter().all(|b| *b == 0xFF) || length == 0xFFFF {
                break;
            }
            if length == 0 {
                at += HEADER;
                continue;
            }
            keys.push([page[at + HEADER], page[at + HEADER + 1]]);
            at += HEADER + length.next_multiple_of(FLASH_WORD);
        }
    }
    keys
}

/// Review of 2.7: the oracle walks past a neutralized header. A store cut in its header leaves
/// a header the next store turns into one of length 0; the items written after it (here the
/// tombstones of the new kinds, on a marked map) are still seen.
#[test]
fn item_keys_walks_past_a_neutralized_header() {
    marked(|| {
        let torn = cut_store(&vec![0xFF; LEN], RecordKey::User, &[0x12; 30], 85);
        let (mut map, _) = boot(torn, "cut header");
        store(&mut map, RecordKey::System, &[0x33; 20]).unwrap();
        let image = bytes(&mut map);
        assert_eq!(image[84 + 4..84 + 6], [0, 0], "a length-0 header at 84");
        assert!(
            holds_new_kind(&image),
            "the MQTT and vehicle tombstones after it"
        );
    });
}

/// The kinds the rollback target does not know: the MQTT settings (key 7), the vehicle topics
/// (key 8), the badges (key 9) and the input token (key 10), written after the image mark only
/// (m3-vehicle-data I6).
const NEW_KINDS: [RecordKey; 4] = [
    RecordKey::Mqtt,
    RecordKey::Vehicle,
    RecordKey::Rfid,
    RecordKey::InputToken,
];

/// Whether `image` holds an item of a new kind (code 0x11, 0x60, 0x90 or 0xC0) in either key byte.
fn holds_new_kind(image: &[u8]) -> bool {
    item_keys(image)
        .iter()
        .any(|k| NEW_KINDS.iter().any(|new| k.contains(&map_code(*new))))
}

/// Every kind is either known to the rollback target or a new one: a ninth kind joins these tests.
#[test]
fn the_new_kinds_are_those_the_rollback_target_does_not_know() {
    let unknown: Vec<RecordKey> = RecordKey::ALL
        .into_iter()
        .filter(|key| !config::ROLLBACK_KINDS.contains(key))
        .collect();
    assert_eq!(unknown, NEW_KINDS);
}

/// Boot on `image` as the image an 8-kind image rolls back to (`m2-phases-energy-meter`: its
/// check and its tombstones know kinds 1 to 6 only, `RecordMap::as_older_image`).
fn boot_older(image: Vec<u8>) -> (Map, Result<Seen, MapError<nvs_map::RamFlashError>>) {
    let mut map = map_on(image);
    map.as_older_image(config::ROLLBACK_KINDS);
    let mut seen = Vec::new();
    let res = block_on(map.load(|key, b| seen.push((key, b.to_vec()))));
    (map, res.map(|()| seen))
}

/// Task 2.7: before the mark, a user store on a blank map writes the tombstones of kinds 1 to
/// 6 and no item of the others, and an erase of their absent records writes nothing; after the
/// mark, the first store writes their tombstones, and their records still read absent.
#[test]
fn before_the_mark_no_store_or_erase_writes_an_item_of_a_new_kind() {
    let mut map = blank();
    store(&mut map, RecordKey::User, &[0x12; 30]).unwrap();
    let image = bytes(&mut map);
    assert!(!holds_new_kind(&image));
    assert_eq!(item_keys(&image).len(), 6, "5 tombstones and the record");

    let before = stats(&mut map);
    for key in NEW_KINDS {
        block_on(map.erase(key)).unwrap();
    }
    let after = stats(&mut map);
    assert_eq!((after.writes, after.erases), (before.writes, before.erases));
    assert_eq!(
        bytes(&mut map),
        image,
        "the erase of an absent record is a no-op"
    );
    for key in NEW_KINDS {
        assert_eq!(fetch(&mut map, key), None);
    }

    map.keep_every_kind();
    store(&mut map, RecordKey::System, &[0x33; 20]).unwrap();
    let image = bytes(&mut map);
    for key in NEW_KINDS {
        let items = item_keys(&image)
            .iter()
            .filter(|k| **k == [map_code(key); 2])
            .count();
        assert_eq!(items, 1, "one tombstone of {key:?}");
        assert_eq!(fetch(&mut map, key), None);
    }
    assert!(!map.is_read_only());
}

/// Task 2.7: a record of a new kind already on flash (an earlier marked run) is read before the
/// mark, copied by every garbage collection like any other record, and an erase of it writes its
/// tombstone (it has an item); the map never latches.
#[test]
fn a_record_of_a_new_kind_already_on_flash_is_read_and_copied_before_the_mark() {
    for key in NEW_KINDS {
        read_and_copied_before_the_mark(key);
    }
}

fn read_and_copied_before_the_mark(new: RecordKey) {
    let value = vec![0x77; config::max_record_len(new)];
    let mut map = blank();
    map.keep_every_kind();
    store(&mut map, new, &value).unwrap();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();

    let (mut map, seen) = boot(bytes(&mut map), "trial boot");
    assert!(seen.contains(&(new, value.clone())));
    let erases = stats(&mut map).erases;
    for i in 0..400usize {
        let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
        store(&mut map, key, &varied(key, i)).unwrap();
    }
    assert!(stats(&mut map).erases > erases + 5, "every page collected");
    assert_eq!(fetch(&mut map, new), Some(value));
    assert_eq!(fetch(&mut map, RecordKey::Installer), Some(vec![0x22; 40]));

    block_on(map.erase(new)).unwrap();
    assert_eq!(fetch(&mut map, new), None);
    assert!(!map.is_read_only());
}

/// The records of a commissioned unit of the rollback target (kinds 1 to 6), stored by that image.
fn older_unit() -> Vec<u8> {
    let mut map = blank();
    map.as_older_image(config::ROLLBACK_KINDS);
    for (key, value) in records() {
        if !NEW_KINDS.contains(&key) {
            store(&mut map, key, &value).unwrap();
        }
    }
    bytes(&mut map)
}

/// A factory reset (`ConfigManager`'s steps, run on `map` until complete); the flash calls
/// of its MQTT and vehicle steps.
fn factory_reset(map: &mut Map) -> u32 {
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).unwrap();
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    let mut config = ConfigManager::load(&stored, [1, 2, 3]);
    config.factory_reset(0);
    let (mut now, mut calls, mut steps) = (0, 0, Vec::new());
    while !config.reset_complete() {
        match config.poll_write(now) {
            Some(Step::History(op)) => panic!("no history here: {op:?}"),
            Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
            Some(Step::Run(op)) => {
                let before = stats(map);
                let (result, error) = block_on(map.perform(&op));
                assert_eq!(error, None, "{op:?}");
                if NEW_KINDS.contains(&op.key()) {
                    let after = stats(map);
                    calls += after.writes + after.erases - before.writes - before.erases;
                    steps.push(op.key());
                }
                config.done(now, op.key(), result);
            }
            Some(Step::Report(_)) => {}
            None => now += 1000,
        }
        assert!(now < 60_000, "reset stalled");
    }
    assert_eq!(steps, NEW_KINDS, "the reset erases both records");
    calls
}

/// Config spec "Trial boot" (m4-rfid): Off stored on a trial image upgrading from a version without
/// RFID, then a rollback: the old image reads Off and finds no RFID item.
#[test]
fn scenario_off_stored_on_a_trial_image_is_read_after_a_rollback() {
    let (mut map, seen) = boot(older_unit(), "trial boot");
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    let mut config = ConfigManager::load(&stored, [1, 2, 3]);
    assert_eq!(
        config.stage_rfid_flags(false, false),
        Err(config::RfidError::ImageNotConfirmed)
    );
    let mut settings = config.boot_settings();
    settings.mode = Mode::Off;
    config.observe_user(0, &settings, None, false);
    let Some(Step::Run(op)) = config.poll_write(0) else {
        panic!("the Off is written at once");
    };
    assert_eq!(op.key(), RecordKey::User);
    assert!(block_on(map.perform(&op)).0.ok);

    let image = bytes(&mut map);
    assert!(!holds_new_kind(&image));
    let (_, seen) = boot_older(image);
    let seen = seen.unwrap();
    let user = seen.iter().find(|(k, _)| *k == RecordKey::User).unwrap();
    assert_eq!(config::decode_user(&user.1).unwrap().mode, Mode::Off);
}

/// Config spec "Factory reset before the mark": on a unit that never stored MQTT settings nor
/// vehicle topics, the reset completes, their steps write nothing, and no item of theirs is on
/// flash; the rollback target reads the reset map. After the mark the same reset gives them their
/// tombstones (the first store after the mark does).
#[test]
fn scenario_factory_reset_before_the_mark() {
    let mut map = map_on(older_unit());
    assert_eq!(factory_reset(&mut map), 0, "their steps write nothing");
    let image = bytes(&mut map);
    assert!(!holds_new_kind(&image));
    let (map, seen) = boot_older(image.clone());
    assert_eq!(seen, Ok(vec![]), "every record erased");
    assert!(!map.is_read_only());
    let (_, seen) = boot(image, "after the reset");
    assert_eq!(seen, vec![]);

    let mut map = map_on(older_unit());
    map.keep_every_kind();
    factory_reset(&mut map);
    assert!(holds_new_kind(&bytes(&mut map)), "after the mark");
}

/// Before the mark, a record whose newest item was damaged so that its key bytes name no
/// code (the broad rule: every record is a suspect) gets its poison, and so does every kind
/// 1 to 6, but not the new kinds, which have no item: nothing of kinds 7 and 8 is written.
#[test]
fn before_the_mark_no_poison_of_a_new_kind_is_written() {
    let mut map = commissioned();
    let at = item_header(&mut map, RecordKey::Credentials, &[0x44; 70]);
    map.flash().bytes_mut()[at + HEADER..at + HEADER + 2].fill(0x80);
    let (mut map, seen) = boot(bytes(&mut map), "damaged");
    assert!(
        seen.iter().all(|(_, b)| b.is_empty()),
        "every record unreadable"
    );
    for key in NEW_KINDS {
        assert!(seen.iter().any(|(k, _)| *k == key), "{key:?}: a suspect");
    }
    store(&mut map, RecordKey::User, &[0x13; 30]).unwrap();
    assert!(!holds_new_kind(&bytes(&mut map)));
    assert_eq!(fetch(&mut map, RecordKey::User), Some(vec![0x13; 30]));
    assert_eq!(fetch(&mut map, RecordKey::Installer), Some(vec![]));
}

/// Steps of the "no new kind before the mark" property: stores of kinds 1 to 6, erases
/// of any kind (the new ones included), stores cut by a power loss, reboots.
#[derive(Clone, Debug)]
enum TrialStep {
    Store(usize, usize),
    Erase(usize),
    CutStore(usize, usize, usize),
    Reboot,
}

fn trial_steps() -> impl Strategy<Value = Vec<TrialStep>> {
    let kind = 0..config::ROLLBACK_KINDS.len();
    let step = prop_oneof![
        8 => (kind.clone(), 1..=MAX_RECORD_LEN).prop_map(|(k, n)| TrialStep::Store(k, n)),
        2 => (0..RecordKey::ALL.len()).prop_map(TrialStep::Erase),
        2 => (kind, 1..=MAX_RECORD_LEN, 0usize..9000).prop_map(|(k, n, c)| TrialStep::CutStore(k, n, c)),
        1 => Just(TrialStep::Reboot),
    ];
    prop::collection::vec(step, 1..120)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Config spec "Nothing of the MQTT kind is written before the image mark" and m3-vehicle-data
    /// I6 for the vehicle kind (a never): before the mark, no sequence of stores, erases, power
    /// cuts and reboots on the rollback target's map writes an item of kind 7 or 8, and that image
    /// boots on the map after every step.
    #[test]
    fn before_the_mark_nothing_of_a_new_kind_is_ever_written(steps in trial_steps()) {
        let mut map = map_on(older_unit());
        for (i, step) in steps.iter().enumerate() {
            match *step {
                TrialStep::Store(k, n) => {
                    let value = vec![(i % 250) as u8 + 1; n.min(max_record_len(config::ROLLBACK_KINDS[k]))];
                    store(&mut map, config::ROLLBACK_KINDS[k], &value).unwrap();
                }
                TrialStep::Erase(k) => block_on(map.erase(RecordKey::ALL[k])).unwrap(),
                TrialStep::CutStore(k, n, cut) => {
                    let value = vec![(i % 250) as u8 + 1; n.min(max_record_len(config::ROLLBACK_KINDS[k]))];
                    map.flash().cut_after = Some(cut);
                    let _ = store(&mut map, config::ROLLBACK_KINDS[k], &value);
                    map = map_on(bytes(&mut map));
                    prop_assert_eq!(block_on(map.load(|_, _| {})), Ok(()));
                }
                TrialStep::Reboot => map = map_on(bytes(&mut map)),
            }
            let image = bytes(&mut map);
            prop_assert!(!holds_new_kind(&image), "step {}: {:?}", i, step);
            let (_, seen) = boot_older(image);
            prop_assert!(seen.is_ok(), "step {}: {:?}", i, step);
        }
    }
}

/// A unit the rollback target commissioned, then the trial boot of this image before its
/// mark: an Off stored, an energy save, then user, system and credentials stores up to the
/// first store that collects a page (the oldest, which holds the provisioning tombstone, the
/// installer record and that energy save as their newest items; with every kind kept, the
/// MQTT tombstone between them). The image before that store, the store, and what the
/// rollback target reads on that image.
fn trial_boot_collection() -> (Vec<u8>, RecordKey, Vec<u8>, Seen) {
    let mut older = blank();
    older.as_older_image(config::ROLLBACK_KINDS);
    store(&mut older, RecordKey::Installer, &[0x22; 40]).unwrap();
    store(&mut older, RecordKey::User, &[0x11; 30]).unwrap();
    store(&mut older, RecordKey::Credentials, &[0x44; 70]).unwrap();
    store(&mut older, RecordKey::Energy, &[0x66; 33]).unwrap();
    let mut map = map_on(bytes(&mut older));
    store(&mut map, RecordKey::User, &[0x12; 30]).unwrap();
    store(&mut map, RecordKey::Energy, &[0x67; 33]).unwrap();
    for i in 0.. {
        let image = bytes(&mut map);
        let erases = stats(&mut map).erases;
        let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
        let value = varied(key, i);
        store(&mut map, key, &value).unwrap();
        if stats(&mut map).erases > erases {
            let (_, seen) = boot_older(image.clone());
            return (image, key, value, seen.unwrap());
        }
    }
    unreachable!()
}

/// The finding of design A10 (m2-mqtt-client 2.8 a), corrected by m6-github-update 2.8: the trial
/// boot writes a kind-7 tombstone (every kind kept from boot, `marked`), and the power is cut in the
/// collection after its copy and before the energy save's copy. The image that does not know that
/// kind took its copy for "no copy", and latched read-only. It now reads every such map.
#[test]
fn a_copy_of_an_unknown_kind_never_latches_the_rollback_target() {
    marked(|| {
        let (image, key, value, before) = trial_boot_collection();
        assert!(holds_new_kind(&image));
        assert!(before.contains(&(RecordKey::Energy, vec![0x67; 33])));
        let total = bytes_written(&image, key, &value);
        for cut in 0..total {
            let what = format!("cut {cut}/{total}");
            let torn = cut_store(&image, key, &value, cut);
            let (map, seen) = boot_older(torn.clone());
            let seen = seen.unwrap_or_else(|e| panic!("{what}: {e:?}"));
            after_cut(map, &seen, &before, key, &value, &what);
            boot(torn, &what);
        }
    });
}

/// Task 2.8 (b), config spec "Rollback after an interrupted trial boot": with the kept kinds
/// of task 2.7, the same trial boot writes no item of a new kind, and a power cut at every byte of
/// every write and erase of its collection leaves a map the rollback target reads (never
/// latched): every record it knows as before, the stored one old or new; then it stores and
/// boots again with every record as last stored. The trial image reads each map too.
#[test]
fn scenario_rollback_after_an_interrupted_trial_boot() {
    let (image, key, value, before) = trial_boot_collection();
    assert!(!holds_new_kind(&image));
    let total = bytes_written(&image, key, &value);
    let full = {
        let mut map = map_on(image.clone());
        store(&mut map, key, &value).unwrap();
        stats(&mut map)
    };
    assert!(full.erases > 0, "the store collects");
    let mut migrating = 0;
    for cut in 0..total {
        let what = format!("rollback, cut {cut}/{total}");
        let torn = cut_store(&image, key, &value, cut);
        assert!(!holds_new_kind(&torn), "{what}");
        migrating += usize::from(page_states(&torn).contains("PC"));
        boot(torn.clone(), &what);
        let (map, seen) = boot_older(torn);
        let seen = seen.unwrap_or_else(|e| panic!("{what}: {e:?}"));
        after_cut(map, &seen, &before, key, &value, &what);
    }
    assert!(migrating > 0, "cuts mid-migration exercised");
    println!(
        "rollback cut points: {total} bytes over {} writes and {} erases",
        full.writes, full.erases
    );
}

// ---- m2-mqtt-client D7 "First recovery rule" (task 2.9) ----

/// Erased-in-part images of the source page of `image` (the page `page`): random bits at
/// each density and seed, those whose page still reads closed (both markers written) only,
/// the cut the first recovery rule alone repairs.
fn closed_erase_cuts(image: &[u8], page: usize) -> Vec<(String, Vec<u8>)> {
    let mut cuts = Vec::new();
    for (ones, seed) in erase_densities() {
        let torn = erase_cut(image, page, ones, seed);
        if page_states(&torn).as_bytes()[page] == b'C' {
            cuts.push((format!("erase {ones}/8 seed {seed}"), torn));
        }
    }
    cuts
}

/// Task 2.9: before the mark, a power cut in the erase of the page a collection emptied
/// that leaves random bits with both markers written is repaired by the trial image (MQTT has
/// no item, and is not a required kind), and the rollback target reads the same map (its six
/// kinds all have an item off that page). Every other such cut is read by both.
#[test]
fn before_the_mark_a_cut_source_erase_that_reads_closed_is_repaired() {
    let (image, key, value, before) = before_gc();
    assert!(!holds_new_kind(&image));
    let (source, page) = before_erase(&image, key, &value, 1);
    let mut closed = 0;
    for (ones, seed) in erase_densities() {
        let what = format!("source erase {ones}/8 seed {seed}");
        let torn = erase_cut(&source, page, ones, seed);
        closed += usize::from(page_states(&torn).as_bytes()[page] == b'C');
        let (map, seen) = boot(torn.clone(), &what);
        after_cut(map, &seen, &before, key, &value, &what);
        let (map, seen) = boot_older(torn);
        let seen = seen.unwrap_or_else(|e| panic!("{what}: {e:?}"));
        after_cut(map, &seen, &before, key, &value, &what);
    }
    assert!(closed > 0, "some cut pages still read closed");
}

/// Config spec "Power cut in the first collection after the mark" (task 2.9; the residual
/// 2a5053de pinned): the first store after the mark that collects a page before the MQTT and
/// vehicle kinds have an item, cut at every byte of every write and erase, and at random bits of its erase
/// of the emptied page (both markers left written): no boot latches, every record reads as
/// before or with the store, and the map stores and boots again. Two such stores are sampled.
#[test]
fn scenario_power_cut_in_the_first_collection_after_the_mark() {
    // The map of a unit before the mark (kinds 1 to 6 kept): no item of a new kind.
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    let (key, value) = (RecordKey::User, vec![0x55; 30]);
    let (mut sampled, mut points) = (0, 0);
    for i in 0..1000usize {
        let image = bytes(&mut map);
        // The first store after the mark, on that map.
        let cut_points = marked(|| first_store_after_the_mark(&image, key, &value, i));
        if cut_points > 0 {
            (sampled, points) = (sampled + 1, points + cut_points);
        }
        if sampled == 2 {
            println!("first collection after the mark: {points} cut points, none latches");
            return;
        }
        let other = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
        let len = 1 + (i * 53) % max_record_len(other).min(509);
        store(&mut map, other, &vec![(i % 251) as u8 + 1; len]).unwrap();
    }
    panic!("only {sampled} first stores after the mark collect before their tombstone");
}

/// The cuts of [`scenario_power_cut_in_the_first_collection_after_the_mark`] for a store of
/// `key` on `image` (every map marked): how many, 0 unless that store collects a page before
/// the tombstone of a new kind lands.
fn first_store_after_the_mark(image: &[u8], key: RecordKey, value: &[u8], i: usize) -> usize {
    let mut probe = map_on(image.to_vec());
    store(&mut probe, key, value).unwrap();
    if stats(&mut probe).erases == 0 {
        return 0;
    }
    let (source, page) = before_erase(image, key, value, 1);
    if holds_new_kind(&source) {
        return 0;
    }
    let (_, before) = boot(image.to_vec(), "before");
    let total = bytes_written(image, key, value);
    for cut in 0..total {
        let what = format!("store {i}, cut {cut}/{total}");
        let (map, seen) = boot(cut_store(image, key, value, cut), &what);
        after_cut(map, &seen, &before, key, value, &what);
    }
    let cuts = closed_erase_cuts(&source, page);
    assert!(!cuts.is_empty(), "store {i}");
    for (how, torn) in &cuts {
        let what = format!("store {i}, {how}");
        let (map, seen) = boot(torn.clone(), &what);
        after_cut(map, &seen, &before, key, value, &what);
    }
    println!(
        "store {i}: {total} byte cut points, {} closed erase cuts",
        cuts.len()
    );
    total + cuts.len()
}

/// Task 2.9, case (2) of the rule's proof: an MQTT record from an earlier marked run whose
/// only item is on the page a collection empties, the last of its items the collection copies.
/// A cut at every byte of that collection (every required kind copied and the MQTT copy not
/// yet made, included) never erases that page while it holds the MQTT item's only version:
/// the record reads as stored at every boot and after more stores.
#[test]
fn an_intact_source_holding_the_only_mqtt_item_is_migrated_never_erased() {
    let mqtt = vec![0x77; 300];
    let mut map = blank();
    map.keep_every_kind();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    store(&mut map, RecordKey::Mqtt, &mqtt).unwrap();
    let (image, key, value) = (0..)
        .find_map(|i: usize| {
            let image = bytes(&mut map);
            let erases = stats(&mut map).erases;
            let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
            let value = varied(key, i);
            store(&mut map, key, &value).unwrap();
            (stats(&mut map).erases > erases).then_some((image, key, value))
        })
        .unwrap();
    let (_, before) = boot(image.clone(), "before");
    assert!(before.contains(&(RecordKey::Mqtt, mqtt.clone())));
    let code = map_code(RecordKey::Mqtt);
    let total = bytes_written(&image, key, &value);
    let mut uncopied = 0;
    for cut in 0..total {
        let what = format!("cut {cut}/{total}");
        let torn = cut_store(&image, key, &value, cut);
        let states = page_states(&torn);
        if let Some(m) = states.find("PC") {
            let copies = &torn[m * NVS_SECTOR_SIZE..(m + 1) * NVS_SECTOR_SIZE];
            uncopied += usize::from(!item_keys(copies).contains(&[code; 2]));
        }
        // The trial boot of a later image (before its mark): kinds 1 to 6 kept.
        let (map, seen) = boot(torn, &what);
        after_cut(map, &seen, &before, key, &value, &what);
    }
    assert!(uncopied > 0, "cuts before the MQTT copy exercised");
}

/// The image a collecting store leaves mid-migration (copies made, `uncopied` not yet) with
/// its source page then damaged by random bits that leave it reading closed: a second fault
/// (bit rot during a migration). `None` if no seed leaves it closed.
fn damaged_mid_migration(
    image: &[u8],
    key: RecordKey,
    value: &[u8],
    uncopied: RecordKey,
) -> Option<Vec<u8>> {
    let code = map_code(uncopied);
    let total = bytes_written(image, key, value);
    let torn = (0..total)
        .map(|cut| cut_store(image, key, value, cut))
        .find(|t| {
            page_states(t).find("PC").is_some_and(|m| {
                let copies = &t[m * NVS_SECTOR_SIZE..(m + 1) * NVS_SECTOR_SIZE];
                let keys = item_keys(copies);
                !keys.is_empty() && !keys.iter().any(|k| k[0] == code)
            })
        })?;
    let source = (page_states(&torn).find("PC")? + 1) % SECTORS;
    (0..60u64)
        .map(|seed| erase_cut(&torn, source, 4, seed))
        .find(|t| page_states(t).as_bytes()[source] == b'C')
}

/// Task 2.9: a damaged source page while a required kind (the installer record) has its only
/// version on it latches as before (a double fault: losing an installer maximum is never
/// repaired by erasing).
#[test]
fn a_damaged_source_with_a_required_kind_missing_off_it_latches() {
    let (image, key, value, _) = before_gc();
    let damaged = damaged_mid_migration(&image, key, &value, RecordKey::Installer).unwrap();
    let mut map = map_on(damaged.clone());
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
    assert_eq!(bytes(&mut map), damaged, "nothing written");
}

/// Task 2.9, case (1): an MQTT item damaged after it was written, then erased before a store
/// (its CRC word 0: what the map writes over a damaged item; before the mark no poison
/// follows it), on a page off the source, names MQTT. So a damaged source (random bits,
/// reading closed) latches as before, MQTT having no intact item off it. Not erased, the same
/// cut is repaired.
#[test]
fn a_damaged_source_with_a_damaged_mqtt_item_off_it_latches() {
    let mqtt = vec![0x77; 60];
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    // A store that collects, the MQTT record stored just before it (off the source).
    let (image, key, value) = (0..)
        .find_map(|i: usize| {
            let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
            let value = varied(key, i);
            let mut probe = map_on(bytes(&mut map));
            store(&mut probe, RecordKey::Mqtt, &mqtt).unwrap();
            let image = bytes(&mut probe);
            let erases = stats(&mut probe).erases;
            store(&mut probe, key, &value).unwrap();
            let collects = erases == 0 && stats(&mut probe).erases > 0;
            store(&mut map, key, &value).unwrap();
            collects.then_some((image, key, value))
        })
        .unwrap();
    let (source, page) = before_erase(&image, key, &value, 1);
    let (_, torn) = closed_erase_cuts(&source, page).swap_remove(0);
    let (map, _) = boot(torn.clone(), "MQTT item intact");
    assert!(!map.is_read_only());

    let mut erased = torn;
    let mut probe = map_on(erased.clone());
    let at = item_header(&mut probe, RecordKey::Mqtt, &mqtt);
    assert_ne!(at / NVS_SECTOR_SIZE, page, "off the source");
    erased[at..at + 4].fill(0);
    let mut map = map_on(erased.clone());
    assert_eq!(block_on(map.load(|_, _| {})), Err(MapError::Corrupted));
    assert_eq!(bytes(&mut map), erased, "nothing written");
}

/// Task 2.9, the intact source's own erased items: an MQTT item damaged and erased before the
/// mark (no poison follows it) on the page a collection empties, MQTT's only item. Once that
/// collection has copied every item and before it erases the page, a boot migrates (the
/// erased item names MQTT, which has no item off the page) instead of erasing: MQTT stays
/// unreadable at that boot, and nothing is written.
#[test]
fn an_intact_source_whose_erased_item_names_mqtt_is_not_erased_at_boot() {
    let mqtt = vec![0x77; 60];
    let mut map = blank();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    store(&mut map, RecordKey::Mqtt, &mqtt).unwrap();
    let at = item_header(&mut map, RecordKey::Mqtt, &mqtt);
    map.flash().bytes_mut()[at..at + 4].fill(0);
    let (mut map, seen) = boot(bytes(&mut map), "erased");
    assert!(seen.contains(&(RecordKey::Mqtt, vec![])), "unreadable");
    let (image, key, value) = (0..)
        .find_map(|i: usize| {
            let image = bytes(&mut map);
            let erases = stats(&mut map).erases;
            let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
            let value = varied(key, i);
            store(&mut map, key, &value).unwrap();
            (stats(&mut map).erases > erases).then_some((image, key, value))
        })
        .unwrap();
    let (copied, page) = before_erase(&image, key, &value, 1);
    assert_eq!(
        at / NVS_SECTOR_SIZE,
        page,
        "the erased item is on the source"
    );
    let mut map = map_on(copied.clone());
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).unwrap();
    assert!(
        seen.contains(&(RecordKey::Mqtt, vec![])),
        "still unreadable"
    );
    assert_eq!(
        bytes(&mut map),
        copied,
        "migrated at the next store, not erased"
    );
}

/// Review of 2.7 (design D7, "As built by 2.7"): before the mark an MQTT record from an earlier
/// marked run, its version 1 intact and its newest version 2 damaged after it was written, is
/// poisoned like any record (MQTT has an intact item), so it reads unreadable at every boot
/// and through every collection, never as version 1.
#[test]
fn before_the_mark_a_damaged_mqtt_record_with_an_older_version_is_poisoned() {
    let (v1, v2) = (vec![0x71; 60], vec![0x72; 60]);
    let mut map = blank();
    map.keep_every_kind();
    store(&mut map, RecordKey::Installer, &[0x22; 40]).unwrap();
    store(&mut map, RecordKey::Mqtt, &v1).unwrap();
    store(&mut map, RecordKey::User, &[0x11; 30]).unwrap();
    store(&mut map, RecordKey::Mqtt, &v2).unwrap();
    let at = item_header(&mut map, RecordKey::Mqtt, &v2);
    map.flash().bytes_mut()[at + HEADER + 6] ^= 0x10;

    // The trial boot of a later image: kinds 1 to 6 kept.
    let (mut map, seen) = boot(bytes(&mut map), "damaged v2");
    assert!(seen.contains(&(RecordKey::Mqtt, vec![])));
    let poison = item_data(RecordKey::Mqtt, &[0xA5]);
    let erases = stats(&mut map).erases;
    for i in 0..300usize {
        let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
        store(&mut map, key, &varied(key, i)).unwrap();
        if i == 0 {
            let image = bytes(&mut map);
            let found = image.windows(poison.len()).any(|w| w == poison.as_slice());
            assert!(found, "the poison is written by the first store");
        }
        assert_eq!(fetch(&mut map, RecordKey::Mqtt), Some(vec![]), "store {i}");
    }
    assert!(stats(&mut map).erases > erases + 5, "pages collected");
    assert!(!map.is_read_only());
}

/// evolve-nvs-config D5, "Storage that was not converted": once the map is read-only, it stays byte
/// for byte as the earlier image left it. An Off is applied by the charger
/// and reported as not saved; no login and no first PIN.
#[test]
fn scenario_storage_that_was_not_converted() {
    let mut map = blank();
    let earlier: [(RecordKey, &[u8]); 7] = [
        (
            RecordKey::User,
            include_bytes!("../../config/tests/golden/user_v3_schedule.bin"),
        ),
        (
            RecordKey::Installer,
            include_bytes!("../../config/tests/golden/installer_v4_largest.bin"),
        ),
        (
            RecordKey::System,
            include_bytes!("../../config/tests/golden/system_v1.bin"),
        ),
        (
            RecordKey::Credentials,
            include_bytes!("../../config/tests/golden/credentials_v1.bin"),
        ),
        (
            RecordKey::Provisioning,
            include_bytes!("../../config/tests/golden/provisioning_v1.bin"),
        ),
        (
            RecordKey::Energy,
            include_bytes!("../../config/tests/golden/energy_v1.bin"),
        ),
        (
            RecordKey::Mqtt,
            include_bytes!("../../config/tests/golden/mqtt_v5_largest.bin"),
        ),
    ];
    for (key, record) in earlier {
        store(&mut map, key, record).unwrap();
    }
    let before = bytes(&mut map);

    // The steps of `storage::boot`, written again: that the firmware takes them is for the L2 case of
    // task 6.1.
    let (mut map, seen) = boot(before.clone(), "earlier format");
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    assert!(storage_not_converted(stored.iter().copied()));
    map.set_read_only();
    let mut config = ConfigManager::load(&stored, [1, 2, 3]);
    assert_eq!(config.accepted_installer_max_ma(), 0);
    assert_eq!(config.boot_settings().mode, Mode::Off);
    assert_eq!(config.pin_status(), PinStatus::RecoveryRequired);
    let pin = PinRecord {
        alg: 1,
        iterations: 10_000,
        salt: [0x5A; 16],
        hash: [0xA5; 32],
    };
    assert_eq!(
        config.stage_credentials(Credentials {
            installer_pin: pin,
            open_pages: Pages::DEFAULT,
        }),
        Err(StageError::RecoveryRequired)
    );

    let off = UserSettings {
        mode: Mode::Off,
        ..config.boot_settings()
    };
    config.observe_user(0, &off, None, false);
    let mut failed = 0;
    for now in (0..5_000).step_by(100) {
        while let Some(Step::Run(op)) = config.poll_write(now) {
            let (result, error) = block_on(map.perform(&op));
            assert_eq!(result, OpResult::unlatched(false));
            assert_eq!(error, Some(MapError::ReadOnly));
            assert_eq!(
                config.done(now, op.key(), result),
                Some(Completion::UserFailed)
            );
            failed += 1;
        }
    }
    assert!(failed > 0, "the Off was tried");
    assert!(config.warnings().settings_not_saved);
    assert!(!config.is_image_confirmed());
    assert_eq!(bytes(&mut map), before, "the storage is untouched");
}
