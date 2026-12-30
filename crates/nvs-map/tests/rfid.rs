//! The access settings and the badges through the map (change `m4-rfid`, task 2.5, design D5): a
//! damage or a power cut at every byte of a store, and of a store that collects a page, reads as
//! the old list, the new one, or an unreadable record, and never as no record, which would be free
//! access. L1, on `RamFlash`.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{encode, ConfigManager, Op, Record, RecordKey, Step, NVS_SECTOR_SIZE};
use evse_core::charger::Mode;
use nvs_map::{map_code, RamFlash, RecordMap};

const LEN: usize = 5 * NVS_SECTOR_SIZE;
const GOLDEN: &[u8] = include_bytes!("../../config/tests/golden/rfid_80.bin");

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

fn map_on(bytes: Vec<u8>) -> Map {
    let mut map = RecordMap::new(RamFlash::new(bytes), 0..LEN as u32).unwrap();
    map.keep_every_kind();
    map
}

/// What the unit starts with: the stored bytes, or why there is none.
#[derive(Debug, PartialEq)]
enum Read {
    Record(Vec<u8>),
    /// The map refused to load: the firmware then reads every record as unreadable.
    Unreadable,
    Absent,
}

fn reboot(image: &[u8]) -> Read {
    let mut map = map_on(image.to_vec());
    let mut seen = Read::Absent;
    match block_on(map.load(|k, b| {
        if k == RecordKey::Rfid {
            seen = Read::Record(b.to_vec());
        }
    })) {
        Ok(()) => seen,
        Err(_) => Read::Unreadable,
    }
}

/// The record after one removal, as the manager writes it.
fn after_a_removal() -> Vec<u8> {
    let credentials = encode(&Record::Credentials(config::Credentials {
        installer_pin: config::PinRecord {
            alg: 1,
            iterations: 1_000,
            salt: [1; 16],
            hash: [2; 32],
        },
        open_pages: config::Pages::DEFAULT,
    }))
    .unwrap();
    let mut manager = ConfigManager::load(
        &[
            (RecordKey::Credentials, &credentials),
            (RecordKey::Rfid, GOLDEN),
        ],
        [1, 2, 3],
    );
    manager.image_confirmed();
    manager.stage_rfid_remove("Alice").expect("listed");
    match manager.poll_write(0) {
        Some(Step::Run(Op::Write {
            key: RecordKey::Rfid,
            bytes,
        })) => bytes.to_vec(),
        other => panic!("a write of the badges, not {other:?}"),
    }
}

/// `old`, `new`, or not readable; what `read` is otherwise.
fn wrong(read: &Read, old: &[u8], new: &[u8]) -> bool {
    match read {
        Read::Record(bytes) => {
            bytes != old && bytes != new && config::decode(RecordKey::Rfid, bytes).is_ok()
        }
        Read::Unreadable => false,
        Read::Absent => true,
    }
}

/// A map holding the old record, and one whose next store of the new record collects a page.
fn images(old: &[u8], new: &[u8]) -> [(&'static str, Vec<u8>); 2] {
    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(RecordKey::Rfid, old)).unwrap();
    let fresh = map.flash().bytes().to_vec();
    let collecting = loop {
        let image = map.flash().bytes().to_vec();
        let mut probe = map_on(image.clone());
        block_on(probe.store(RecordKey::Rfid, new)).unwrap();
        if probe.flash().stats().erases > 0 {
            break image;
        }
        block_on(map.store(RecordKey::System, &[0x33; 200])).unwrap();
    };
    [("fresh", fresh), ("collecting", collecting)]
}

#[test]
fn a_power_cut_at_every_byte_reads_old_or_new() {
    let (old, new) = (GOLDEN, after_a_removal());
    for (what, image) in images(old, &new) {
        for cut in 0.. {
            let mut map = map_on(image.clone());
            map.flash().cut_after = Some(cut);
            let stored = block_on(map.store(RecordKey::Rfid, &new)).is_ok();
            let read = reboot(map.flash().bytes());
            let ok = read == Read::Record(old.to_vec()) || read == Read::Record(new.clone());
            assert!(ok, "{what} cut after {cut} B: {read:?}");
            if stored {
                assert_eq!(read, Read::Record(new.clone()), "{what}");
                break;
            }
        }
    }
}

/// One bit flipped in each byte that the store wrote, collection included, and in each byte of the
/// record's items.
#[test]
fn damage_at_every_byte_never_reads_as_absent() {
    let (old, new) = (GOLDEN, after_a_removal());
    let mut failures = Vec::new();
    for (what, image) in images(old, &new) {
        let mut map = map_on(image.clone());
        block_on(map.store(RecordKey::Rfid, &new)).unwrap();
        let written = map.flash().bytes().to_vec();
        for at in 0..LEN {
            // Erased bytes that the store did not touch hold nothing of it.
            if written[at] == 0xFF && image[at] == 0xFF {
                continue;
            }
            for bit in 0..8 {
                let mut damaged = written.clone();
                damaged[at] ^= 1 << bit;
                let read = reboot(&damaged);
                if wrong(&read, old, &new) {
                    let shown = match read {
                        Read::Absent => "absent",
                        _ => "another record",
                    };
                    failures.push((what, at, bit, written[at], shown));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} cases (map, address, bit, byte, read): {:?}",
        failures.len(),
        &failures[..failures.len().min(20)]
    );
}

/// Where `record` starts in `image`.
fn copies(image: &[u8], record: &[u8]) -> Vec<usize> {
    (image.windows(record.len()).enumerate())
        .filter_map(|(at, w)| (w == record).then_some(at))
        .collect()
}

/// A collection that another record's store starts, and that copies the list: cut and damaged at
/// every byte it writes, the list reads as it was or as unreadable.
#[test]
fn a_collection_that_copies_the_list_never_loses_it() {
    let other = [0x33; 200];
    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(RecordKey::Rfid, GOLDEN)).unwrap();
    let (image, written) = loop {
        let image = map.flash().bytes().to_vec();
        block_on(map.store(RecordKey::System, &other)).unwrap();
        let written = map.flash().bytes().to_vec();
        let before = copies(&image, GOLDEN);
        if copies(&written, GOLDEN)
            .iter()
            .any(|at| !before.contains(at))
        {
            break (image, written);
        }
    };
    let old = Read::Record(GOLDEN.to_vec());
    for cut in 0.. {
        let mut map = map_on(image.clone());
        map.flash().cut_after = Some(cut);
        let stored = block_on(map.store(RecordKey::System, &other)).is_ok();
        assert_eq!(reboot(map.flash().bytes()), old, "cut after {cut} B");
        if stored {
            break;
        }
    }
    for at in 0..LEN {
        if written[at] == 0xFF && image[at] == 0xFF {
            continue;
        }
        for bit in 0..8 {
            let mut damaged = written.clone();
            damaged[at] ^= 1 << bit;
            let read = reboot(&damaged);
            assert!(!wrong(&read, GOLDEN, GOLDEN), "{at} bit {bit}: {read:?}");
        }
    }
}

/// Stores of another record until `map` has erased 6 pages, checking `read` after each store.
fn collect(map: &mut Map, read: &Read) {
    let erases = map.flash().stats().erases;
    for i in 0u32.. {
        block_on(map.store(RecordKey::System, &[0x40 + (i % 2) as u8; 200])).unwrap();
        assert_eq!(reboot(map.flash().bytes()), *read, "store {i}");
        if map.flash().stats().erases >= erases + 6 {
            break;
        }
    }
}

/// An image that does not yet keep the RFID record, as every image before its mark.
fn trial(image: Vec<u8>) -> Map {
    RecordMap::new(RamFlash::new(image), 0..LEN as u32).unwrap()
}

/// The only RFID item, the newest of the map, damaged, then an update boots: before the mark it
/// gets a poison like a kept record, so no collection leaves free access.
#[test]
fn a_damaged_only_record_stays_unreadable_on_a_trial_image() {
    // The first store of a blank map: no tombstone of its own kind before it.
    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(RecordKey::Rfid, GOLDEN)).unwrap();
    let image = map.flash().bytes().to_vec();
    let [at] = <[usize; 1]>::try_from(copies(&image, GOLDEN)).expect("one item");
    // A data byte, one key byte, the other key byte.
    for offset in [Some(at + 10), at.checked_sub(3), at.checked_sub(4)] {
        let mut damaged = image.clone();
        damaged[offset.unwrap()] ^= 1;
        let unreadable = Read::Record(Vec::new());
        let mut map = trial(damaged.clone());
        assert_eq!(reboot(map.flash().bytes()), unreadable);
        collect(&mut map, &unreadable);
        // A factory reset still erases it.
        let mut map = trial(damaged);
        block_on(map.erase(RecordKey::Rfid)).unwrap();
        assert_eq!(reboot(map.flash().bytes()), Read::Absent);
        collect(&mut map, &Read::Absent);
    }
}

/// A unit that never had badges: damage that names every record gives it no RFID item.
#[test]
fn damage_that_names_no_record_exactly_gives_no_rfid_item() {
    let mut map = trial(vec![0xFF; LEN]);
    let value = [0x12; 30];
    block_on(map.store(RecordKey::User, &value)).unwrap();
    let mut image = map.flash().bytes().to_vec();
    let [at] = <[usize; 1]>::try_from(copies(&image, &value)).expect("one item");
    // Both key bytes: before the body are the padding and the frame's code, then the crate's key.
    let user = map_code(RecordKey::User);
    for byte in image[at - 8..at].iter_mut().filter(|b| **b == user) {
        *byte = 0x80;
    }
    let mut map = trial(image);
    // While the damaged item is there, every record reads as unreadable.
    assert_eq!(reboot(map.flash().bytes()), Read::Record(Vec::new()));
    for i in 0..400u32 {
        block_on(map.store(RecordKey::System, &[0x40 + (i % 2) as u8; 200])).unwrap();
    }
    assert!(map.flash().stats().erases > 5);
    assert_eq!(reboot(map.flash().bytes()), Read::Absent);
}

/// Accepted residual (design, Risks): the trailer 0x00 of the last written item read as 0xFF is a
/// cut store, so the previous version is used, none for a first store.
#[test]
fn residual_a_trailer_read_as_erased_gives_the_previous_record() {
    let new = after_a_removal();
    for (before, read) in [
        (Some(GOLDEN), Read::Record(GOLDEN.to_vec())),
        (None, Read::Absent),
    ] {
        let mut map = map_on(vec![0xFF; LEN]);
        if let Some(record) = before {
            block_on(map.store(RecordKey::Rfid, record)).unwrap();
        }
        block_on(map.store(RecordKey::Rfid, &new)).unwrap();
        let mut image = map.flash().bytes().to_vec();
        let at = *copies(&image, &new).last().unwrap();
        assert_eq!(image[at + new.len()], 0x00, "the trailer");
        image[at + new.len()] = 0xFF;
        assert_eq!(reboot(&image), read);
    }
}

/// Accepted residual (design, Risks): the record damaged on the page a collection is emptying,
/// before its copy, leaves no record. A double fault.
#[test]
fn residual_damage_during_a_migration_leaves_no_record() {
    let other = [0x33; 200];
    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(RecordKey::Rfid, GOLDEN)).unwrap();
    let image = loop {
        let image = map.flash().bytes().to_vec();
        block_on(map.store(RecordKey::System, &other)).unwrap();
        let before = copies(&image, GOLDEN);
        let after = copies(map.flash().bytes(), GOLDEN);
        if after.iter().any(|at| !before.contains(at)) {
            break image;
        }
    };
    let [at] = <[usize; 1]>::try_from(copies(&image, GOLDEN)).expect("one item");
    let mut absent = 0;
    for cut in 0.. {
        let mut map = map_on(image.clone());
        map.flash().cut_after = Some(cut);
        if block_on(map.store(RecordKey::System, &other)).is_ok() {
            break;
        }
        let mut cut_image = map.flash().bytes().to_vec();
        // Only while the original is the one copy, and not erased yet.
        if copies(&cut_image, GOLDEN) != [at] {
            continue;
        }
        cut_image[at + 10] ^= 1;
        match reboot(&cut_image) {
            Read::Absent => absent += 1,
            read => assert!(!wrong(&read, GOLDEN, GOLDEN), "cut {cut}: {read:?}"),
        }
    }
    assert!(absent > 0);
}

/// Every record the map at `image` gives the manager.
fn manager(image: &[u8]) -> ConfigManager {
    let mut map = map_on(image.to_vec());
    let mut seen = Vec::new();
    block_on(map.load(|k, b| seen.push((k, b.to_vec())))).expect("loads");
    let stored: Vec<(RecordKey, &[u8])> = seen.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, [1, 2, 3])
}

/// A factory reset of a unit that requires a badge, cut after each step: until the badges are
/// erased they are required, and from the first step on the stored mode is Off.
#[test]
fn a_factory_reset_cut_after_any_step_stays_off() {
    let records: [(RecordKey, &[u8]); 4] = [
        (
            RecordKey::User,
            include_bytes!("../../config/tests/golden/user_80.bin"),
        ),
        (
            RecordKey::Installer,
            include_bytes!("../../config/tests/golden/installer_80.bin"),
        ),
        (
            RecordKey::Credentials,
            include_bytes!("../../config/tests/golden/credentials_80.bin"),
        ),
        (RecordKey::Rfid, GOLDEN),
    ];
    let mut map = map_on(vec![0xFF; LEN]);
    for (key, record) in records {
        block_on(map.store(key, record)).unwrap();
    }
    let mut config = manager(map.flash().bytes());
    assert!(config.rfid_policy().required);
    config.factory_reset(0);
    let (mut steps, mut erased) = (0, false);
    while !config.reset_complete() {
        match config.poll_write(0) {
            Some(Step::Run(op)) => {
                let (result, error) = block_on(map.perform(&op));
                assert_eq!(error, None);
                config.done(0, op.key(), result);
                erased |= matches!(
                    op,
                    Op::Erase {
                        key: RecordKey::Rfid
                    }
                );
                steps += 1;
                let after = manager(map.flash().bytes());
                let policy = after.rfid_policy();
                assert!(policy.record_ok, "step {steps}");
                assert_eq!(policy.required, !erased, "step {steps}");
                // Off until the user record is erased, then a unit never commissioned.
                assert!(
                    after.boot_settings().mode == Mode::Off || !after.is_commissioned(),
                    "step {steps}"
                );
            }
            Some(Step::Report(_)) => {}
            other => panic!("{other:?}"),
        }
    }
    assert!(erased && steps > 1);
}
