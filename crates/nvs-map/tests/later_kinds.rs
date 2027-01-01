//! Records of kinds that the running image does not know, left by a later one (change
//! `m6-github-update`, task 2.8): they never make the known ones unreadable, a power cut at any
//! point of a collection included, and the later image finds them again. L1, on `RamFlash`.
//!
//! Two ways to get such a record: [`LATER`], codes that no kind has, written through the crate as a
//! later image would; and `RecordMap::as_older_image`, which knows the first kinds only.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{max_record_len, RecordKey, MAX_RECORD_LEN, NVS_SECTOR_SIZE};
use nvs_map::{
    map_code, MapError, RamFlash, RamFlashError, RecordMap, DATA_BUFFER_LEN, FLASH_WORD,
};
use proptest::prelude::*;
use sequential_storage::cache::{Cache, CacheImpl};
use sequential_storage::map::{MapConfig, MapStorage};

const PAGE: usize = NVS_SECTOR_SIZE;
const LEN: usize = 5 * PAGE;
const HEADER: usize = 8;
/// Three kinds of a later image, with what they hold. With the ten known ones, more kinds than the
/// key cache of a store has places.
const LATER: [(u8, usize); 3] = [(0x12, 60), (0x21, 1), (0x81, 200)];

type Map = RecordMap<RamFlash<Vec<u8>>>;
type Seen = Vec<(RecordKey, Vec<u8>)>;

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

/// This image, confirmed or not; `kinds`: how many kinds it knows.
fn map_on(bytes: &[u8], kinds: usize, confirmed: bool) -> Map {
    let mut map = RecordMap::new(RamFlash::new(bytes.to_vec()), 0..LEN as u32).unwrap();
    if confirmed {
        map.keep_every_kind();
    }
    if kinds < RecordKey::ALL.len() {
        map.as_older_image(&RecordKey::ALL[..kinds]);
    }
    map
}

const ALL: usize = RecordKey::ALL.len();
/// The kinds of the image before the MQTT settings, and of the one before the input token.
const OLDER: [usize; 2] = [6, 9];

fn load(map: &mut Map) -> Result<Seen, MapError<RamFlashError>> {
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).map(|()| seen)
}

fn image(map: &mut Map) -> Vec<u8> {
    map.flash().bytes().to_vec()
}

fn store(map: &mut Map, key: RecordKey, value: &[u8]) -> Result<(), MapError<RamFlashError>> {
    block_on(map.store(key, value))
}

fn varied(key: RecordKey, i: usize) -> Vec<u8> {
    vec![(i % 251) as u8 + 1; 1 + (i * 37) % max_record_len(key).min(300)]
}

fn raw(bytes: &[u8]) -> MapStorage<u8, RamFlash<Vec<u8>>, impl CacheImpl<u8>> {
    MapStorage::new(
        RamFlash::new(bytes.to_vec()),
        MapConfig::new(0..LEN as u32),
        Cache::new_uncached(),
    )
}

/// The frame of `body` (module doc of `map`): the code, the pad, the body, the trailer.
fn framed(code: u8, body: &[u8]) -> Vec<u8> {
    let len = (2 + body.len()).next_multiple_of(FLASH_WORD);
    let mut frame = vec![0; len];
    frame[0] = code;
    frame[len - 1 - body.len()..len - 1].copy_from_slice(body);
    frame
}

/// `bytes` once a later image stored `body` under `code`.
fn store_later(bytes: &[u8], code: u8, body: &[u8]) -> Vec<u8> {
    let mut raw = raw(bytes);
    let mut buf = [0u8; DATA_BUFFER_LEN];
    block_on(raw.store_item(&mut buf, &code, &&framed(code, body)[..])).unwrap();
    raw.flash().bytes().to_vec()
}

/// What a later image reads under each code of [`LATER`].
fn read_later(bytes: &[u8]) -> Vec<Option<Vec<u8>>> {
    LATER
        .iter()
        .map(|(code, _)| {
            let mut buf = [0u8; DATA_BUFFER_LEN];
            let value = block_on(raw(bytes).fetch_item::<&[u8]>(&mut buf, code)).unwrap();
            value.map(<[u8]>::to_vec)
        })
        .collect()
}

/// [`read_later`] while nothing was lost.
fn later_records() -> Vec<Option<Vec<u8>>> {
    LATER
        .iter()
        .map(|(code, len)| Some(framed(*code, &vec![0x5A; *len])))
        .collect()
}

/// A unit that a later image used: every known kind, then those of [`LATER`].
fn later_unit() -> Vec<u8> {
    let mut map = map_on(&[0xFF; LEN], ALL, true);
    for (i, key) in RecordKey::ALL.into_iter().enumerate() {
        store(&mut map, key, &varied(key, i)).unwrap();
    }
    let mut bytes = image(&mut map);
    for (code, len) in LATER {
        bytes = store_later(&bytes, code, &vec![0x5A; len]);
    }
    bytes
}

/// A store that collects the page where the newest records of [`LATER`] are.
struct Collecting {
    before: Vec<u8>,
    key: RecordKey,
    value: Vec<u8>,
    seen: Seen,
}

fn collecting(kinds: usize) -> Collecting {
    let mut map = map_on(&later_unit(), kinds, false);
    for i in 0.. {
        let before = image(&mut map);
        let erases = map.flash().stats().erases;
        let key = [RecordKey::User, RecordKey::System, RecordKey::Credentials][i % 3];
        let value = varied(key, i);
        store(&mut map, key, &value).unwrap();
        if map.flash().stats().erases > erases {
            let seen = load(&mut map_on(&before, kinds, false)).unwrap();
            return Collecting {
                before,
                key,
                value,
                seen,
            };
        }
    }
    unreachable!()
}

/// What a store cut after `cut` bytes leaves; `None` once it ends before that.
fn cut_store(
    bytes: &[u8],
    kinds: usize,
    (key, value): (RecordKey, &[u8]),
    cut: usize,
) -> Option<Vec<u8>> {
    let mut map = map_on(bytes, kinds, false);
    map.flash().cut_after = Some(cut);
    match store(&mut map, key, value) {
        Ok(()) => None,
        Err(_) => Some(image(&mut map)),
    }
}

/// The image of `kinds` starts on `bytes`: every record as `before`, but `key`, which may have
/// `value` already. Returns the map.
fn starts(bytes: &[u8], kinds: usize, c: &Collecting, what: &str) -> Map {
    let mut map = map_on(bytes, kinds, false);
    let seen = load(&mut map).unwrap_or_else(|e| panic!("{what}: {e:?}"));
    assert_eq!(seen.len(), c.seen.len(), "{what}");
    for (found, before) in seen.iter().zip(&c.seen) {
        let stored = found.0 == c.key && found.1 == c.value;
        assert!(stored || found == before, "{what}: {:?}", found.0);
    }
    map
}

/// The page markers say that a migration is under way: a page in use, then a closed one.
fn migrating(bytes: &[u8]) -> bool {
    let marked = |at: usize| {
        bytes[at..at + 4]
            .iter()
            .map(|b| b.count_zeros())
            .sum::<u32>()
            >= 4
    };
    let used = |p: usize| marked(p * PAGE);
    let closed = |p: usize| used(p) && marked((p + 1) * PAGE - 4);
    (0..5).any(|p| used(p) && !closed(p) && closed((p + 1) % 5))
}

/// A cut at each flash word of a collection, with kinds of a later image on the page collected: the
/// known records read as before, the map still takes stores, and the later image finds its own.
#[test]
fn a_cut_in_a_collection_that_holds_later_kinds_loses_nothing() {
    for kinds in [ALL, OLDER[0], OLDER[1]] {
        let c = collecting(kinds);
        assert_eq!(read_later(&c.before), later_records());
        let mut migrations = 0;
        for cut in (0..).step_by(FLASH_WORD) {
            let Some(torn) = cut_store(&c.before, kinds, (c.key, &c.value), cut) else {
                break;
            };
            let what = format!("{kinds} kinds, cut {cut}");
            migrations += usize::from(migrating(&torn));
            let mut map = starts(&torn, kinds, &c, &what);
            store(&mut map, RecordKey::User, &[0x73; 7]).expect(&what);
            store(&mut map, RecordKey::System, &[0x33; 90]).expect(&what);
            let after = image(&mut map);
            assert_eq!(read_later(&after), later_records(), "{what}");
            let seen = load(&mut map_on(&after, kinds, false)).expect(&what);
            assert!(seen.contains(&(RecordKey::User, vec![0x73; 7])), "{what}");
            for (key, value) in &c.seen {
                let stored = [c.key, RecordKey::User, RecordKey::System].contains(key);
                assert!(stored || seen.contains(&(*key, value.clone())), "{what}");
            }
            // The image that knows every kind reads all of them, whoever was cut.
            let newer = load(&mut map_on(&after, ALL, true)).expect(&what);
            assert_eq!(newer.len(), ALL, "{what}");
            assert!(newer.iter().all(|(_, v)| !v.is_empty()), "{what}");
        }
        assert!(migrations > 20, "{migrations} cuts in a migration");
    }
}

/// The same in a store that collects two pages: the records nearly fill the first one, so their copies
/// leave no room for a long record. A cut at one flash word of 5.
#[test]
fn a_cut_in_a_store_that_collects_two_pages_loses_nothing() {
    let mut map = map_on(&[0xFF; LEN], ALL, true);
    for key in RecordKey::ALL {
        store(&mut map, key, &vec![0x11; max_record_len(key)]).unwrap();
    }
    let mut bytes = image(&mut map);
    for (code, len) in LATER {
        bytes = store_later(&bytes, code, &vec![0x5A; len]);
    }
    let mut stores = 0;
    for i in 0..1_000 {
        let c = Collecting {
            seen: load(&mut map_on(&bytes, ALL, false)).unwrap(),
            before: bytes.clone(),
            key: RecordKey::System,
            value: vec![0x22; MAX_RECORD_LEN],
        };
        let mut probe = map_on(&bytes, ALL, false);
        store(&mut probe, c.key, &c.value).unwrap();
        if probe.flash().stats().erases == 2 {
            stores += 1;
            for cut in (0..).step_by(5 * FLASH_WORD) {
                let Some(torn) = cut_store(&bytes, ALL, (c.key, &c.value), cut) else {
                    break;
                };
                let what = format!("store {i}, cut {cut}");
                let mut map = starts(&torn, ALL, &c, &what);
                store(&mut map, RecordKey::User, &[0x73; 7]).expect(&what);
                assert_eq!(read_later(&image(&mut map)), later_records(), "{what}");
            }
            if stores == 3 {
                return;
            }
        }
        // The short record whose stores fill the other pages.
        let mut map = map_on(&bytes, ALL, false);
        let value = vec![(i % 250) as u8 + 1; max_record_len(RecordKey::Energy)];
        store(&mut map, RecordKey::Energy, &value).unwrap();
        bytes = image(&mut map);
    }
    panic!("{stores} stores that collect two pages");
}

/// The same when the store after the cut, which starts the collection again, is cut too.
#[test]
fn a_second_cut_while_the_collection_is_made_again_loses_nothing() {
    let c = collecting(ALL);
    let mut points = 0;
    for cut in (0..).step_by(13 * FLASH_WORD) {
        let Some(torn) = cut_store(&c.before, ALL, (c.key, &c.value), cut) else {
            break;
        };
        if !migrating(&torn) {
            continue;
        }
        for again in (0..).step_by(7 * FLASH_WORD) {
            let Some(torn) = cut_store(&torn, ALL, (c.key, &c.value), again) else {
                break;
            };
            points += 1;
            let what = format!("cuts {cut} and {again}");
            let mut map = starts(&torn, ALL, &c, &what);
            store(&mut map, RecordKey::User, &[0x73; 7]).expect(&what);
            assert_eq!(read_later(&image(&mut map)), later_records(), "{what}");
        }
    }
    assert!(points > 200, "{points}");
}

/// The erase of the page collected, cut at random bits: many of them, or one to three.
#[test]
fn a_cut_erase_of_the_page_collected_loses_nothing() {
    let c = collecting(ALL);
    // The last image before the erase: the longest cut that leaves the page whole.
    let (source, page) = (0..)
        .step_by(FLASH_WORD)
        .map_while(|cut| cut_store(&c.before, ALL, (c.key, &c.value), cut))
        .zip(
            (1..)
                .map(|n| n * FLASH_WORD)
                .map_while(|cut| cut_store(&c.before, ALL, (c.key, &c.value), cut)),
        )
        .find_map(|(now, next)| {
            let page = (0..5).find(|p| {
                let at = p * PAGE;
                now[at..at + 4] != [0xFF; 4] && next[at..at + 4] == [0xFF; 4]
            })?;
            Some((now, page))
        })
        .expect("the store erases a page");
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    for round in 0..600 {
        let mut torn = source.clone();
        for _ in 0..if round < 300 { 0 } else { 1 + round % 3 } {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            torn[page * PAGE + state as usize % PAGE] |= 1 << (state >> 61);
        }
        for byte in &mut torn[page * PAGE..(page + 1) * PAGE] {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let [a, b, c, ..] = state.to_le_bytes();
            if round < 300 {
                *byte |= [a & b & c, a & b, a, a | b, a | b | c][round % 5];
            }
        }
        let what = format!("round {round}");
        let mut map = starts(&torn, ALL, &c, &what);
        store(&mut map, RecordKey::User, &[0x73; 7]).expect(&what);
        assert_eq!(read_later(&image(&mut map)), later_records(), "{what}");
    }
}

/// One byte of the last record written damaged, whatever it becomes, that record being of a later
/// image: the known ones read as before, unless a key byte became the code of one of them, which is
/// then unreadable (an image that knows the kind does the same).
#[test]
fn a_damaged_later_record_makes_no_known_one_unreadable() {
    let bytes = later_unit();
    let before = load(&mut map_on(&bytes, ALL, true)).unwrap();
    let (code, len) = LATER[2];
    let frame = framed(code, &vec![0x5A; len]);
    let data = bytes
        .windows(frame.len())
        .position(|w| w == frame)
        .expect("the last record")
        - 1;
    // Its checksum, its key bytes, its content and its trailer. A damaged length makes the map
    // read-only whatever the kind (`damage_longer_than_a_header_at_the_tail_latches`).
    let places = (data - HEADER..data - 4).chain(data..data + 1 + frame.len());
    for at in places {
        for value in 0..=0xFFu8 {
            if value == bytes[at] || (at >= data + 8 && value % 16 != 0) {
                continue;
            }
            let what = format!("byte {} is {value:02x}", at - (data - HEADER));
            let mut damaged = bytes.clone();
            damaged[at] = value;
            let named = (at == data || at == data + 1)
                .then(|| RecordKey::ALL.into_iter().find(|k| map_code(*k) == value))
                .flatten();
            let mut expected = before.clone();
            for (key, record) in &mut expected {
                if Some(*key) == named {
                    record.clear();
                }
            }
            let mut map = map_on(&damaged, ALL, true);
            assert_eq!(load(&mut map), Ok(expected.clone()), "{what}");
            store(&mut map, RecordKey::System, &[0x33; 20]).expect(&what);
            expected[2].1 = vec![0x33; 20];
            let after = image(&mut map);
            assert_eq!(load(&mut map_on(&after, ALL, true)), Ok(expected), "{what}");
        }
    }
}

/// Damage anywhere, cut or not: an image that knows fewer kinds reads those as the image that knows
/// them all, read-only storage included. Every byte of three pages in use, one bit flipped.
#[test]
fn an_older_image_judges_damage_as_the_image_that_knows_every_kind() {
    for kinds in OLDER {
        let c = collecting(ALL);
        let torn = (0..)
            .step_by(FLASH_WORD)
            .map_while(|cut| cut_store(&c.before, ALL, (c.key, &c.value), cut))
            .filter(|t| migrating(t))
            .last()
            .expect("a migration");
        for bytes in [c.before.clone(), torn] {
            let mut latched = 0;
            for at in (0..LEN).filter(|at| bytes[at / PAGE * PAGE] != 0xFF) {
                let mut damaged = bytes.clone();
                damaged[at] ^= 1 << (at % 8);
                let older = load(&mut map_on(&damaged, kinds, false));
                let known = &RecordKey::ALL[..kinds];
                let newer = load(&mut map_on(&damaged, ALL, false)).map(|mut seen| {
                    seen.retain(|(k, _)| known.contains(k));
                    seen
                });
                latched += usize::from(newer.is_err());
                assert_eq!(older, newer, "{kinds} kinds, byte {at}");
            }
            assert!(latched > 0);
        }
    }
}

/// A flash fault, not a cut: only a later kind has its newest record on the page collected, its copy
/// being lost. The known records stay readable and writable.
#[test]
fn a_lost_copy_of_a_later_record_keeps_the_known_ones() {
    let c = collecting(ALL);
    let (code, len) = LATER[0];
    let item = [&[code][..], &framed(code, &vec![0x5A; len])].concat();
    let found = (0..)
        .step_by(FLASH_WORD)
        .map_while(|cut| cut_store(&c.before, ALL, (c.key, &c.value), cut))
        .filter(|t| migrating(t))
        // Both copies there, and the erase of the page not begun: every known record is copied.
        .filter(|t| t.windows(item.len()).filter(|w| *w == item).count() == 2)
        .last()
        .expect("the end of a migration");
    let partial = (0..5)
        .find(|p| found[p * PAGE] != 0xFF && found[(p + 1) * PAGE - 4..][..4] == [0xFF; 4])
        .unwrap();
    let copy = found[partial * PAGE..(partial + 1) * PAGE]
        .windows(item.len())
        .position(|w| w == item)
        .unwrap();
    let mut bytes = found;
    let crc = partial * PAGE + copy - HEADER;
    bytes[crc..crc + 4].fill(0);
    let mut map = starts(&bytes, ALL, &c, "the copy lost");
    store(&mut map, RecordKey::User, &[0x73; 7]).unwrap();
    assert!(!map.is_read_only());
}

#[derive(Clone, Debug)]
enum Step {
    /// A store by the image that knows this many kinds.
    Store(usize, usize, usize),
    /// The same, the power cut after this many bytes.
    Cut(usize, usize, usize, usize),
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let kinds = prop_oneof![Just(ALL), Just(OLDER[0]), Just(OLDER[1])];
    let store = (kinds, 0..ALL, 1..=MAX_RECORD_LEN);
    let step = prop_oneof![
        3 => store.clone().prop_map(|(i, k, n)| Step::Store(i, k % i, n)),
        2 => (store, 0usize..6000).prop_map(|((i, k, n), c)| Step::Cut(i, k % i, n, c)),
    ];
    prop::collection::vec(step, 1..80)
}

proptest! {
    /// Images that know 6, 9 or 10 kinds take turns on one map that also holds the later records,
    /// with the power cut anywhere: no image ever finds the storage read-only, each record reads
    /// as last stored (or as the store that was cut), and the later records are never lost.
    #[test]
    fn images_that_know_different_kinds_share_one_map(steps in steps()) {
        let mut bytes = later_unit();
        let mut last = load(&mut map_on(&bytes, ALL, true)).unwrap();
        for (i, step) in steps.iter().enumerate() {
            let (kinds, key, n, cut) = match *step {
                Step::Store(kinds, k, n) => (kinds, RecordKey::ALL[k], n, None),
                Step::Cut(kinds, k, n, cut) => (kinds, RecordKey::ALL[k], n, Some(cut)),
            };
            let value = vec![(i % 250) as u8 + 1; n.min(max_record_len(key))];
            let mut map = map_on(&bytes, kinds, i % 2 == 0);
            map.flash().cut_after = cut;
            let stored = store(&mut map, key, &value);
            prop_assert!(stored.is_ok() || cut.is_some(), "step {i}: {stored:?}");
            bytes = image(&mut map);
            for image in [OLDER[0], OLDER[1], ALL] {
                let seen = load(&mut map_on(&bytes, image, false));
                prop_assert!(seen.is_ok(), "step {i}, {image} kinds: {seen:?}");
                let seen = seen.unwrap();
                prop_assert_eq!(seen.len(), image);
                for ((k, now), (_, old)) in seen.iter().zip(&last) {
                    let new = *k == key && *now == value;
                    prop_assert!(new || now == old && (*k != key || stored.is_err()), "step {i}: {k:?}");
                }
                if image == ALL {
                    last = seen;
                }
            }
            prop_assert_eq!(read_later(&bytes), later_records(), "step {}", i);
        }
    }
}
