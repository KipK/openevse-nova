//! The map's read cache (change `m1-firmware-integration` design D7, the remedy of the task 9.4
//! gate): it changes no result and no flash byte, whatever heap it is given, and a collecting
//! store reads the flash a few dozen times instead of tens of thousands. L1, on `RamFlash`.
use core::cell::Cell;
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{RecordKey, NVS_SECTOR_SIZE};
use nvs_map::{CacheAdmit, MapError, RamFlash, RamFlashError, RecordMap, CACHE_LINE};
use proptest::prelude::*;

const LEN: usize = 5 * NVS_SECTOR_SIZE;

type Map = RecordMap<RamFlash<Vec<u8>>>;

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn map_on(bytes: Vec<u8>, admit: CacheAdmit) -> Map {
    let mut map = RecordMap::new(RamFlash::new(bytes), 0..LEN as u32).unwrap();
    map.set_cache_admit(admit);
    map
}

fn never(_held: usize, _more: usize) -> bool {
    false
}

/// At most `N` lines (the table of line headers always admitted).
fn lines<const N: usize>(held: usize, more: usize) -> bool {
    more != CACHE_LINE || held + more <= N * CACHE_LINE
}

thread_local! {
    static ASKS: Cell<u32> = const { Cell::new(0) };
}

/// Refuses every other ask: a heap that comes and goes (refusals are asked again later).
fn every_other(_held: usize, _more: usize) -> bool {
    ASKS.with(|asks| {
        asks.set(asks.get().wrapping_add(1));
        asks.get().is_multiple_of(2)
    })
}

/// No cache at all, then one line (every read evicts), three, the whole map, and a heap that
/// refuses every other ask.
const ADMITS: [CacheAdmit; 5] = [never, lines::<1>, lines::<3>, nvs_map::always, every_other];

type Outcome = Result<(), MapError<RamFlashError>>;

#[derive(Clone, Debug)]
enum Step {
    Store(usize, Vec<u8>),
    Erase(usize),
    /// Flip bits of one flash byte (damage between two calls).
    Damage(usize, u8),
    /// A store cut by a power cut after this many more bytes, then a reboot (a new map).
    CutStore(usize, Vec<u8>, usize),
    Load,
}

/// `damage`: in one step of 40 or so, a few bits of the map flipped between two calls.
fn step(damage: u32) -> impl Strategy<Value = Step> {
    prop_oneof![
        40 => record().prop_map(|(k, v)| Step::Store(k, v)),
        4 => (0..RecordKey::ALL.len()).prop_map(Step::Erase),
        damage => (0..LEN, 1u8..=255).prop_map(|(at, m)| Step::Damage(at, m)),
        2 => (record(), 0usize..9000).prop_map(|((k, v), n)| Step::CutStore(k, v, n)),
        4 => Just(Step::Load),
    ]
}

/// A record of a random kind and its body, no longer than the limit of the kind.
fn record() -> impl Strategy<Value = (usize, Vec<u8>)> {
    (0..RecordKey::ALL.len(), value()).prop_map(|(k, mut v)| {
        v.truncate(config::max_record_len(RecordKey::ALL[k]));
        (k, v)
    })
}

/// A record body: never empty, never starting with a zero byte (a record envelope).
fn value() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(1u8..=255, 1..=config::MAX_RECORD_LEN)
}

/// Every call's outcome, every record a load gave, and the flash at the end.
fn run(steps: &[Step], admit: CacheAdmit) -> (Vec<String>, Vec<u8>) {
    let mut map = map_on(vec![0xFF; LEN], admit);
    let mut log = Vec::new();
    let mut erases = 0;
    for s in steps {
        match s {
            Step::Store(k, v) => {
                let r: Outcome = block_on(map.store(RecordKey::ALL[*k], v));
                log.push(format!("store {r:?}"));
            }
            Step::Erase(k) => {
                let r: Outcome = block_on(map.erase(RecordKey::ALL[*k]));
                log.push(format!("erase {r:?}"));
            }
            Step::Damage(at, m) => map.flash().bytes_mut()[*at] ^= m,
            Step::CutStore(k, v, n) => {
                map.flash().cut_after = Some(*n);
                let r: Outcome = block_on(map.store(RecordKey::ALL[*k], v));
                log.push(format!("cut store {r:?}"));
                erases += map.flash().stats().erases;
                map = map_on(map.flash().bytes().to_vec(), admit);
            }
            Step::Load => {
                let mut seen = Vec::new();
                let r: Outcome = block_on(map.load(|k, b| seen.push((k, b.to_vec()))));
                log.push(format!(
                    "load {r:?} {seen:?} read-only {}",
                    map.is_read_only()
                ));
            }
        }
    }
    erases += map.flash().stats().erases;
    log.push(format!("erases {erases}"));
    (log, map.flash().bytes().to_vec())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// The cache is invisible: stores (garbage collections included), erases, loads and power
    /// cuts with a reboot give the same outcomes, the same records and the same flash bytes with
    /// no cache, one line, three lines and the whole map cached.
    #[test]
    fn the_read_cache_changes_no_outcome_and_no_byte(steps in prop::collection::vec(step(0), 1..200)) {
        let reference = run(&steps, never);
        for admit in &ADMITS[1..] {
            prop_assert_eq!(&run(&steps, *admit), &reference);
        }
    }

    /// The same with damage between two calls (bit rot, a cut elsewhere): the latch, the
    /// unreadable records and the repairs are the same with and without the cache.
    #[test]
    fn the_read_cache_changes_nothing_on_a_damaged_map(steps in prop::collection::vec(step(1), 1..200)) {
        let reference = run(&steps, never);
        for admit in &ADMITS[1..] {
            prop_assert_eq!(&run(&steps, *admit), &reference);
        }
    }
}

/// The image just before a store that collects garbage, the key and value of that store.
fn before_collection() -> (Vec<u8>, RecordKey, Vec<u8>) {
    let mut map = map_on(vec![0xFF; LEN], never);
    block_on(map.store(RecordKey::Installer, &[0x22; 40])).unwrap();
    block_on(map.store(RecordKey::Credentials, &[0x44; 70])).unwrap();
    for i in 0u32.. {
        let image = map.flash().bytes().to_vec();
        let erases = map.flash().stats().erases;
        let value = [(i % 250 + 1) as u8; 13];
        block_on(map.store(RecordKey::User, &value)).unwrap();
        if map.flash().stats().erases > erases {
            return (image, RecordKey::User, value.to_vec());
        }
    }
    unreachable!()
}

/// Regression, task 9.4 (L3: a collecting store took 3.3 s, 70,001 read calls each holding
/// core 1): with the cache a collecting store reads each line of the map about once, a few
/// dozen flash reads, against thousands without it (51,424 before the crate's key cache of
/// design D17, 7,979 since, the collection guard's check included; 9,183 with the sixth key,
/// `Energy`, of change `m2-phases-energy-meter`).
#[test]
fn a_collecting_store_reads_the_flash_a_few_dozen_times() {
    let (image, key, value) = before_collection();
    let reads = |admit: CacheAdmit| {
        let mut map = map_on(image.clone(), admit);
        block_on(map.load(|_, _| {})).unwrap();
        let before = map.flash().stats();
        block_on(map.store(key, &value)).unwrap();
        let after = map.flash().stats();
        assert_eq!(after.erases - before.erases, 1, "the store collects");
        after.reads - before.reads
    };
    let (uncached, cached) = (reads(never), reads(nvs_map::always));
    println!("collecting store: {uncached} flash reads uncached, {cached} cached");
    assert!(uncached > 5_000, "{uncached}");
    assert!(cached <= 64, "{cached}");
}

thread_local! {
    static REFUSE_FIRST: Cell<u32> = const { Cell::new(0) };
}

/// Refuses its first `REFUSE_FIRST` asks, then admits every one: a short heap dip.
fn after_a_dip(_held: usize, _more: usize) -> bool {
    REFUSE_FIRST.with(|left| {
        let refuse = left.get() > 0;
        left.set(left.get().saturating_sub(1));
        !refuse
    })
}

/// Safety review of task 9.4: a refusal holds the asks back for `CACHE_RETRY_READS` reads, not
/// for the rest of the call, so a short heap dip at the start of a collecting store still leaves
/// it a cache (a few hundred more reads), where a latch until the end of the call would leave
/// it uncached (tens of thousands).
#[test]
fn a_collecting_store_asks_for_heap_again_after_a_refusal() {
    let (image, key, value) = before_collection();
    let reads = |refusals: u32| {
        REFUSE_FIRST.with(|left| left.set(refusals));
        let mut map = map_on(image.clone(), after_a_dip);
        block_on(map.load(|_, _| {})).unwrap();
        REFUSE_FIRST.with(|left| left.set(refusals));
        let before = map.flash().stats();
        block_on(map.store(key, &value)).unwrap();
        map.flash().stats().reads - before.reads
    };
    let (whole, one, three) = (reads(0), reads(1), reads(3));
    println!("collecting store after a dip: {whole} reads, {one} after 1 refusal, {three} after 3");
    // Measured 54, 310 and 822 (49, 299 and 811 before the collection guard of design D17);
    // with a refusal latched until the end of the call, 51,424 for both before the key cache.
    assert!(
        whole <= 64 && one <= 1_200 && three <= 1_200,
        "{whole} {one} {three}"
    );
}

/// Polls `f` to completion on a waker that records its wakes; returns the output and how many
/// times it was pending. Each pending poll must have woken the task first (else an executor
/// would never poll it again).
fn run_yielding<F: Future>(f: F) -> (F::Output, u32) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::task::Wake;
    struct Flag(AtomicBool);
    impl Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    let flag = Arc::new(Flag(AtomicBool::new(false)));
    let waker = Waker::from(flag.clone());
    let mut f = pin!(f);
    let mut pending = 0;
    loop {
        match f.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(v) => return (v, pending),
            Poll::Pending => {
                assert!(
                    flag.0.swap(false, Ordering::SeqCst),
                    "pending without a wake"
                );
                pending += 1;
            }
        }
    }
}

thread_local! {
    static TICKS: Cell<u32> = const { Cell::new(0) };
}

/// A clock that advances 1 µs each time it is read: the map's run time is its clock reads.
fn ticking() -> u32 {
    TICKS.with(|t| {
        t.set(t.get().wrapping_add(1));
        t.get()
    })
}

/// A clock that never moves: only the hard bound of reads makes the map yield.
fn stopped() -> u32 {
    7
}

/// With yields on, a collecting store returns `Pending` (woken) once it has run the budget since
/// its last await, and writes the same bytes as without; with them off (the default) it never
/// pends. A clock that never moves still gets a yield every `CACHE_YIELD_MAX_READS` reads.
#[test]
fn a_collecting_store_yields_by_run_time_and_changes_nothing() {
    let (image, key, value) = before_collection();
    let store = |budget_us: u32, clock: nvs_map::CacheClock| {
        let mut map = map_on(image.clone(), nvs_map::always);
        map.set_cache_yield(budget_us, clock);
        let (res, pending) = run_yielding(map.store(key, &value));
        res.unwrap();
        (pending, map.flash().bytes().to_vec())
    };
    let (none, plain) = store(0, ticking);
    let (short, short_bytes) = store(4, ticking);
    let (long, long_bytes) = store(64, ticking);
    let (stopped_yields, stopped_bytes) = store(1_000, stopped);
    println!("collecting store: {short} yields at 4 ticks, {long} at 64, {stopped_yields} with a stopped clock");
    assert_eq!(none, 0);
    assert_eq!(
        (&short_bytes, &long_bytes, &stopped_bytes),
        (&plain, &plain, &plain)
    );
    // One clock read per 16 read calls: 4 ticks is about every 64 calls, 64 ticks about 1,024.
    assert!(short > 8 * long && long >= 5, "{short} {long}");
    // 9,183 read calls with six keys (design D17 measured 7,979 with five;
    // `the_probe_sees_every_read_call_and_yield_of_a_store`), a
    // yield at the latest 4,096 reads after the last resume: at least one, at most one per 4,096.
    let most = 9_183 / u32::from(nvs_map::CACHE_YIELD_MAX_READS);
    assert!((1..=most).contains(&stopped_yields), "{stopped_yields}");
}

#[cfg(feature = "probe")]
thread_local! {
    static PROBED: Cell<[u32; 4]> = const { Cell::new([0; 4]) };
}

#[cfg(feature = "probe")]
fn count_probe(point: nvs_map::Probe) {
    let i = match point {
        nvs_map::Probe::ReadBegins => 0,
        nvs_map::Probe::ReadEnds => 1,
        nvs_map::Probe::YieldBegins => 2,
        nvs_map::Probe::YieldEnds => 3,
    };
    PROBED.with(|p| {
        let mut counts = p.get();
        counts[i] += 1;
        p.set(counts);
    });
}

/// The store timing of test images (task 9.4 on silicon) sees every logical read call and every
/// yield of a store, each begun one ended, and only those.
#[cfg(feature = "probe")]
#[test]
fn the_probe_sees_every_read_call_and_yield_of_a_store() {
    let (image, key, value) = before_collection();
    let mut map = map_on(image, nvs_map::always);
    map.set_cache_yield(64, ticking);
    map.set_cache_probe(count_probe);
    PROBED.with(|p| p.set([0; 4]));
    let before = map.flash().stats();
    let (res, pending) = run_yielding(map.store(key, &value));
    res.unwrap();
    let flash_reads = map.flash().stats().reads - before.reads;
    let [begins, ends, yields, resumed] = PROBED.with(Cell::get);
    println!("collecting store: {begins} read calls, {flash_reads} flash reads, {yields} yields");
    assert_eq!((begins, yields), (ends, resumed));
    assert_eq!(yields, pending);
    assert!(
        begins > 5_000 && flash_reads <= 64,
        "{begins} {flash_reads}"
    );
}

thread_local! {
    static NOW_US: Cell<u32> = const { Cell::new(0) };
}

/// A clock the test sets.
fn set_clock() -> u32 {
    NOW_US.with(Cell::get)
}

/// `RamFlash` whose writes take `WRITE_US` of the test clock: waiting for it (`PEND`, the owner's
/// pacing wait, design D7, the op itself instant) or running it without pending (an op such as
/// an erase that holds the store without awaiting).
struct TimedWrites<const PEND: bool>(RamFlash<Vec<u8>>);

const WRITE_US: u32 = 1_000;

fn advance_clock(us: u32) {
    NOW_US.with(|now| now.set(now.get().wrapping_add(us)));
}

impl<const PEND: bool> embedded_storage_async::nor_flash::ErrorType for TimedWrites<PEND> {
    type Error = RamFlashError;
}

impl<const PEND: bool> embedded_storage_async::nor_flash::ReadNorFlash for TimedWrites<PEND> {
    const READ_SIZE: usize = RamFlash::<Vec<u8>>::READ_SIZE;
    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.0.read(offset, bytes).await
    }
    fn capacity(&self) -> usize {
        self.0.capacity()
    }
}

impl<const PEND: bool> embedded_storage_async::nor_flash::NorFlash for TimedWrites<PEND> {
    const WRITE_SIZE: usize = RamFlash::<Vec<u8>>::WRITE_SIZE;
    const ERASE_SIZE: usize = RamFlash::<Vec<u8>>::ERASE_SIZE;
    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        let mut pended = !PEND;
        core::future::poll_fn(|cx| {
            if pended {
                return Poll::Ready(());
            }
            pended = true;
            advance_clock(WRITE_US);
            cx.waker().wake_by_ref();
            Poll::Pending
        })
        .await;
        if !PEND {
            advance_clock(WRITE_US);
        }
        self.0.write(offset, bytes).await
    }
    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.0.erase(from, to).await
    }
}

impl<const PEND: bool> embedded_storage_async::nor_flash::MultiwriteNorFlash for TimedWrites<PEND> {}

/// Safety review of task 9.4 (the yield budget restarted at points that were not awaits): the
/// budget runs on from one map call to the next and across flash calls that did not pend, and
/// restarts when a flash call of the owner really pended.
#[test]
fn the_yield_budget_restarts_only_when_the_store_really_resumed() {
    let budget_us = 100;
    // Back-to-back calls: the clock moves past the budget between them, so the second call
    // yields (once: the clock then stands still).
    let mut map = map_on(vec![0xFF; LEN], nvs_map::always);
    map.set_cache_yield(budget_us, set_clock);
    NOW_US.with(|now| now.set(50));
    let (first, _) = run_yielding(map.store(RecordKey::User, &[1; 13]));
    first.unwrap();
    NOW_US.with(|now| now.set(150));
    let (second, pending) = run_yielding(map.store(RecordKey::User, &[2; 13]));
    second.unwrap();
    assert_eq!(pending, 1, "the start of a map call restarted the budget");
    // Writes that take the clock past the budget: run without pending, the store yields after
    // them; waited for (pending, the clock moving meanwhile), it resumes after each and only
    // the writes' own waits pend.
    let store = |pend: bool| {
        NOW_US.with(|now| now.set(0));
        let image = RamFlash::new(vec![0xFF; LEN]);
        let (res, pending, writes) = if pend {
            let mut map = RecordMap::new(TimedWrites::<true>(image), 0..LEN as u32).unwrap();
            map.set_cache_yield(budget_us, set_clock);
            let (res, pending) = run_yielding(map.store(RecordKey::User, &[3; 13]));
            (res, pending, map.flash().0.stats().writes)
        } else {
            let mut map = RecordMap::new(TimedWrites::<false>(image), 0..LEN as u32).unwrap();
            map.set_cache_yield(budget_us, set_clock);
            let (res, pending) = run_yielding(map.store(RecordKey::User, &[3; 13]));
            (res, pending, map.flash().0.stats().writes)
        };
        res.unwrap();
        (pending, writes)
    };
    let (unpended, writes) = store(false);
    let (pended, pended_writes) = store(true);
    println!("store: {writes} writes; {unpended} yields unpended, {pended} pendings pended");
    assert!(
        unpended >= 1,
        "a write that did not pend restarted the budget"
    );
    assert_eq!(
        pended, pended_writes,
        "the store yielded after its writes resumed"
    );
}
