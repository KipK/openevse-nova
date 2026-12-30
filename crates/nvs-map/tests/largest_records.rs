//! The map with every record at the size limit of its kind (changes `m2-load-shedding`, task 2.4,
//! and `m3-vehicle-data`, task 2.2): one item of each kind fits in a page (const-asserted in
//! `map.rs`). The largest real records are the MQTT and the vehicle ones, up to that limit.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use std::collections::BTreeMap;

use config::{max_record_len, RecordKey, MAX_RECORD_LEN};
use nvs_map::{MapError, RamFlash, RecordMap};
use proptest::prelude::*;

const PAGE: usize = 4096;
const LEN: usize = 5 * PAGE;
type Map = RecordMap<RamFlash<Vec<u8>>>;
type Model = BTreeMap<u8, Vec<u8>>;

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn map_on(bytes: Vec<u8>) -> Map {
    let mut map = RecordMap::new(RamFlash::new(bytes), 0..LEN as u32).unwrap();
    map.keep_every_kind();
    map
}

fn image(map: &mut Map) -> Vec<u8> {
    map.flash().bytes().to_vec()
}

fn boot(image: Vec<u8>, what: &str) -> (Map, Model) {
    let mut map = map_on(image);
    let mut seen = Model::new();
    let res = block_on(map.load(|k, b| {
        seen.insert(k as u8, b.to_vec());
    }));
    assert_eq!(res, Ok(()), "{what}");
    assert!(!map.is_read_only(), "{what}");
    (map, seen)
}

/// The kinds of record.
const KINDS: usize = RecordKey::ALL.len();

/// Every kind at its own limit.
fn full() -> (Map, Model) {
    let mut map = map_on(vec![0xFF; LEN]);
    let mut model = Model::new();
    for (i, key) in RecordKey::ALL.into_iter().enumerate() {
        let v = vec![i as u8 + 1; max_record_len(key)];
        block_on(map.store(key, &v)).unwrap();
        model.insert(key as u8, v);
    }
    (map, model)
}

/// The MQTT record with six topics of the maximum length and no solar topic.
const SIX_TOPICS_MQTT: usize = 554;

/// A record one byte above the limit of its kind is refused before any flash operation, the
/// largest one is stored: a page always holds one item of each kind.
#[test]
fn a_record_above_the_limit_of_its_kind_never_reaches_the_flash() {
    for key in RecordKey::ALL {
        let mut map = map_on(vec![0xFF; LEN]);
        let largest = vec![0x21; max_record_len(key)];
        let above = vec![0x22; max_record_len(key) + 1];
        assert_eq!(
            block_on(map.store(key, &above)),
            Err(MapError::BadRecord),
            "{key:?}"
        );
        assert_eq!(map.flash().stats().writes, 0, "{key:?}");
        assert_eq!(block_on(map.store(key, &largest)), Ok(()), "{key:?}");
        let (_, seen) = boot(image(&mut map), "largest");
        assert_eq!(seen, Model::from([(key as u8, largest)]), "{key:?}");
    }
}

/// Every kind at its size limit: a page holds the newest item of each, no store is ever refused,
/// no store erases more than one sector, and every record reads back.
#[test]
fn every_kind_at_the_limit_never_fills_the_partition() {
    let (mut map, mut model) = full();
    let mut rng = 0x1234_5678_9ABC_DEFFu64;
    let (mut erases, mut most) = (0, 0);
    for i in 0..3_000u32 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let key = RecordKey::ALL[(rng % KINDS as u64) as usize];
        let v = vec![(i % 250) as u8 + 1; max_record_len(key)];
        let before = map.flash().stats().erases;
        assert_eq!(block_on(map.store(key, &v)), Ok(()), "store {i}");
        let erased = map.flash().stats().erases - before;
        erases += erased;
        most = most.max(erased);
        model.insert(key as u8, v);
        if i % 20 == 0 {
            let (_, seen) = boot(image(&mut map), "cycle");
            assert_eq!(seen, model, "store {i}");
        }
    }
    assert!(erases > 0, "no garbage collection");
    assert_eq!(most, 1);
}

/// One record changes, the others stay at their limit: the worst migration, all copied. A cut
/// gives the old or the new value of that record and loses no other.
#[test]
fn a_power_cut_in_a_collection_with_every_kind_at_the_limit_loses_nothing() {
    // The steps are odd, so the cuts fall on every offset of the 4-byte flash word.
    for (stored, len, step) in [
        (RecordKey::Mqtt, SIX_TOPICS_MQTT, 5),
        (RecordKey::Mqtt, MAX_RECORD_LEN, 13),
        (RecordKey::Vehicle, MAX_RECORD_LEN, 13),
        (RecordKey::Rfid, MAX_RECORD_LEN, 13),
        (
            RecordKey::InputToken,
            max_record_len(RecordKey::InputToken),
            13,
        ),
        (RecordKey::User, max_record_len(RecordKey::User), 13),
        (RecordKey::User, 30, 13),
    ] {
        let (mut map, mut model) = full();
        let mut collections = 0;
        for i in 0..1_000u32 {
            let before = image(&mut map);
            let v = vec![(i % 250) as u8 + 1; len];
            let mut probe = map_on(before.clone());
            probe.flash().cut_after = Some(usize::MAX);
            block_on(probe.store(stored, &v)).unwrap();
            let total = usize::MAX - probe.flash().cut_after.unwrap();
            if probe.flash().stats().erases > 0 {
                collections += 1;
                for cut in (0..total).step_by(step) {
                    let what = format!("{stored:?} {len} store {i} cut {cut}/{total}");
                    let mut m = map_on(before.clone());
                    m.flash().cut_after = Some(cut);
                    assert!(block_on(m.store(stored, &v)).is_err(), "{what}");
                    let (mut m, seen) = boot(image(&mut m), &what);
                    let mut want = model.clone();
                    if seen.get(&(stored as u8)) == Some(&v) {
                        want.insert(stored as u8, v.clone());
                    }
                    assert_eq!(seen, want, "{what}");
                    // The next store, of another kind at the limit, then a reboot.
                    let w = vec![0x7A; MAX_RECORD_LEN];
                    assert_eq!(block_on(m.store(RecordKey::System, &w)), Ok(()), "{what}");
                    want.insert(RecordKey::System as u8, w);
                    assert_eq!(boot(image(&mut m), &what).1, want, "{what}");
                }
            }
            block_on(map.store(stored, &v)).unwrap();
            model.insert(stored as u8, v);
            if collections > 0 {
                break;
            }
        }
        assert_eq!(collections, 1, "{stored:?} {len}");
    }
}

#[derive(Clone, Debug)]
enum Op {
    Store(usize, usize),
    Erase(usize),
    Cut(usize, usize, usize),
    Reboot,
}

fn len() -> impl Strategy<Value = usize> {
    prop_oneof![1 => 1..=MAX_RECORD_LEN, 2 => Just(SIX_TOPICS_MQTT), 2 => Just(MAX_RECORD_LEN)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    /// Random stores, erases, power cuts at a random byte and reboots, against a model: after any
    /// cut the map opens and every record is the last acknowledged one (the one being written: old
    /// or new).
    #[test]
    fn random_power_cuts_with_large_records_never_latch_nor_lose(
        ops in prop::collection::vec(prop_oneof![
            6 => (0..KINDS, len()).prop_map(|(k, n)| Op::Store(k, n)),
            1 => (0..KINDS).prop_map(Op::Erase),
            4 => (0..KINDS, len(), 0usize..9000).prop_map(|(k, n, c)| Op::Cut(k, n, c)),
            1 => Just(Op::Reboot),
        ], 20..160)
    ) {
        let mut map = map_on(vec![0xFF; LEN]);
        let mut model = Model::new();
        for (i, op) in ops.iter().enumerate() {
            let what = format!("step {i} {op:?}");
            // The length asked, at most the limit of the kind.
            let fill = |k: usize, n: usize| {
                vec![(i % 250) as u8 + 1; n.min(max_record_len(RecordKey::ALL[k]))]
            };
            match *op {
                Op::Store(k, n) => {
                    prop_assert_eq!(block_on(map.store(RecordKey::ALL[k], &fill(k, n))), Ok(()), "{}", what);
                    model.insert(RecordKey::ALL[k] as u8, fill(k, n));
                }
                Op::Erase(k) => {
                    prop_assert_eq!(block_on(map.erase(RecordKey::ALL[k])), Ok(()), "{}", what);
                    model.remove(&(RecordKey::ALL[k] as u8));
                }
                Op::Cut(k, n, cut) => {
                    let key = RecordKey::ALL[k];
                    map.flash().cut_after = Some(cut);
                    let done = block_on(map.store(key, &fill(k, n))).is_ok();
                    let (m, seen) = boot(image(&mut map), &what);
                    map = m;
                    if done || seen.get(&(key as u8)) == Some(&fill(k, n)) {
                        model.insert(key as u8, fill(k, n));
                    }
                    prop_assert_eq!(&seen, &model, "{}", what);
                }
                Op::Reboot => {
                    let (m, seen) = boot(image(&mut map), &what);
                    map = m;
                    prop_assert_eq!(&seen, &model, "{}", what);
                }
            }
        }
    }
}

/// The newest item of any kind damaged after its write, every kind at the limit: that record alone
/// is unreadable, a poison is written, and everything else survives the collections that follow.
#[test]
fn a_damaged_item_at_the_limit_poisons_its_record_only() {
    for (i, key) in RecordKey::ALL.into_iter().enumerate() {
        let len = max_record_len(key);
        let (mut map, mut model) = full();
        let v = vec![0x60 + i as u8; len];
        block_on(map.store(key, &v)).unwrap();
        let img = image(&mut map);
        let at = img.windows(len).rposition(|w| w == v).unwrap();
        for offset in (i..len).step_by(11) {
            let mut damaged = img.clone();
            damaged[at + offset] ^= 0x10;
            let (mut m, seen) = boot(damaged, "damaged");
            model.insert(key as u8, vec![]);
            assert_eq!(seen, model, "{key:?} {offset}");
            if offset == i {
                let other = RecordKey::ALL[(i + 1) % KINDS];
                let w = vec![0x7A; max_record_len(other)];
                let mut want = model.clone();
                want.insert(other as u8, w.clone());
                for _ in 0..40 {
                    block_on(m.store(other, &w)).unwrap();
                }
                assert_eq!(boot(image(&mut m), "after").1, want, "{key:?} {offset}");
            }
        }
    }
}
