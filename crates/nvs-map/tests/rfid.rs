//! The access settings and the badges through the map (change `m4-rfid`, task 2.5, design D5): a
//! damage or a power cut at every byte of a store, and of a store that collects a page, reads as
//! the old list, the new one, or an unreadable record, and never as no record, which would be free
//! access. L1, on `RamFlash`.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{encode, ConfigManager, Op, Record, RecordKey, Step, NVS_SECTOR_SIZE};
use nvs_map::{RamFlash, RecordMap};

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
