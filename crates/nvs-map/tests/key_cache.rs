//! sequential-storage's key-pointer cache, alive for one crate store call, and the collection
//! guard (change `m1-firmware-integration`, design D17). L1, on an in-RAM flash.
//!
//! Every scenario runs twice on the same image, the crate's stores with their key cache and
//! uncached (feature `key-cache-switch`): the cache may change reads only, so both runs must make
//! the same writes and erases, give the same results and leave the same bytes (or, under a fault,
//! both latch). The guard tests make a collection lose or change another record and expect the
//! latch and the storage fault.
//!
//! With feature `crate-cache-asserts` (sequential-storage's `_test` checks), only the runs
//! without fault injection are kept: a dropped write legitimately makes the crate's cache point
//! at no item, which `_test` turns into a panic. Run it on its own:
//! `cargo test -p nvs-map --features crate-cache-asserts --test key_cache`.
use core::future::Future;
use core::ops::Range;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{max_record_len, RecordKey, MAX_RECORD_LEN, NVS_SECTOR_SIZE};
use embedded_storage_async::nor_flash::{ErrorType, MultiwriteNorFlash, NorFlash, ReadNorFlash};
use nvs_map::{map_code, MapError, RamFlash, RamFlashError, RecordMap, DATA_BUFFER_LEN};
use proptest::prelude::*;
use sequential_storage::cache::Cache;
use sequential_storage::map::{MapConfig, MapStorage};

const SECTORS: usize = 5;
const PAGE: usize = NVS_SECTOR_SIZE;
const LEN: usize = SECTORS * PAGE;
const WORD: usize = 4;
/// sequential-storage 8.0.2 item header: data CRC, length, length CRC.
const HEADER: usize = 8;

/// `RamFlash` never pends, so one poll finishes any map call.
fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

/// A write or erase the map asked for (before any injected fault).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Call {
    Write(u32, Vec<u8>),
    Erase(u32, u32),
}

impl Call {
    fn bytes(&self) -> usize {
        match self {
            Call::Write(_, bytes) => bytes.len(),
            Call::Erase(from, to) => (to - from) as usize,
        }
    }
}

/// The value-regression hook: the item first written with `new`'s header is written as `old`
/// (an older item of the same key and length) instead, header and data; later writes over it
/// (the guard's neutralization) go through.
struct Swap {
    new: Vec<u8>,
    old: Vec<u8>,
    at: Option<u32>,
    done: bool,
}

/// `RamFlash` that logs the writes and erases, counts the read calls, and can fail one write or
/// erase or swap an item (indices as [`RamFlash::drop_calls`]: writes and erases only).
struct Logged {
    ram: RamFlash<Vec<u8>>,
    calls: Vec<Call>,
    reads: u32,
    fail_at: Option<u32>,
    swap: Option<Swap>,
    /// Reads refused (an error, nothing read) once an erase was made: a `ParkedFlash` timeout.
    refused_reads_after_erase: u32,
    /// Reads refused once this many writes and erases were made, then how many (`u32::MAX`:
    /// core 1 stopped answering, `ParkedFlash` `IoTimeout`).
    refuse_reads_from: Option<(u32, u32)>,
}

impl Logged {
    fn new(image: Vec<u8>) -> Self {
        Logged {
            ram: RamFlash::new(image),
            calls: Vec::new(),
            reads: 0,
            fail_at: None,
            swap: None,
            refused_reads_after_erase: 0,
            refuse_reads_from: None,
        }
    }

    /// The index the next write or erase gets.
    fn index(&self) -> u32 {
        let stats = self.ram.stats();
        stats.writes + stats.erases
    }

    fn swapped(&mut self, offset: u32, bytes: &[u8]) -> Option<Vec<u8>> {
        let swap = self.swap.as_mut().filter(|swap| !swap.done)?;
        if swap.at.is_none() && swap.new.get(..HEADER) == Some(bytes) {
            swap.at = Some(offset);
        }
        let from = offset.checked_sub(swap.at?)? as usize;
        swap.done = from + bytes.len() >= swap.old.len();
        swap.old.get(from..from + bytes.len()).map(<[u8]>::to_vec)
    }
}

impl ErrorType for Logged {
    type Error = RamFlashError;
}

impl ReadNorFlash for Logged {
    const READ_SIZE: usize = WORD;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.reads += 1;
        let index = self.index();
        if let Some((from, left)) = self.refuse_reads_from.as_mut() {
            if index >= *from && *left > 0 {
                *left -= 1;
                return Err(RamFlashError::Injected);
            }
        }
        if self.ram.stats().erases > 0 && self.refused_reads_after_erase > 0 {
            self.refused_reads_after_erase -= 1;
            return Err(RamFlashError::Injected);
        }
        self.ram.read(offset, bytes).await
    }

    fn capacity(&self) -> usize {
        self.ram.capacity()
    }
}

impl NorFlash for Logged {
    const WRITE_SIZE: usize = WORD;
    const ERASE_SIZE: usize = PAGE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.calls.push(Call::Write(offset, bytes.to_vec()));
        let bytes = self
            .swapped(offset, bytes)
            .unwrap_or_else(|| bytes.to_vec());
        self.ram.fail_writes = self.fail_at == Some(self.index());
        let res = self.ram.write(offset, &bytes).await;
        self.ram.fail_writes = false;
        res
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.calls.push(Call::Erase(from, to));
        self.ram.fail_writes = self.fail_at == Some(self.index());
        let res = self.ram.erase(from, to).await;
        self.ram.fail_writes = false;
        res
    }
}

impl MultiwriteNorFlash for Logged {}

type Map = RecordMap<Logged>;
type Res = Result<(), MapError<RamFlashError>>;

/// A map on `image`, its crate stores with or without the key cache. Without the read cache of
/// lines: every read call of the map reaches [`Logged`] (the line cache is tested on its own,
/// `tests/cache.rs`).
fn map_on(image: Vec<u8>, key_cache: bool) -> Map {
    let mut map = RecordMap::new(Logged::new(image), 0..LEN as u32).unwrap();
    map.set_key_cache(key_cache);
    map.set_cache_admit(|_, _| false);
    map
}

fn image(map: &mut Map) -> Vec<u8> {
    map.flash().ram.bytes().to_vec()
}

/// A record body: never a pad byte first, never a poison (`fill` below 0x80).
fn body(len: usize, fill: u8) -> Vec<u8> {
    vec![fill; len]
}

#[derive(Clone, Debug)]
enum Step {
    Store(RecordKey, Vec<u8>),
    Erase(RecordKey),
}

fn run(map: &mut Map, step: &Step) -> Res {
    match step {
        Step::Store(key, bytes) => block_on(map.store(*key, bytes)),
        Step::Erase(key) => block_on(map.erase(*key)),
    }
}

/// What one call did.
#[derive(Debug)]
struct Outcome {
    result: Res,
    calls: Vec<Call>,
    image: Vec<u8>,
    read_only: bool,
    fault: bool,
    /// Read calls (not compared: the cache changes them).
    reads: u32,
}

impl Outcome {
    fn erases(&self) -> usize {
        self.calls
            .iter()
            .filter(|c| matches!(c, Call::Erase(..)))
            .count()
    }
}

fn outcome(map: &mut Map, step: &Step) -> Outcome {
    map.flash().calls.clear();
    let reads = map.flash().reads;
    let result = run(map, step);
    Outcome {
        result,
        calls: core::mem::take(&mut map.flash().calls),
        image: image(map),
        read_only: map.is_read_only(),
        fault: map.storage_fault(),
        reads: map.flash().reads - reads,
    }
}

/// Where two outcomes differ, if they do (short: an image is 20 KiB).
fn differ(cached: &Outcome, plain: &Outcome) -> Option<String> {
    if cached.result != plain.result {
        return Some(format!("results {:?} / {:?}", cached.result, plain.result));
    }
    if (cached.read_only, cached.fault) != (plain.read_only, plain.fault) {
        return Some(format!(
            "latch, fault {:?} / {:?}",
            (cached.read_only, cached.fault),
            (plain.read_only, plain.fault)
        ));
    }
    if let Some(i) = (0..cached.calls.len().max(plain.calls.len()))
        .find(|&i| cached.calls.get(i) != plain.calls.get(i))
    {
        return Some(format!(
            "call {i}: {:?} / {:?}",
            cached.calls.get(i),
            plain.calls.get(i)
        ));
    }
    let at = cached
        .image
        .iter()
        .zip(&plain.image)
        .position(|(a, b)| a != b);
    at.map(|at| format!("image differs at {at:#x}"))
}

/// The same outcome, or (under a fault) both maps latched.
fn agree(cached: &Outcome, plain: &Outcome) -> Option<String> {
    match differ(cached, plain) {
        Some(_) if cached.read_only && plain.read_only => None,
        why => why,
    }
}

type Seen = Option<Vec<(RecordKey, Vec<u8>)>>;

/// The next boot: what it reads (`None`: the map does not open), and the map.
fn boot(image: Vec<u8>, key_cache: bool) -> (Seen, Map) {
    let mut map = map_on(image, key_cache);
    let mut seen = Vec::new();
    let res = block_on(map.load(|k, b| seen.push((k, b.to_vec()))));
    (res.is_ok().then_some(seen), map)
}

/// A deterministic generator for the aged images.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % below
    }
}

/// A map that has collected garbage several times, as a unit ages: every record, then 30 to 59
/// stores of `seed`-chosen lengths, mostly of the system record (one in eight of another), so the
/// records written rarely sit on the oldest pages and collections copy them.
fn aged(seed: u64) -> Vec<u8> {
    let mut rng = Lcg(seed);
    let mut map = map_on(vec![0xFF; LEN], false);
    for (i, key) in RecordKey::ALL.into_iter().enumerate() {
        let len = rng.next(max_record_len(key) / 4) + 1;
        run(&mut map, &Step::Store(key, body(len, i as u8 + 1))).unwrap();
    }
    for i in 0..30 + rng.next(30) {
        let key = match rng.next(8) {
            0 => RecordKey::ALL[rng.next(RecordKey::ALL.len())],
            _ => RecordKey::System,
        };
        let len = rng.next(max_record_len(key)) + 1;
        run(&mut map, &Step::Store(key, body(len, (i % 0x7F) as u8 + 1))).unwrap();
    }
    image(&mut map)
}

/// `aged(seed)` stored on until the next `step` collects garbage.
fn before_collection(seed: u64, step: &Step) -> Vec<u8> {
    let mut image = aged(seed);
    for _ in 0..100 {
        let o = outcome(&mut map_on(image.clone(), false), step);
        o.result.unwrap();
        if o.erases() > 0 {
            return image;
        }
        image = o.image;
    }
    panic!("no collection in 100 stores");
}

/// The calls of the last copy of a collection's `calls` (its header, then its data), as indices
/// for [`RamFlash::drop_calls`] (the map made no write before), and its key; `None` if there is
/// none or it is of `stored`. Dropping them loses that record cleanly, as a copy the crate
/// skipped would (design D17 (c)): the crate then looks for free room by reading the page and
/// writes the stored item where that copy was. A copy dropped before others leaves a hole, which
/// the check refuses.
fn last_copy(calls: &[Call], stored: RecordKey) -> Option<(RecordKey, Range<u32>)> {
    let erase = calls.iter().position(|c| matches!(c, Call::Erase(..)))?;
    let header = (0..erase)
        .rev()
        .find(|&i| match (calls.get(i), calls.get(i + 1)) {
            (Some(Call::Write(at, header)), Some(Call::Write(next, _))) => {
                header.len() == HEADER && *next == at + HEADER as u32
            }
            _ => false,
        })?;
    let Some(Call::Write(_, data)) = calls.get(header + 1) else {
        return None;
    };
    let key = RecordKey::ALL
        .into_iter()
        .find(|k| data.first() == Some(&map_code(*k)))
        .filter(|k| *k != stored)?;
    Some((key, header as u32..erase as u32))
}

/// The index of the first write after the collection's erase (the stored item's header).
fn after_erase(calls: &[Call]) -> u32 {
    let erase = calls
        .iter()
        .rposition(|c| matches!(c, Call::Erase(..)))
        .unwrap();
    erase as u32 + 1
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    let step = (
        0..RecordKey::ALL.len(),
        0..6u8,
        1..=MAX_RECORD_LEN,
        1u8..0x80,
    );
    prop::collection::vec(step, 1..30).prop_map(|steps| {
        steps
            .into_iter()
            .map(|(k, kind, len, fill)| {
                let key = RecordKey::ALL[k];
                if kind == 0 {
                    Step::Erase(key)
                } else {
                    Step::Store(key, body(len.min(max_record_len(key)), fill))
                }
            })
            .collect()
    })
}

/// What [`differential`] saw: collecting stores, the most erases of one call, and the read
/// calls of the collecting stores with and without the key cache.
#[derive(Debug, Default)]
struct DiffSeen {
    collections: usize,
    most_erases: usize,
    reads: (u64, u64),
}

/// Runs `steps` on both maps of `image`: the first difference, or what was seen.
fn differential(image: Vec<u8>, steps: &[Step]) -> Result<DiffSeen, String> {
    let (mut cached, mut plain) = (map_on(image.clone(), true), map_on(image, false));
    let mut seen = DiffSeen::default();
    for (i, step) in steps.iter().enumerate() {
        let (a, b) = (outcome(&mut cached, step), outcome(&mut plain, step));
        if let Some(why) = differ(&a, &b) {
            return Err(format!("step {i} {step:?}: {why}"));
        }
        seen.most_erases = seen.most_erases.max(a.erases());
        if a.erases() > 0 {
            seen.collections += 1;
            seen.reads.0 += u64::from(a.reads);
            seen.reads.1 += u64::from(b.reads);
        }
    }
    Ok(seen)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Design D17 test 1: random stores and erases on aged images, garbage collections included.
    #[test]
    fn scenario_key_cache_changes_no_write(seed in any::<u64>(), steps in steps()) {
        if let Err(why) = differential(aged(seed), &steps) {
            prop_assert!(false, "{}", why);
        }
    }
}

/// Design D17 test 1 on fixed seeds, with the collections counted (`--nocapture`). One store
/// collects at most once in this geometry: after the oldest page is migrated, the new page holds
/// at most the newest item of each kind (under 2.7 KiB) and the item fits; a store that also redoes an
/// interrupted migration erases twice (`a_migration_redone_inside_a_store_runs_the_guard`).
#[test]
fn the_key_cache_changes_no_write_on_fixed_seeds() {
    let mut all = DiffSeen::default();
    for seed in 0..12 {
        let mut rng = Lcg(seed ^ 0x5A5A);
        let steps: Vec<Step> = (0..70)
            .map(|i| {
                let key = RecordKey::ALL[rng.next(RecordKey::ALL.len())];
                Step::Store(
                    key,
                    body(rng.next(max_record_len(key)) + 1, (i % 0x7F) as u8 + 1),
                )
            })
            .collect();
        let seen = differential(aged(seed), &steps).unwrap();
        all.collections += seen.collections;
        all.most_erases = all.most_erases.max(seen.most_erases);
        all.reads = (all.reads.0 + seen.reads.0, all.reads.1 + seen.reads.1);
    }
    println!("{all:?}");
    assert!(all.collections >= 20, "{all:?}");
    assert_eq!(all.most_erases, 1, "{all:?}");
    // The cache is in use: a collecting store reads less with it, the guard's check included
    // (these maps hold little; the aged installer image of `tools/nova-nvs/tests/wear.rs` reads
    // far less).
    assert!(all.reads.0 * 3 < all.reads.1 * 2, "{all:?}");
}

/// Design D17 test 2: a power cut at the start of, and inside, every write and erase of a
/// collecting store, then a reboot and one more store.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn power_cuts_in_a_collecting_store_reboot_the_same() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    let next = Step::Store(RecordKey::User, body(60, 0x33));
    for seed in 0..4 {
        let image = before_collection(seed, &step);
        let calls = outcome(&mut map_on(image.clone(), false), &step).calls;
        let mut before = 0;
        for (i, call) in calls.iter().enumerate() {
            for cut in [before, before + call.bytes() / 2] {
                let run = |key_cache| {
                    let mut map = map_on(image.clone(), key_cache);
                    map.flash().ram.cut_after = Some(cut);
                    let cut = outcome(&mut map, &step);
                    let (seen, mut map) = boot(cut.image.clone(), key_cache);
                    (cut, seen, outcome(&mut map, &next))
                };
                let (a, b) = (run(true), run(false));
                let at = format!("seed {seed}, call {i} {call:?}, cut after {cut} B");
                assert_eq!(differ(&a.0, &b.0), None, "{at}");
                assert_eq!(a.1, b.1, "{at}: boot");
                assert_eq!(differ(&a.2, &b.2), None, "{at}: next store");
                assert!(!a.0.read_only && a.1.is_some(), "{at}: a power cut latched");
            }
            before += call.bytes();
        }
    }
}

/// Design D17 test 2: each write or erase of a collecting store dropped (reported done, not
/// made), or failed, then a reboot.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_dropped_or_failed_call_of_a_collecting_store_gives_the_same_outcome() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    for seed in 0..4 {
        let image = before_collection(seed, &step);
        let calls = outcome(&mut map_on(image.clone(), false), &step)
            .calls
            .len() as u32;
        for i in 0..calls {
            for drop in [true, false] {
                let run = |key_cache| {
                    let mut map = map_on(image.clone(), key_cache);
                    if drop {
                        map.flash().ram.drop_calls = i..i + 1;
                    } else {
                        map.flash().fail_at = Some(i);
                    }
                    let o = outcome(&mut map, &step);
                    let seen = boot(o.image.clone(), key_cache).0;
                    (o, seen)
                };
                let (a, b) = (run(true), run(false));
                let at = format!("seed {seed}, call {i}, drop {drop}");
                assert_eq!(agree(&a.0, &b.0), None, "{at}");
                if differ(&a.0, &b.0).is_none() {
                    assert_eq!(a.1, b.1, "{at}: boot");
                }
            }
        }
    }
}

/// Damage between two calls (design D17 test 2), each followed by a reboot.
#[derive(Clone, Debug)]
enum Damage {
    /// Bit rot.
    Flip { at: usize, bit: u8 },
    /// The next step's power cut after this many bytes.
    Cut(usize),
    /// A page's start marker erased: the state an interrupted erase leaves.
    HalfErased(usize),
    /// A word of an open page written: the copies page whose erase began.
    DirtyOpen(usize),
}

fn damage() -> impl Strategy<Value = Damage> {
    prop_oneof![
        (0..LEN, 0..8u8).prop_map(|(at, bit)| Damage::Flip { at, bit }),
        (0..3 * PAGE).prop_map(Damage::Cut),
        (0..SECTORS).prop_map(Damage::HalfErased),
        (0..SECTORS).prop_map(Damage::DirtyOpen),
    ]
}

fn harm(map: &mut Map, damage: &Damage) {
    let bytes = map.flash().ram.bytes_mut();
    match *damage {
        Damage::Flip { at, bit } => bytes[at] ^= 1 << bit,
        Damage::Cut(_) => {}
        Damage::HalfErased(page) => bytes[page * PAGE..page * PAGE + WORD].fill(0xFF),
        Damage::DirtyOpen(page) => {
            let marked = bytes[page * PAGE..page * PAGE + WORD]
                .iter()
                .any(|&b| b != 0xFF);
            if !marked {
                bytes[page * PAGE + PAGE / 2] = 0x5A;
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Design D17 test 2: damage between calls (bit flips, torn and unfinished items from cuts,
    /// half-erased pages, written open pages), each followed by a reboot of both maps.
    #[test]
    #[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
    fn damage_between_calls_gives_the_same_outcome(
        seed in any::<u64>(),
        steps in steps(),
        damages in prop::collection::vec((0..30usize, damage()), 1..4),
    ) {
        let start = aged(seed);
        let (mut cached, mut plain) = (map_on(start.clone(), true), map_on(start, false));
        for (i, step) in steps.iter().enumerate() {
            let mut cut = None;
            for (_, d) in damages.iter().filter(|(at, _)| *at == i) {
                harm(&mut cached, d);
                harm(&mut plain, d);
                if let Damage::Cut(after) = d {
                    cut = Some(*after);
                }
                let (a, b) = (boot(image(&mut cached), true), boot(image(&mut plain), false));
                prop_assert_eq!(&a.0, &b.0, "step {} {:?}: boot", i, d);
                (cached, plain) = (a.1, b.1);
            }
            cached.flash().ram.cut_after = cut;
            plain.flash().ram.cut_after = cut;
            let (a, b) = (outcome(&mut cached, step), outcome(&mut plain, step));
            prop_assert!(agree(&a, &b).is_none(), "step {} {:?}: {:?}", i, step, agree(&a, &b));
            if cut.is_some() {
                let (a, b) = (boot(a.image, true), boot(b.image, false));
                prop_assert_eq!(&a.0, &b.0, "step {}: boot after the cut", i);
                (cached, plain) = (a.1, b.1);
            }
        }
    }
}

/// Design D17 test 3: a store on an interrupted migration (cut between two copies): the crate
/// finds `Corrupted`, its repair erases the copies page, copies again and erases the source,
/// then it stores; the same with and without the key cache, and the guard runs (the repair
/// erased).
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_migration_redone_inside_a_store_runs_the_guard() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    let next = Step::Store(RecordKey::User, body(60, 0x33));
    let mut redone = 0;
    for seed in 0..8 {
        let image = before_collection(seed, &step);
        let calls = outcome(&mut map_on(image.clone(), false), &step).calls;
        let erase = calls
            .iter()
            .position(|c| matches!(c, Call::Erase(..)))
            .unwrap();
        // The second copy's header: the cut leaves one copy made, the others not.
        let headers: Vec<usize> = (0..erase)
            .filter(|&i| matches!(&calls[i], Call::Write(_, b) if b.len() == HEADER))
            .collect();
        let Some(&second) = headers.get(1) else {
            continue;
        };
        let cut: usize = calls[..second].iter().map(Call::bytes).sum();
        let mut map = map_on(image, false);
        map.flash().ram.cut_after = Some(cut);
        let cut = outcome(&mut map, &step);
        assert!(cut.result.is_err());

        let (seen, mut cached) = boot(cut.image.clone(), true);
        let (plain_seen, mut plain) = boot(cut.image, false);
        assert!(
            seen.is_some(),
            "seed {seed}: an interrupted migration latched"
        );
        assert_eq!(seen, plain_seen);
        let (a, b) = (outcome(&mut cached, &next), outcome(&mut plain, &next));
        assert_eq!(differ(&a, &b), None, "seed {seed}");
        assert_eq!(a.result, Ok(()), "seed {seed}");
        if a.erases() >= 2 {
            redone += 1;
            assert_eq!(cached.collection_checks(), 1, "seed {seed}");
            assert!(!a.read_only && !a.fault, "seed {seed}");
        }
    }
    assert!(redone > 0, "no store redid a migration");
}

/// Design D17 test 4: more distinct key bytes than the cache's 5 slots. The check admits items
/// of key bytes no record uses (written by the crate itself here), so evictions happen.
#[test]
fn more_key_bytes_than_cache_slots_change_no_write() {
    let mut ram = RamFlash::new(vec![0xFF; LEN]);
    block_on(async {
        let config = MapConfig::new(0..LEN as u32);
        let mut raw = MapStorage::<u8, _, _>::new(&mut ram, config, Cache::new_uncached());
        let mut buf = [0u8; DATA_BUFFER_LEN];
        for code in [0x30u8, 0x50, 0xA0] {
            let value = [code, 0, 0, 0x00];
            raw.store_item(&mut buf, &code, &&value[..]).await.unwrap();
        }
    });
    let mut map = map_on(ram.into_inner(), false);
    for (i, key) in RecordKey::ALL.into_iter().enumerate() {
        let len = max_record_len(key).min(100);
        run(&mut map, &Step::Store(key, body(len, i as u8 + 1))).unwrap();
    }
    let steps: Vec<Step> = (0..150)
        .map(|i| {
            let key = [RecordKey::Mqtt, RecordKey::System][i % 2];
            Step::Store(key, body(300 + i, (i % 0x7F) as u8 + 1))
        })
        .collect();
    let image = image(&mut map);
    let mut plain = map_on(image.clone(), false);
    let collections = steps
        .iter()
        .filter(|s| outcome(&mut plain, s).erases() > 0)
        .count();
    assert!(collections >= 5, "{collections}");
    assert!(!plain.is_read_only());
    // The collections copied the foreign items along: the crate looked their keys up too.
    let mut ram = RamFlash::new(plain.flash().ram.bytes().to_vec());
    block_on(async {
        let config = MapConfig::new(0..LEN as u32);
        let mut raw = MapStorage::<u8, _, _>::new(&mut ram, config, Cache::new_uncached());
        let mut buf = [0u8; DATA_BUFFER_LEN];
        for code in [0x30u8, 0x50, 0xA0] {
            let value = raw.fetch_item::<&[u8]>(&mut buf, &code).await.unwrap();
            assert_eq!(value, Some(&[code, 0, 0, 0x00][..]));
        }
    });
    differential(image, &steps).unwrap();
}

/// The newest item of the map: its address and data length (the last item of the partially
/// open page).
fn newest_item(image: &[u8]) -> (usize, usize) {
    let marked = |at: usize| {
        image[at..at + WORD]
            .iter()
            .map(|b| b.count_zeros())
            .sum::<u32>()
            >= 4
    };
    let page = (0..SECTORS)
        .find(|&p| marked(p * PAGE) && !marked(p * PAGE + PAGE - WORD))
        .unwrap();
    let (mut at, mut last) = (page * PAGE + WORD, None);
    while image[at..at + HEADER].iter().any(|&b| b != 0xFF) {
        let len = usize::from(u16::from_le_bytes([image[at + 4], image[at + 5]]));
        last = Some((at, len));
        at += HEADER + len.next_multiple_of(WORD);
    }
    last.unwrap()
}

/// Design D17 test 5: in one boot, stores alternate with what writes the map past the crate
/// (a damaged newest item neutralized and poisoned, an erase of a written open page) and with
/// writes outside the map (`otadata`); with and without the key cache, the same.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn scenario_repairs_between_stores_reach_no_crate_cache() {
    let mut flash = aged(7);
    flash.extend([0xFF; 2 * PAGE]);
    let (mut cached, mut plain) = (map_on(flash.clone(), true), map_on(flash, false));
    let both = |cached: &mut Map, plain: &mut Map, what: &dyn Fn(&mut Map)| {
        what(cached);
        what(plain);
    };
    let store = |cached: &mut Map, plain: &mut Map, key, len, fill| {
        let step = Step::Store(key, body(len, fill));
        let (a, b) = (outcome(cached, &step), outcome(plain, &step));
        assert_eq!(differ(&a, &b), None, "{step:?}");
        assert_eq!(a.result, Ok(()));
        a
    };
    for round in 0..6u8 {
        store(&mut cached, &mut plain, RecordKey::User, 300, round + 1);
        // Damage after a write in the newest item's data: neutralized and poisoned next store.
        both(&mut cached, &mut plain, &|map| {
            let (at, _) = newest_item(&image(map));
            map.flash().ram.bytes_mut()[at + HEADER + 1] ^= 0x10;
        });
        store(&mut cached, &mut plain, RecordKey::System, 200, round + 2);
        // `otadata`, past the map.
        both(&mut cached, &mut plain, &|map| {
            let mut otadata = map.outside();
            block_on(otadata.erase(LEN as u32, (LEN + PAGE) as u32)).unwrap();
            block_on(otadata.write(LEN as u32, &[round; 32])).unwrap();
        });
        store(
            &mut cached,
            &mut plain,
            RecordKey::Installer,
            100,
            round + 3,
        );
        // A word written in the open page after the partially open one: erased before the next
        // store.
        both(&mut cached, &mut plain, &|map| {
            let image = image(map);
            let (at, _) = newest_item(&image);
            let after = (at / PAGE + 1) % SECTORS;
            if image[after * PAGE..(after + 1) * PAGE]
                .iter()
                .all(|&b| b == 0xFF)
            {
                map.flash().ram.bytes_mut()[after * PAGE + PAGE / 2] = 0x5A;
            }
        });
        let o = store(
            &mut cached,
            &mut plain,
            RecordKey::Credentials,
            80,
            round + 4,
        );
        assert!(!o.read_only);
    }
}

/// The items of the page at `page` of `image`: address and bytes (header and padded data).
fn page_items(image: &[u8], page: usize) -> Vec<(usize, Vec<u8>)> {
    let (mut at, end, mut items) = (page * PAGE + WORD, (page + 1) * PAGE - WORD, Vec::new());
    while at + HEADER <= end && image[at..at + HEADER].iter().any(|&b| b != 0xFF) {
        let len = usize::from(u16::from_le_bytes([image[at + 4], image[at + 5]]));
        let span = HEADER + len.next_multiple_of(WORD);
        items.push((at, image[at..at + span].to_vec()));
        at += span;
    }
    items
}

/// The records of [`regression_case`] but the system record: each one's current body, and the
/// older body of the same length it had before.
fn regression_records() -> [(RecordKey, Vec<u8>, Vec<u8>); 6] {
    [
        (RecordKey::User, body(30, 0x12), body(30, 0x11)),
        (RecordKey::Installer, body(40, 0x22), body(40, 0x21)),
        (RecordKey::Rfid, body(100, 0x33), body(100, 0x32)),
        (RecordKey::InputToken, body(38, 0x66), body(38, 0x65)),
        (RecordKey::Credentials, body(70, 0x44), body(70, 0x43)),
        (RecordKey::Provisioning, body(20, 0x55), body(20, 0x54)),
    ]
}

/// What the next boot of a [`regression_case`] of `regressed` should read: every record as
/// stored (the system record as the collecting step wrote it), `regressed` as `read_as`.
fn regression_seen(regressed: RecordKey, read_as: Vec<u8>) -> Vec<(RecordKey, Vec<u8>)> {
    let mut seen: Vec<(RecordKey, Vec<u8>)> = regression_records()
        .into_iter()
        .map(|(key, current, _)| {
            (
                key,
                if key == regressed {
                    read_as.clone()
                } else {
                    current
                },
            )
        })
        .collect();
    seen.push((RecordKey::System, body(400, 0x67)));
    sorted(seen)
}

/// `seen` in the order of `RecordKey::ALL`.
fn sorted(mut seen: Vec<(RecordKey, Vec<u8>)>) -> Vec<(RecordKey, Vec<u8>)> {
    seen.sort_by_key(|(k, _)| RecordKey::ALL.iter().position(|a| a == k));
    seen
}

/// A collecting `step` (a system store) whose source page holds two items of `regressed` of the
/// same length, the newer one the record's newest; the bytes of both items (the newer, then the
/// older).
fn regression_case(regressed: RecordKey) -> (Vec<u8>, Step, Vec<u8>, Vec<u8>) {
    let mut map = map_on(vec![0xFF; LEN], false);
    let records = regression_records();
    let older = records.iter().filter(|(k, _, _)| *k == regressed);
    let current = records.iter().map(|(k, body, _)| (k, body));
    for (key, value) in older.map(|(k, _, old)| (k, old)).chain(current) {
        run(&mut map, &Step::Store(*key, value.clone())).unwrap();
    }
    // The collecting store's value is new: its read-back tells it from the previous one.
    let step = Step::Store(RecordKey::System, body(400, 0x67));
    let image = loop {
        let image = image(&mut map);
        let o = outcome(&mut map_on(image.clone(), false), &step);
        if o.erases() > 0 {
            assert!(o.calls.contains(&Call::Erase(0, PAGE as u32)));
            break image;
        }
        run(&mut map, &Step::Store(RecordKey::System, body(400, 0x66))).unwrap();
    };
    let items: Vec<Vec<u8>> = page_items(&image, 0)
        .into_iter()
        .map(|(_, item)| item)
        .filter(|item| item.get(HEADER) == Some(&map_code(regressed)))
        .collect();
    let [old, new] = <[Vec<u8>; 2]>::try_from(items).unwrap();
    (image, step, new, old)
}

/// Design D17 test 6: a collection whose copy of another record is lost (its writes reported
/// done, not made): the store itself reads back, so it is reported stored, and the map latches
/// with the storage fault. After a reboot the lost record reads as missing (the residual: it
/// was gone before the latch).
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn scenario_collection_that_loses_a_record_latches() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    let mut tried = 0;
    for seed in 0..6 {
        let image = before_collection(seed, &step);
        let calls = outcome(&mut map_on(image.clone(), false), &step).calls;
        let Some((lost, copy)) = last_copy(&calls, RecordKey::Installer) else {
            continue;
        };
        tried += 1;
        for key_cache in [true, false] {
            let mut map = map_on(image.clone(), key_cache);
            map.flash().ram.drop_calls = copy.clone();
            let o = outcome(&mut map, &step);
            let at = format!("seed {seed}, {lost:?} lost, key cache {key_cache}");
            assert_eq!(o.result, Ok(()), "{at}");
            assert!(o.read_only && o.fault, "{at}: not latched");
            assert_eq!(run(&mut map, &step), Err(MapError::ReadOnly), "{at}");
            let seen = boot(o.image, key_cache).0.unwrap();
            assert!(seen.iter().all(|(k, _)| *k != lost), "{at}: {seen:?}");
            assert!(
                seen.contains(&(RecordKey::Installer, body(120, 0x21))),
                "{at}"
            );
        }
    }
    assert!(tried > 0);
}

/// A collecting store of [`regression_case`] of `regressed` with its copy swapped for the older
/// item: stored, latched with the fault; what the next boot reads.
fn regressed(regressed: RecordKey, key_cache: bool) -> Vec<(RecordKey, Vec<u8>)> {
    let (image, step, new, old) = regression_case(regressed);
    let mut map = map_on(image, key_cache);
    map.flash().swap = Some(Swap {
        new,
        old,
        at: None,
        done: false,
    });
    let o = outcome(&mut map, &step);
    let at = format!("{regressed:?}, key cache {key_cache}");
    assert!(
        map.flash().swap.as_ref().unwrap().at.is_some(),
        "{at}: no copy swapped"
    );
    assert_eq!(o.result, Ok(()), "{at}");
    assert!(o.read_only && o.fault, "{at}: not latched");
    sorted(boot(o.image, key_cache).0.unwrap())
}

/// Design D17 test 6, the value-regression oracle: a collection that ends with an older version
/// of another record as its newest (a test hook writes the older item over the copy) fails the
/// guard, which compares values, not presence. The guard neutralizes the user, installer, RFID and
/// input token records (owner decision 2026-12-13): after a reboot such a record reads as unreadable (its
/// fail-safe), never as the older value, and every other record, the one just stored included,
/// reads as written.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_collection_that_brings_an_older_value_back_latches() {
    for (key, _, _) in regression_records().into_iter().take(4) {
        for key_cache in [true, false] {
            assert_eq!(
                regressed(key, key_cache),
                regression_seen(key, vec![]),
                "{key:?}"
            );
        }
    }
}

/// Design D17, owner decision 2026-12-13: a regression of the credentials or the provisioning
/// record is not neutralized (unreadable credentials need a physical erase, an unreadable
/// provisioning record brings back the default AP password). The record keeps the older value,
/// under the latch and its warning; nothing else changes.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_regression_of_credentials_or_provisioning_keeps_the_older_value_latched() {
    for (key, _, older) in regression_records().into_iter().skip(4) {
        for key_cache in [true, false] {
            assert_eq!(
                regressed(key, key_cache),
                regression_seen(key, older.clone()),
                "{key:?}"
            );
        }
    }
}

/// Design D17 test 6: the guard also runs when the store ends in an error, and a loss then is
/// `Corrupted` (latched), not the error: the next store must not tombstone the lost record.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_collection_loss_on_an_error_exit_latches() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    for seed in 0..6 {
        let image = before_collection(seed, &step);
        let calls = outcome(&mut map_on(image.clone(), false), &step).calls;
        let Some((_, copy)) = last_copy(&calls, RecordKey::Installer) else {
            continue;
        };
        for key_cache in [true, false] {
            let mut map = map_on(image.clone(), key_cache);
            map.flash().ram.drop_calls = copy.clone();
            map.flash().fail_at = Some(after_erase(&calls));
            let o = outcome(&mut map, &step);
            let at = format!("seed {seed}, key cache {key_cache}");
            assert_eq!(o.result, Err(MapError::Corrupted), "{at}");
            assert!(o.read_only && o.fault, "{at}");
        }
        // Without the loss, the same failed write is a plain flash error, not latched.
        let mut map = map_on(image, true);
        map.flash().fail_at = Some(after_erase(&calls));
        let o = outcome(&mut map, &step);
        assert_eq!(o.result, Err(MapError::Flash(RamFlashError::Injected)));
        assert!(!o.read_only && !o.fault);
        return;
    }
    panic!("no collection copied another record");
}

/// Design D17 test 6: the guard fails and the stored record does not read back either: the
/// store is `Corrupted`, not stored.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_failed_guard_with_a_store_that_does_not_read_back_is_corrupted() {
    let (image, step, new, old) = regression_case(RecordKey::User);
    let calls = outcome(&mut map_on(image.clone(), false), &step).calls;
    let stored = after_erase(&calls)..calls.len() as u32;
    for key_cache in [true, false] {
        let mut map = map_on(image.clone(), key_cache);
        map.flash().swap = Some(Swap {
            new: new.clone(),
            old: old.clone(),
            at: None,
            done: false,
        });
        map.flash().ram.drop_calls = stored.clone();
        let o = outcome(&mut map, &step);
        assert_eq!(o.result, Err(MapError::Corrupted), "key cache {key_cache}");
        assert!(o.read_only && o.fault, "key cache {key_cache}");
    }
}

/// Design D17: a collection whose copy before the last is lost leaves a hole the crate's next
/// copy does not fill; the guard's check finds the map corrupted, so nothing is vouched for: the
/// store is `Corrupted` (not read back as stored), latched, with the storage fault, and the next
/// boot does not open the map (every record unreadable, design D7).
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_collection_that_leaves_the_map_unsound_is_corrupted() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    let mut cases = 0;
    for seed in 0..40 {
        let image = before_collection(seed, &step);
        let calls = outcome(&mut map_on(image.clone(), false), &step).calls;
        let Some((_, last)) = last_copy(&calls, RecordKey::Installer) else {
            continue;
        };
        // The copy before the last one: from the first copy header to the last copy.
        let Some(first) = (2..last.start).find(
            |&i| matches!(&calls[i as usize], Call::Write(_, header) if header.len() == HEADER),
        ) else {
            continue;
        };
        if first == last.start {
            continue;
        }
        // The crate then stores its item in the hole: smaller than that item, the two overlap
        // (the guard finds a changed map, the same latch); large enough, a gap stays.
        let at = |i: u32| match &calls[i as usize] {
            Call::Write(at, _) | Call::Erase(at, _) => *at,
        };
        if at(last.start) - at(first) <= 8 + 208 {
            continue;
        }
        for key_cache in [true, false] {
            let mut map = map_on(image.clone(), key_cache);
            map.flash().ram.drop_calls = first..last.start;
            let o = outcome(&mut map, &step);
            let at = format!("seed {seed}, key cache {key_cache}");
            assert_eq!(o.result, Err(MapError::Corrupted), "{at}");
            assert!(o.read_only && o.fault, "{at}");
            assert_eq!(boot(o.image, key_cache).0, None, "{at}");
        }
        cases += 1;
    }
    assert!(cases > 0, "no collection made two copies");
}

/// Design D17 (a read refused during the guard, the firmware's `ParkedFlash` timeout, design
/// D7): the guard's check is tried again, so a few refusals after the collection's erase cost a
/// flash error at most, never the latch; reads refused for good leave nothing vouched for: the
/// map latches with the fault and the store keeps its own outcome (here the crate's copy read
/// failed: a flash error, the item not written).
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn refused_reads_in_the_guard_latch_only_when_they_last() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    let image = before_collection(1, &step);
    for (refused, latched) in [(1, false), (2, false), (3, false), (u32::MAX, true)] {
        for key_cache in [true, false] {
            let mut map = map_on(image.clone(), key_cache);
            map.flash().refused_reads_after_erase = refused;
            let o = outcome(&mut map, &step);
            let at = format!("{refused} refused, key cache {key_cache}: {:?}", o.result);
            assert_eq!((o.read_only, o.fault), (latched, latched), "{at}");
            if latched {
                assert_eq!(
                    o.result,
                    Err(MapError::Flash(RamFlashError::Injected)),
                    "{at}"
                );
            } else {
                map.flash().refused_reads_after_erase = 0;
                assert_eq!(run(&mut map, &step), Ok(()), "{at}");
                let seen = boot(map.flash().ram.bytes().to_vec(), key_cache).0.unwrap();
                assert_eq!(seen.len(), RecordKey::ALL.len(), "{at}: {seen:?}");
            }
        }
    }
}

/// The m1-config D5 backend contract ("failed" only while the old record is intact), design
/// D17: reads refused for good once `step`'s last write is made (core 1 stopped answering). The
/// store is reported stored, the map latched with the storage fault, and the next boot reads
/// what `expect` says, `step`'s record as written.
fn refused_after_the_write(image: Vec<u8>, step: &Step, swap: Option<(Vec<u8>, Vec<u8>)>) -> Seen {
    let mut seen = None;
    for key_cache in [true, false] {
        let with_swap = |map: &mut Map| {
            map.flash().swap = swap.clone().map(|(new, old)| Swap {
                new,
                old,
                at: None,
                done: false,
            });
        };
        let mut map = map_on(image.clone(), key_cache);
        with_swap(&mut map);
        let written = outcome(&mut map, step).calls.len() as u32;
        let mut map = map_on(image.clone(), key_cache);
        with_swap(&mut map);
        map.flash().refuse_reads_from = Some((written, u32::MAX));
        let o = outcome(&mut map, step);
        let at = format!("key cache {key_cache}");
        assert_eq!(o.calls.len() as u32, written, "{at}");
        assert_eq!(o.result, Ok(()), "{at}");
        assert!(o.read_only && o.fault, "{at}: not latched");
        let now = boot(o.image, key_cache).0;
        assert!(seen.is_none() || seen == Some(now.clone()), "{at}");
        seen = Some(now);
    }
    seen.flatten()
}

/// A plain store whose read-back is refused for good after its write.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_store_whose_read_back_is_refused_is_stored_and_latched() {
    let image = aged(3);
    let step = Step::Store(RecordKey::Installer, body(120, 0x23));
    assert_eq!(outcome(&mut map_on(image.clone(), true), &step).erases(), 0);
    let seen = refused_after_the_write(image.clone(), &step, None).unwrap();
    assert!(
        seen.contains(&(RecordKey::Installer, body(120, 0x23))),
        "{seen:?}"
    );
    // Refused a few times only: the read-back is tried again, nothing latches.
    let written = outcome(&mut map_on(image.clone(), true), &step).calls.len() as u32;
    for refused in 1..3 {
        let mut map = map_on(image.clone(), true);
        map.flash().refuse_reads_from = Some((written, refused));
        let o = outcome(&mut map, &step);
        assert_eq!(o.result, Ok(()), "{refused} refused");
        assert!(!o.read_only && !o.fault, "{refused} refused: latched");
    }
}

/// A collecting store whose guard cannot read (the installer raise of the safety review: 16 A
/// in RAM, 32 A applied by the next boot, before this fix).
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_collecting_store_whose_guard_cannot_read_is_stored_and_latched() {
    let step = Step::Store(RecordKey::Installer, body(120, 0x21));
    let image = before_collection(1, &step);
    let seen = refused_after_the_write(image, &step, None).unwrap();
    assert!(
        seen.contains(&(RecordKey::Installer, body(120, 0x21))),
        "{seen:?}"
    );
    assert_eq!(seen.len(), RecordKey::ALL.len(), "{seen:?}");
}

/// A collection that brought an older value back, then the read-back refused: stored and
/// latched, the regressed record neutralized (unreadable at the next boot).
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn a_regression_whose_read_back_is_refused_is_stored_and_latched() {
    let (image, step, new, old) = regression_case(RecordKey::User);
    let seen = refused_after_the_write(image, &step, Some((new, old))).unwrap();
    assert_eq!(sorted(seen), regression_seen(RecordKey::User, vec![]));
}

/// Design D17 residual, pinned so that a fix shows here: a power cut inside the one-word write
/// that neutralizes a regressed record leaves its CRC neither valid nor 0, a damaged item that is
/// not the tail of the newest page (the stored item follows it). The next boot's check finds the
/// map corrupted: every record unreadable. It needs a detected regression and a cut in that
/// window.
#[test]
#[cfg_attr(feature = "crate-cache-asserts", ignore = "fault injection")]
fn residual_a_cut_inside_a_neutralization_leaves_the_map_unreadable() {
    let (image, step, new, old) = regression_case(RecordKey::User);
    let swap = || Swap {
        new: new.clone(),
        old: old.clone(),
        at: None,
        done: false,
    };
    let mut map = map_on(image.clone(), true);
    map.flash().swap = Some(swap());
    let calls = outcome(&mut map, &step).calls;
    let Some((Call::Write(_, last), before)) = calls.split_last() else {
        panic!("no neutralization write");
    };
    assert_eq!(
        last,
        &vec![0; WORD],
        "the last write is not the neutralization"
    );
    let before: usize = before.iter().map(Call::bytes).sum();
    for cut in [0, WORD / 2, WORD] {
        let mut map = map_on(image.clone(), true);
        map.flash().swap = Some(swap());
        map.flash().ram.cut_after = Some(before + cut);
        let o = outcome(&mut map, &step);
        let seen = boot(o.image, true).0;
        match cut {
            0 => assert!(seen.is_some_and(|s| s.contains(&(RecordKey::User, body(30, 0x11))))),
            c if c == WORD => assert_eq!(
                seen.map(sorted),
                Some(regression_seen(RecordKey::User, vec![]))
            ),
            _ => assert_eq!(seen, None, "cut after {cut} B of the neutralization"),
        }
    }
}
