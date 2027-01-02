//! The language packs on [`RamFlash`] (spec `language-packs`, design D2, tasks 2.1 and 2.2).

extern crate std;

use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};
use std::vec;
use std::vec::Vec;

use proptest::prelude::*;

use super::*;
use crate::partition::{ENTRY_LEN, ENTRY_MAGIC};
use crate::{find_certificate_sector, find_history_sectors, find_pack_area, RamFlash};

const S: u32 = FLASH_SECTOR as u32;
const BASE: u32 = 0x10000;
/// Sectors of a data partition at the start of a small flash: as on 4 MB, and just enough for all the
/// places of 16 MB.
const SMALL: u32 = 32;
const LARGE: u32 = 89;
const V1: &str = "v1.1.0";
const V2: &str = "v1.2.0";

type Flash = RamFlash<Vec<u8>>;

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("RamFlash never waits"),
    }
}

/// A partition table with these `(type, subtype, offset, size)`.
fn table(entries: &[(u8, u8, u32, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    for &(kind, subtype, offset, size) in entries {
        let mut entry = [0; ENTRY_LEN];
        entry[..2].copy_from_slice(&ENTRY_MAGIC.to_le_bytes());
        (entry[2], entry[3]) = (kind, subtype);
        entry[4..8].copy_from_slice(&offset.to_le_bytes());
        entry[8..12].copy_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&entry);
    }
    out
}

/// The places of a flash whose data partition goes from `BASE` to its end.
fn area(flash: &Flash) -> PackArea {
    let size = flash.bytes().len() as u32;
    find_pack_area(&table(&[(1, 0x82, BASE, size - BASE)]), size).unwrap()
}

/// A flash full of other data, as the original firmware's file system leaves it.
fn flash_of(sectors: u32) -> Flash {
    let len = BASE + sectors * S;
    RamFlash::new((0..len).map(|i| (i % 251) as u8).collect())
}

fn flash() -> Flash {
    flash_of(SMALL)
}

/// The sectors of a place, in the data partition.
fn sectors(area: PackArea, place: u8) -> Range<u32> {
    let at = (area.address(place, 0, PLACE_BYTES as usize).unwrap() - area.start) / S + 2;
    at..at + 7
}

fn pack_bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|i| (i.wrapping_mul(31) as u8).wrapping_add(seed))
        .collect()
}

/// The buffer of one sector, allocated once, with `bytes` in front.
fn buffer(bytes: &[u8]) -> Vec<u8> {
    let mut block = Vec::with_capacity(FLASH_SECTOR);
    block.extend_from_slice(bytes);
    block
}

fn scan(flash: &mut Flash, version: &str) -> Packs {
    scan_of(area(flash), flash, version)
}

fn scan_of(area: PackArea, flash: &mut Flash, version: &str) -> Packs {
    let mut scan = PackScan::new(area).unwrap();
    let mut block = buffer(&[]);
    while block_on(scan.step(flash, &mut block)).unwrap() {}
    scan.finish(version)
}

/// Runs an addition as the request does, range by range.
fn run(
    packs: &mut Packs,
    flash: &mut Flash,
    mut addition: Addition,
    bytes: &[u8],
) -> Result<(), PackFailed> {
    let mut block = buffer(&bytes[..bytes.len().min(FLASH_SECTOR)]);
    let mut taken = block.len();
    loop {
        match addition.next(&mut block)? {
            PackNext::Call(mut op) => {
                let ok = block_on(packs.perform(flash, &mut op));
                addition.back(op, ok, &mut block)?;
            }
            PackNext::Fill(n) => {
                block.extend_from_slice(&bytes[taken..taken + n]);
                taken += n;
            }
            PackNext::Stored => return Ok(()),
        }
    }
}

fn add(
    packs: &mut Packs,
    flash: &mut Flash,
    code: PackCode,
    version: &str,
    bytes: &[u8],
) -> Result<(), PackFailed> {
    let addition = packs
        .addition(code, version, PackSource::Site, bytes.len() as u32)
        .expect("a place");
    run(packs, flash, addition, bytes)
}

fn remove(packs: &mut Packs, flash: &mut Flash, code: PackCode) -> bool {
    removal(packs, code)
        .into_iter()
        .all(|place| block_on(packs.perform(flash, &mut PackOp::Drop { place })))
}

fn removal(packs: &Packs, code: PackCode) -> Vec<u8> {
    packs.removal(code).into_iter().collect()
}

/// The pack as a browser gets it, by pieces of 2,048 B.
fn read(packs: &mut Packs, flash: &mut Flash, code: PackCode) -> Option<Vec<u8>> {
    let (at, pack) = packs.find(code)?;
    let mut out = Vec::new();
    while out.len() < pack.len as usize {
        let len = (pack.len as usize - out.len()).min(PACK_READ);
        let mut op = PackOp::Read {
            pack: at,
            at: out.len() as u32,
            block: vec![0; PACK_READ],
            len,
        };
        if !block_on(packs.perform(flash, &mut op)) {
            return None;
        }
        let PackOp::Read { block, .. } = op else {
            unreachable!()
        };
        out.extend_from_slice(&block[..len]);
    }
    Some(out)
}

fn codes(packs: &Packs) -> Vec<PackCode> {
    packs.kept().map(|(_, pack)| pack.code).collect()
}

/// Everything but the places: the history (0, 1), the certificate, the sector after it, the last one,
/// and what is below the partition.
fn assert_others_untouched(written: &Flash) {
    let area = area(written);
    let blank = flash_of((written.bytes().len() as u32 - BASE) / S);
    let (written, blank) = (written.bytes(), blank.bytes());
    for (i, (now, before)) in (0..).zip(written.chunks(S as usize).zip(blank.chunks(S as usize))) {
        let of_a_place = (i * S).checked_sub(BASE).is_some_and(|at| {
            (0..area.places).any(|place| sectors(area, place).contains(&(at / S)))
        });
        assert!(of_a_place || now == before, "flash sector {i}");
    }
}

/// As many places as there is room for, and the same first four everywhere.
#[test]
fn the_places_follow_the_size_of_the_partition() {
    for (size, flash_size, places) in [
        (31, 0x40_0000, 4),
        (32, 0x40_0000, 4),
        (39, 0x40_0000, 4),
        (40, 0x40_0000, 5),
        (46, 0x40_0000, 5),
        (47, 0x40_0000, 6),
        (81, 0x100_0000, 10),
        (82, 0x100_0000, 11),
        (88, 0x100_0000, 11),
        (89, 0x100_0000, 12),
        (864, 0x100_0000, 12),
    ] {
        let table = table(&[(1, 0x82, BASE, size * S)]);
        let area = find_pack_area(&table, flash_size).unwrap();
        assert_eq!((area.start, area.places), (BASE + 2 * S, places), "{size}");
        assert_eq!(
            Packs::empty(area).unwrap().capacity(),
            usize::from(places) - 1
        );
        let used: Vec<u32> = (0..places).flat_map(|place| sectors(area, place)).collect();
        let expected = (2..30).chain(32..32 + 7 * (u32::from(places) - 4));
        assert_eq!(used, expected.collect::<Vec<_>>());
        assert!(*used.last().unwrap() < size - 1, "the last sector is free");
        assert_eq!(area.address(places, 0, 4), None);
        if size > 31 {
            let history = find_history_sectors(&table, flash_size).unwrap().range();
            let certificate = find_certificate_sector(&table, flash_size).unwrap();
            assert_eq!(history.end, area.start);
            assert_eq!(certificate.range(), BASE + 30 * S..BASE + 31 * S);
        }
    }
    // Another entry of the table over the further places.
    for (at, places) in [(60, 8), (38, 4), (31, 4), (30, 4)] {
        let table = table(&[(1, 0x82, BASE, 864 * S), (1, 0x02, BASE + at * S, S)]);
        assert_eq!(find_pack_area(&table, 0x100_0000).unwrap().places, places);
    }
}

/// Scenarios "All the languages on a 16 MB board" and "Files of the original firmware".
#[test]
fn scenario_all_the_languages_on_a_16_mb_board() {
    let mut flash = flash_of(LARGE);
    let mut packs = scan(&mut flash, V1);
    assert_eq!((codes(&packs).len(), packs.capacity()), (0, 11));
    for (seed, code) in (0..).zip(PackCode::ALL) {
        add(&mut packs, &mut flash, code, V1, &pack_bytes(seed, 28_608)).unwrap();
    }
    assert_eq!(codes(&packs), PackCode::ALL);
    // One place is spare: each can be replaced, twice round all the places.
    for (seed, code) in (100..).zip(PackCode::ALL.into_iter().cycle().take(24)) {
        let new = pack_bytes(seed, 5000);
        add(&mut packs, &mut flash, code, V2, &new).unwrap();
        assert_eq!(read(&mut packs, &mut flash, code), Some(new));
        assert_eq!(packs.kept().count(), 11);
    }
    let mut again = scan(&mut flash, V2);
    for code in PackCode::ALL {
        let pack = read(&mut again, &mut flash, code);
        assert!(pack.is_some() && pack == read(&mut packs, &mut flash, code));
    }
    assert_others_untouched(&flash);
}

/// The reads of a start with every pack as large as those of the site.
#[test]
fn a_start_with_every_pack_reads_133_times() {
    let mut flash = flash_of(LARGE);
    let mut packs = scan(&mut flash, V1);
    for code in PackCode::ALL {
        add(&mut packs, &mut flash, code, V1, &pack_bytes(1, 21_134)).unwrap();
    }
    let before = flash.stats().reads;
    scan(&mut flash, V1);
    assert_eq!(flash.stats().reads - before, 12 + 11 * 11);
}

/// Scenario "Packs stored by a former version", and the way back: an older image knows four places.
#[test]
fn scenario_packs_of_the_first_four_places_are_kept() {
    let mut flash = flash_of(LARGE);
    let area = area(&flash);
    let four = PackArea { places: 4, ..area };
    let mut packs = scan_of(four, &mut flash, V1);
    let former = [PackCode::Fr, PackCode::De, PackCode::It];
    for (seed, code) in (0..).zip(former) {
        add(&mut packs, &mut flash, code, V1, &pack_bytes(seed, 5000)).unwrap();
    }
    let mut packs = scan(&mut flash, V2);
    assert_eq!(codes(&packs), former);
    for code in PackCode::ALL {
        if !former.contains(&code) {
            add(&mut packs, &mut flash, code, V2, &pack_bytes(50, 5000)).unwrap();
        }
    }
    assert_eq!(scan(&mut flash, V2).kept().count(), 11);
    let mut older = scan_of(four, &mut flash, V1);
    assert!(older.kept().count() <= 3);
    add(
        &mut older,
        &mut flash,
        PackCode::Fr,
        V1,
        &pack_bytes(60, 5000),
    )
    .unwrap();
    // The older one cleared the fourth place, as it does, and touched no further one.
    let mut newer = scan(&mut flash, V1);
    assert_eq!(newer.kept().count(), 10);
    assert_eq!(
        read(&mut newer, &mut flash, PackCode::Fr),
        Some(pack_bytes(60, 5000))
    );
    assert_others_untouched(&flash);
}

/// "Power cut at any point", into a place after the certificate.
#[test]
fn a_power_cut_in_a_further_place_keeps_every_language() {
    let mut start = flash_of(LARGE);
    let mut packs = scan(&mut start, V1);
    let old = pack_bytes(1, 3000);
    for code in PackCode::ALL.into_iter().take(5) {
        add(&mut packs, &mut start, code, V1, &old).unwrap();
    }
    let new = pack_bytes(2, 9001);
    let (mut kept_old, mut kept_new) = (0, 0);
    for cut in (0..).step_by(16 * FLASH_WORD) {
        let mut flash = copy(&start);
        let mut packs = scan(&mut flash, V2);
        packs.last = 4;
        flash.cut_after = Some(cut);
        let done = add(&mut packs, &mut flash, PackCode::Nl, V2, &new).is_ok()
            && flash.cut_after != Some(0);
        flash.cut_after = None;
        let mut again = scan(&mut flash, V2);
        assert_eq!(again.kept().count(), 5, "cut at {cut}");
        for (_, pack) in again.clone().kept() {
            let bytes = read(&mut again, &mut flash, pack.code).unwrap();
            let replaced = pack.code == PackCode::Nl && bytes == new;
            assert!(replaced || bytes == old, "cut at {cut}");
            kept_new += usize::from(replaced);
            kept_old += usize::from(pack.code == PackCode::Nl && !replaced);
        }
        assert_others_untouched(&flash);
        if done {
            assert_eq!(packs.find(PackCode::Nl).unwrap().0.place, 5);
            break;
        }
    }
    assert!(kept_old > 100 && kept_new > 10, "{kept_old} {kept_new}");
}

/// A copy that follows the list allocates nothing and says the same.
#[test]
fn a_copy_follows_the_list() {
    let mut flash = flash_of(LARGE);
    let mut packs = scan(&mut flash, V1);
    let mut shown = packs.clone();
    let at = shown.places.as_ptr();
    add(&mut packs, &mut flash, PackCode::Ko, V1, &[1, 2, 3]).unwrap();
    shown.follow(&packs);
    assert_eq!(shown.find(PackCode::Ko), packs.find(PackCode::Ko));
    assert!(shown.find(PackCode::Ko).is_some());
    assert_eq!((shown.places.as_ptr(), shown.last), (at, packs.last));
}

#[test]
fn no_pack_area_in_a_missing_small_overlapped_or_malformed_partition() {
    let flash_size = 0x40_0000;
    for bad in [
        table(&[]),
        table(&[(1, 0x02, BASE, 32 * S)]),
        table(&[(1, 0x82, BASE, 30 * S)]),
        table(&[(1, 0x82, BASE + 1, 32 * S)]),
        table(&[(1, 0x82, BASE, 32 * S + 1)]),
        table(&[(1, 0x82, 0, 32 * S)]),
        table(&[(1, 0x82, flash_size - 31 * S, 32 * S)]),
        table(&[(1, 0x82, u32::MAX - S + 1, 32 * S)]),
        table(&[(1, 0x82, BASE, 32 * S), (1, 0x02, BASE + 29 * S, 2 * S)]),
        table(&[(0, 0x10, BASE - S, 4 * S), (1, 0x82, BASE, 32 * S)]),
        table(&[(1, 0x82, BASE, 32 * S), (1, 0x02, u32::MAX, 2)]),
    ] {
        assert_eq!(find_pack_area(&bad, flash_size), None, "{bad:?}");
    }
    assert_eq!(find_pack_area(&[0x50; 40], flash_size), None);
}

#[test]
fn a_pack_is_stored_read_back_and_found_again_at_the_start() {
    for len in [1, 2, 1023, 1024, 4095, 4096, 4097, 20_537, 28_607, 28_608] {
        let (mut flash, bytes) = (flash(), pack_bytes(7, len));
        let mut packs = scan(&mut flash, V1);
        assert_eq!(codes(&packs), [], "another file system holds nothing");
        add(&mut packs, &mut flash, PackCode::Ja, V1, &bytes).unwrap();
        assert_eq!(read(&mut packs, &mut flash, PackCode::Ja).unwrap(), bytes);
        let before = flash.stats();
        let mut again = scan(&mut flash, V2);
        assert_eq!(
            flash.stats().erases,
            before.erases,
            "nothing erased at boot"
        );
        assert_eq!(flash.stats().writes, before.writes);
        let (_, pack) = again.find(PackCode::Ja).unwrap();
        assert_eq!((pack.version(), pack.source), (V1, PackSource::Site));
        assert_eq!(read(&mut again, &mut flash, PackCode::Ja).unwrap(), bytes);
        assert_others_untouched(&flash);
    }
}

#[test]
fn every_call_is_one_sector_erased_or_1024_bytes_written_or_2048_read() {
    let mut flash = flash();
    let mut packs = scan(&mut flash, V1);
    let bytes = pack_bytes(1, 28_608);
    let mut addition = packs
        .addition(PackCode::Fr, V1, PackSource::Site, 28_608)
        .unwrap();
    let mut block = buffer(&bytes[..FLASH_SECTOR]);
    let mut taken = FLASH_SECTOR;
    loop {
        match addition.next(&mut block).unwrap() {
            PackNext::Call(mut op) => {
                match &op {
                    PackOp::Write { len, .. } => assert!(*len <= 1024),
                    PackOp::ReadBack { len, .. } => assert!(*len <= 2048),
                    _ => {}
                }
                let before = flash.stats();
                assert!(block_on(packs.perform(&mut flash, &mut op)));
                let after = flash.stats();
                let calls = after.reads + after.writes + after.erases;
                assert_eq!(calls - before.reads - before.writes - before.erases, 1);
                addition.back(op, true, &mut block).unwrap();
            }
            PackNext::Fill(n) => {
                block.extend_from_slice(&bytes[taken..taken + n]);
                taken += n;
            }
            PackNext::Stored => break,
        }
    }
    assert_eq!(taken, 28_608);
}

#[test]
fn three_languages_are_kept_and_each_can_be_replaced() {
    let mut flash = flash();
    let mut packs = scan(&mut flash, V1);
    let all = [PackCode::Fr, PackCode::De, PackCode::It];
    for (seed, code) in (0..).zip(all) {
        add(&mut packs, &mut flash, code, V1, &pack_bytes(seed, 5000)).unwrap();
    }
    assert!(packs
        .addition(PackCode::Es, V1, PackSource::Site, 100)
        .is_none());
    for round in 0..4 {
        let new = pack_bytes(100 + round, 6000);
        add(&mut packs, &mut flash, PackCode::De, V2, &new).unwrap();
        assert_eq!(read(&mut packs, &mut flash, PackCode::De).unwrap(), new);
        assert_eq!(packs.kept().count(), 3);
        let mut again = scan(&mut flash, V2);
        assert_eq!(read(&mut again, &mut flash, PackCode::De).unwrap(), new);
        assert_eq!(again.kept().count(), 3);
    }
    assert_eq!(
        read(&mut packs, &mut flash, PackCode::Fr).unwrap(),
        pack_bytes(0, 5000)
    );
    assert_others_untouched(&flash);
    for len in [0, 28_609] {
        assert!(packs
            .addition(PackCode::Fr, V1, PackSource::Site, len)
            .is_none());
    }
}

#[test]
fn additions_use_the_free_places_in_turn() {
    let mut flash = flash();
    let mut packs = scan(&mut flash, V1);
    let mut used = Vec::new();
    for _ in 0..10 {
        add(&mut packs, &mut flash, PackCode::Fr, V1, &[1, 2, 3]).unwrap();
        used.push(packs.find(PackCode::Fr).unwrap().0.place);
        assert!(remove(&mut packs, &mut flash, PackCode::Fr));
    }
    assert_eq!(used, [0, 1, 2, 3, 0, 1, 2, 3, 0, 1]);
    assert_eq!(codes(&scan(&mut flash, V1)), []);
    assert_others_untouched(&flash);
}

/// `fr` of V1 kept beside `de`, and the replacement of `fr` by V2.
fn before_a_replacement() -> (Flash, Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut flash = flash();
    let mut packs = scan(&mut flash, V1);
    let (old, other, new) = (
        pack_bytes(1, 6000),
        pack_bytes(2, 3000),
        pack_bytes(3, 9001),
    );
    add(&mut packs, &mut flash, PackCode::Fr, V1, &old).unwrap();
    add(&mut packs, &mut flash, PackCode::De, V1, &other).unwrap();
    (flash, old, other, new)
}

fn copy(flash: &Flash) -> Flash {
    RamFlash::new(flash.bytes().to_vec())
}

/// Scenario "Power cut at any point": at each flash word, and inside each erase.
#[test]
fn scenario_power_cut_at_any_point() {
    let (start, old, other, new) = before_a_replacement();
    let (mut kept_old, mut kept_new) = (0, 0);
    for cut in (0..).step_by(FLASH_WORD) {
        let mut flash = copy(&start);
        let mut packs = scan(&mut flash, V2);
        flash.cut_after = Some(cut);
        let done = add(&mut packs, &mut flash, PackCode::Fr, V2, &new).is_ok()
            && flash.cut_after != Some(0);
        flash.cut_after = None;
        let mut again = scan(&mut flash, V2);
        let fr = read(&mut again, &mut flash, PackCode::Fr).expect("fr is never lost");
        assert!(fr == old || fr == new, "cut at {cut}");
        kept_old += usize::from(fr == old);
        kept_new += usize::from(fr == new);
        assert_eq!(read(&mut again, &mut flash, PackCode::De).unwrap(), other);
        assert_eq!(again.kept().count(), 2);
        if done {
            break;
        }
    }
    assert!(kept_old > 1000 && kept_new > 100, "{kept_old} {kept_new}");
}

/// Scenario "Write that fails": every call of an addition, one at a time.
#[test]
fn scenario_write_that_fails() {
    let (start, old, _, new) = before_a_replacement();
    let mut failed = 0;
    for n in 0.. {
        let mut flash = copy(&start);
        let mut packs = scan(&mut flash, V2);
        let s = flash.stats();
        flash.fail_call = Some(s.reads + s.writes + s.erases + n);
        let result = add(&mut packs, &mut flash, PackCode::Fr, V2, &new);
        let s = flash.stats();
        let reached = s.reads + s.writes + s.erases > flash.fail_call.unwrap();
        flash.fail_call = None;
        let fr = read(&mut packs, &mut flash, PackCode::Fr).unwrap();
        match result {
            Err(PackFailed) => {
                failed += 1;
                assert_eq!(fr, old, "call {n}");
            }
            Ok(()) => assert_eq!(fr, new, "call {n}"),
        }
        // After a restart the former or the new one, whole. The new one can show after a failure
        // only when its description was written: a removal then erases it too.
        let mut again = scan(&mut flash, V2);
        let restarted = read(&mut again, &mut flash, PackCode::Fr).unwrap();
        assert!(restarted == old || restarted == new, "call {n}");
        assert!(result.is_err() || restarted == fr, "call {n}");
        assert!(remove(&mut packs, &mut flash, PackCode::Fr));
        assert_eq!(codes(&scan(&mut flash, V2)), [PackCode::De], "call {n}");
        if !reached {
            break;
        }
    }
    // The erase of the former description is the only call that may fail unseen.
    assert!(failed > 10);
}

/// A write that reports success and changes nothing is seen by the read back.
#[test]
fn a_dropped_write_is_not_listed() {
    let (start, old, _, new) = before_a_replacement();
    // Of the writes and erases of the addition: the erase, the data writes, the description.
    for n in 0..14 {
        let mut flash = copy(&start);
        let mut packs = scan(&mut flash, V2);
        let s = flash.stats();
        let first = s.writes + s.erases + n;
        flash.drop_calls = first..first + 1;
        let result = add(&mut packs, &mut flash, PackCode::Fr, V2, &new);
        flash.drop_calls = 0..0;
        let mut again = scan(&mut flash, V2);
        let fr = read(&mut again, &mut flash, PackCode::Fr).unwrap();
        // A dropped erase of an already used place can leave words that a write only clears:
        // whatever happened, what is listed is whole.
        assert!(
            fr == old || (fr == new && result.is_ok()),
            "call {n}: {result:?}"
        );
        assert_eq!(read(&mut packs, &mut flash, PackCode::Fr).unwrap(), fr);
    }
}

#[test]
fn scenario_damaged_pack() {
    let (start, _, other, _) = before_a_replacement();
    // A byte of the pack of `fr` (place 0), its first, its last, and each part of its description.
    let first = area(&start).start as usize;
    let description = first + DESCRIPTION_AT as usize;
    for at in [
        first,
        first + 5999,
        description,
        description + 4,
        description + 6,
        description + 12,
        description + 63,
    ] {
        let mut flash = copy(&start);
        flash.bytes_mut()[at] ^= 1;
        let mut packs = scan(&mut flash, V1);
        assert_eq!(codes(&packs), [PackCode::De], "byte {at}");
        assert_eq!(read(&mut packs, &mut flash, PackCode::De).unwrap(), other);
    }
}

/// A description with its CRC right and a field that this image does not know reads as free.
#[test]
fn an_unknown_source_code_or_format_reads_as_free() {
    let (start, ..) = before_a_replacement();
    let description = area(&start).start as usize + DESCRIPTION_AT as usize;
    for (at, value) in [
        (3, 2),
        (4, PackCode::ALL.len() as u8),
        (5, 0),
        (5, 2), // an installer's, until 10.1
        (5, 3),
        (7, 0x70), // longer than a pack
    ] {
        let mut flash = copy(&start);
        let bytes = &mut flash.bytes_mut()[description..description + DESCRIPTION];
        bytes[at] = value;
        let crc = crc32(&bytes[..60]);
        bytes[60..].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(codes(&scan(&mut flash, V1)), [PackCode::De], "{at} {value}");
    }
}

/// The former description stayed: two packs of `fr`.
fn two_of_one_language() -> (Flash, Vec<u8>, Vec<u8>) {
    let (mut flash, old, _, new) = before_a_replacement();
    let mut packs = scan(&mut flash, V2);
    let mut addition = packs
        .addition(PackCode::Fr, V2, PackSource::Site, new.len() as u32)
        .unwrap();
    // Up to the listing, without the calls that retire the former pack.
    let mut block = buffer(&new[..FLASH_SECTOR]);
    let mut taken = FLASH_SECTOR;
    loop {
        match addition.next(&mut block).unwrap() {
            PackNext::Call(mut op) => {
                let listing = matches!(op, PackOp::List { .. });
                assert!(block_on(packs.perform(&mut flash, &mut op)));
                addition.back(op, true, &mut block).unwrap();
                if listing {
                    break;
                }
            }
            PackNext::Fill(n) => {
                block.extend_from_slice(&new[taken..taken + n]);
                taken += n;
            }
            PackNext::Stored => unreachable!(),
        }
    }
    (flash, old, new)
}

#[test]
fn of_two_packs_of_one_language_the_version_of_the_image_wins_else_the_first() {
    let (mut flash, old, new) = two_of_one_language();
    for (version, expected) in [(V1, &old), (V2, &new), ("v9.9.9", &old)] {
        let mut packs = scan(&mut flash, version);
        assert_eq!(packs.kept().count(), 2, "fr once, and de");
        assert_eq!(
            &read(&mut packs, &mut flash, PackCode::Fr).unwrap(),
            expected
        );
    }
    // A removal erases both, the listed one last: a cut between them brings nothing older back.
    let mut packs = scan(&mut flash, V2);
    let listed = packs.find(PackCode::Fr).unwrap().0.place;
    let places = removal(&packs, PackCode::Fr);
    assert_eq!((places.len(), places.last()), (2, Some(&listed)));
    assert!(block_on(
        packs.perform(&mut flash, &mut PackOp::Drop { place: places[0] })
    ));
    let mut cut = scan(&mut flash, V2);
    assert_eq!(read(&mut cut, &mut flash, PackCode::Fr).unwrap(), new);
    assert!(remove(&mut packs, &mut flash, PackCode::Fr));
    assert_eq!(codes(&scan(&mut flash, V2)), [PackCode::De]);
}

#[test]
fn a_removal_that_fails_unlists_the_pack_and_can_be_asked_again() {
    let (mut flash, ..) = before_a_replacement();
    let mut packs = scan(&mut flash, V1);
    flash.fail_writes = true;
    assert!(!remove(&mut packs, &mut flash, PackCode::Fr));
    assert_eq!(codes(&packs), [PackCode::De]);
    flash.fail_writes = false;
    assert!(remove(&mut packs, &mut flash, PackCode::Fr));
    assert_eq!(codes(&scan(&mut flash, V1)), [PackCode::De]);
    assert!(remove(&mut packs, &mut flash, PackCode::Es), "not kept");
}

/// Scenario "Pack replaced while it is read".
#[test]
fn scenario_pack_replaced_or_removed_while_it_is_read() {
    let (mut flash, _, _, new) = before_a_replacement();
    let mut packs = scan(&mut flash, V2);
    let piece = |pack| PackOp::Read {
        pack,
        at: 2048,
        block: vec![0; PACK_READ],
        len: 2048,
    };
    let (at, _) = packs.find(PackCode::Fr).unwrap();
    assert!(block_on(packs.perform(&mut flash, &mut piece(at))));
    add(&mut packs, &mut flash, PackCode::Fr, V2, &new).unwrap();
    assert!(!block_on(packs.perform(&mut flash, &mut piece(at))));
    // Its place taken by another language: still no byte.
    for code in [PackCode::Es, PackCode::De, PackCode::Es, PackCode::De] {
        add(&mut packs, &mut flash, code, V2, &new).unwrap();
        assert!(!block_on(packs.perform(&mut flash, &mut piece(at))));
    }
    let (at, _) = packs.find(PackCode::Fr).unwrap();
    assert!(remove(&mut packs, &mut flash, PackCode::Fr));
    let reads = flash.stats().reads;
    assert!(!block_on(packs.perform(&mut flash, &mut piece(at))));
    assert_eq!(flash.stats().reads, reads);
}

/// Runs `calls` flash calls of the addition of `bytes`, and leaves it there. Returns its calls.
fn run_calls(
    packs: &mut Packs,
    flash: &mut Flash,
    code: PackCode,
    bytes: &[u8],
    calls: usize,
) -> Vec<PackOp> {
    let mut addition = packs
        .addition(code, V2, PackSource::Site, bytes.len() as u32)
        .expect("a place");
    let mut block = buffer(&bytes[..bytes.len().min(FLASH_SECTOR)]);
    let mut taken = block.len();
    let mut made = Vec::new();
    while made.len() < calls {
        match addition.next(&mut block).unwrap() {
            PackNext::Call(mut op) => {
                let ok = block_on(packs.perform(flash, &mut op));
                made.push(op.clone());
                addition.back(op, ok, &mut block).unwrap();
            }
            PackNext::Fill(n) => {
                block.extend_from_slice(&bytes[taken..taken + n]);
                taken += n;
            }
            PackNext::Stored => break,
        }
    }
    made
}

/// The replacement of `fr` is 21 calls: left after each, then a restart and another addition.
#[test]
fn an_addition_left_at_any_call_keeps_one_whole_pack_of_each_language() {
    let (start, old, other, new) = before_a_replacement();
    for calls in 0..=21 {
        let mut flash = copy(&start);
        let mut packs = scan(&mut flash, V2);
        let made = run_calls(&mut packs, &mut flash, PackCode::Fr, &new, calls);
        assert_eq!(made.len(), calls, "the addition has 21 calls");
        let fr = read(&mut packs, &mut flash, PackCode::Fr).unwrap();
        assert!(fr == old || (fr == new && calls >= 20), "call {calls}");
        let mut again = scan(&mut flash, V2);
        let restarted = read(&mut again, &mut flash, PackCode::Fr).unwrap();
        assert!(
            restarted == old || (restarted == new && calls >= 19),
            "call {calls}"
        );
        add(&mut again, &mut flash, PackCode::It, V2, &new).unwrap();
        let mut last = scan(&mut flash, V2);
        assert_eq!(codes(&last).len(), 3, "call {calls}");
        assert_eq!(
            read(&mut last, &mut flash, PackCode::Fr),
            Some(restarted),
            "call {calls}"
        );
        assert_eq!(
            read(&mut last, &mut flash, PackCode::De),
            Some(other.clone())
        );
        assert_eq!(read(&mut last, &mut flash, PackCode::It), Some(new.clone()));
    }
}

/// `fr` and `de` kept, and an addition of `es` left between its description and its listing, then
/// `it` added: a third language, without `es`.
#[test]
fn an_addition_drops_what_an_abandoned_one_of_another_language_described() {
    let (mut flash, _, _, new) = before_a_replacement();
    let mut packs = scan(&mut flash, V2);
    // Drop, 3 erases, 9 writes, 5 reads back, the description.
    let made = run_calls(&mut packs, &mut flash, PackCode::Es, &new, 19);
    assert!(matches!(made[18], PackOp::Describe { .. }));
    add(&mut packs, &mut flash, PackCode::It, V2, &new).unwrap();
    let mut held = codes(&scan(&mut flash, V2));
    held.sort_by_key(|code| code.number());
    assert_eq!(held, [PackCode::Fr, PackCode::De, PackCode::It]);
}

/// A description that cannot be read at the start, then another addition: four packs on the flash,
/// three listed, and the fourth one removed as any.
#[test]
fn no_more_than_three_are_listed_after_a_start() {
    let (mut flash, _, _, new) = before_a_replacement();
    let mut packs = scan(&mut flash, V1);
    add(&mut packs, &mut flash, PackCode::It, V1, &new).unwrap();
    // The description of `fr`, in the first place, is not read.
    let mut scanned = PackScan::new(area(&flash)).unwrap();
    let mut block = buffer(&[]);
    let s = flash.stats();
    flash.fail_call = Some(s.reads + s.writes + s.erases);
    while block_on(scanned.step(&mut flash, &mut block)).unwrap() {}
    flash.fail_call = None;
    let mut packs = scanned.finish(V1);
    assert_eq!(codes(&packs), [PackCode::De, PackCode::It]);
    // Not into the place of `fr`.
    packs.last = 2;
    add(&mut packs, &mut flash, PackCode::Es, V1, &new).unwrap();
    let mut again = scan(&mut flash, V1);
    assert_eq!(again.kept().count(), 3);
    let all = [PackCode::Fr, PackCode::De, PackCode::It, PackCode::Es];
    let left: Vec<PackCode> = all
        .into_iter()
        .filter(|&code| again.find(code).is_none())
        .collect();
    assert_eq!(left.len(), 1);
    assert_eq!(removal(&again, left[0]).len(), 1, "its place can be erased");
    assert!(remove(&mut again, &mut flash, left[0]));
    assert_eq!(scan(&mut flash, V1).kept().count(), 3);
}

#[test]
fn a_range_that_is_short_is_refused_and_nothing_of_the_former_sector_is_used() {
    let (start, old, _, new) = before_a_replacement();
    // The first range and the second, each one byte short.
    for (first, second) in [
        (FLASH_SECTOR - 1, FLASH_SECTOR),
        (FLASH_SECTOR, FLASH_SECTOR - 1),
    ] {
        let mut flash = copy(&start);
        let mut packs = scan(&mut flash, V2);
        let mut addition = packs
            .addition(PackCode::Fr, V2, PackSource::Site, new.len() as u32)
            .unwrap();
        let mut block = buffer(&new[..first]);
        let mut filled = false;
        let ended = loop {
            match addition.next(&mut block) {
                Err(failed) => break Err(failed),
                Ok(PackNext::Call(mut op)) => {
                    let ok = block_on(packs.perform(&mut flash, &mut op));
                    addition.back(op, ok, &mut block).unwrap();
                }
                Ok(PackNext::Fill(_)) if !filled => {
                    assert!(block.is_empty(), "the former sector is gone");
                    block.extend_from_slice(&new[FLASH_SECTOR..FLASH_SECTOR + second]);
                    filled = true;
                }
                Ok(PackNext::Fill(n)) => block.extend_from_slice(&new[..n]),
                Ok(PackNext::Stored) => break Ok(()),
            }
        };
        assert_eq!(ended, Err(PackFailed), "{first} {second}");
        assert_eq!(read(&mut packs, &mut flash, PackCode::Fr).unwrap(), old);
    }
}

#[test]
fn a_buffer_smaller_than_a_sector_is_refused_and_not_grown() {
    let (mut flash, _, _, new) = before_a_replacement();
    let mut scanned = PackScan::new(area(&flash)).unwrap();
    let mut small = Vec::with_capacity(FLASH_SECTOR - 1);
    assert_eq!(
        block_on(scanned.step(&mut flash, &mut small)),
        Err(PackFailed)
    );
    assert!(small.capacity() < FLASH_SECTOR);
    let packs = scan(&mut flash, V2);
    let mut addition = packs
        .addition(PackCode::Fr, V2, PackSource::Site, new.len() as u32)
        .unwrap();
    let mut small = new[..FLASH_SECTOR - 1].to_vec();
    small.shrink_to_fit();
    assert_eq!(addition.next(&mut small), Err(PackFailed));
}

/// "An old duplicate never outlives a newer one": retired in the order of a removal.
#[test]
fn the_former_places_are_retired_the_oldest_first() {
    let (mut flash, _, new) = two_of_one_language();
    let mut packs = scan(&mut flash, V2);
    // Not into the place of the former one.
    packs.last = 2;
    let order = removal(&packs, PackCode::Fr);
    let made = run_calls(&mut packs, &mut flash, PackCode::Fr, &new, usize::MAX);
    let listed = made
        .iter()
        .position(|op| matches!(op, PackOp::List { .. }))
        .unwrap();
    let dropped: Vec<u8> = made[listed..]
        .iter()
        .filter_map(|op| match op {
            PackOp::Drop { place } => Some(*place),
            _ => None,
        })
        .collect();
    assert_eq!((dropped.len(), &dropped), (2, &order));
}

#[test]
fn the_addition_says_when_its_pack_may_be_listed() {
    let (mut flash, _, _, new) = before_a_replacement();
    let mut packs = scan(&mut flash, V2);
    let mut addition = packs
        .addition(PackCode::Fr, V2, PackSource::Site, new.len() as u32)
        .unwrap();
    let mut block = buffer(&new[..FLASH_SECTOR]);
    let mut taken = FLASH_SECTOR;
    let mut described = false;
    loop {
        match addition.next(&mut block).unwrap() {
            PackNext::Call(mut op) => {
                described |= matches!(op, PackOp::Describe { .. });
                assert_eq!(addition.committed(), described, "{op:?}");
                assert!(block_on(packs.perform(&mut flash, &mut op)));
                addition.back(op, true, &mut block).unwrap();
            }
            PackNext::Fill(n) => {
                block.extend_from_slice(&new[taken..taken + n]);
                taken += n;
            }
            PackNext::Stored => break,
        }
    }
    assert!(addition.committed());
}

/// A sector that cannot be erased does not take every later addition.
#[test]
fn a_place_whose_first_erase_fails_is_not_taken_again_at_once() {
    let mut flash = flash();
    let mut packs = scan(&mut flash, V1);
    let mut used = Vec::new();
    for _ in 0..2 {
        flash.fail_writes = true;
        let made = {
            let mut addition = packs
                .addition(PackCode::Fr, V1, PackSource::Site, 3)
                .unwrap();
            let mut block = buffer(&[1, 2, 3]);
            let PackNext::Call(mut op) = addition.next(&mut block).unwrap() else {
                unreachable!()
            };
            assert!(!block_on(packs.perform(&mut flash, &mut op)));
            op
        };
        let PackOp::Drop { place } = made else {
            unreachable!()
        };
        used.push(place);
        flash.fail_writes = false;
    }
    assert_eq!(used, [0, 1]);
}

/// A removal asked for in a loop on a sector that cannot be erased: two erases, then none until the
/// next start, and an addition goes elsewhere.
#[test]
fn a_place_whose_drop_failed_twice_is_not_erased_again() {
    let (mut flash, _, _, new) = before_a_replacement();
    let mut packs = scan(&mut flash, V1);
    let erases = flash.stats().erases;
    let place = removal(&packs, PackCode::Fr)[0];
    flash.fail_writes = true;
    for asked in 1..=20 {
        assert!(!remove(&mut packs, &mut flash, PackCode::Fr));
        let tried = flash.stats().erases - erases;
        assert_eq!(tried, asked.min(2));
    }
    flash.fail_writes = false;
    assert!(!remove(&mut packs, &mut flash, PackCode::Fr), "given up");
    for code in [PackCode::Fr, PackCode::De, PackCode::Fr] {
        add(&mut packs, &mut flash, code, V1, &new).unwrap();
        let (at, _) = packs.find(code).unwrap();
        assert_ne!(at.place, place);
    }
    // The next start tries again.
    let mut again = scan(&mut flash, V1);
    for code in codes(&again) {
        assert!(remove(&mut again, &mut flash, code));
    }
}

/// A stale duplicate is on the flash already: a power cut in a removal brings no older pack back,
/// and one in an addition leaves a whole pack, never the oldest.
#[test]
fn a_power_cut_with_a_stale_duplicate_already_there() {
    let (start, old, new) = two_of_one_language();
    let third = pack_bytes(4, 5000);
    for removing in [true, false] {
        for cut in (0..).step_by(FLASH_WORD) {
            let mut flash = copy(&start);
            let mut packs = scan(&mut flash, V2);
            // Both former places stay until the new one is listed.
            packs.last = 2;
            flash.cut_after = Some(cut);
            let done = if removing {
                remove(&mut packs, &mut flash, PackCode::Fr)
            } else {
                add(&mut packs, &mut flash, PackCode::Fr, V2, &third).is_ok()
            } && flash.cut_after != Some(0);
            flash.cut_after = None;
            let mut again = scan(&mut flash, V2);
            let fr = read(&mut again, &mut flash, PackCode::Fr);
            let fine = match &fr {
                None => removing,
                Some(bytes) => *bytes == new || (!removing && *bytes == third),
            };
            assert!(fine && fr.as_ref() != Some(&old), "{removing} {cut}");
            if done {
                break;
            }
        }
    }
}

fn any_op(packs: Vec<PackRef>) -> impl Strategy<Value = PackOp> {
    let place = 0..14u8;
    let at = prop_oneof![0..40_000u32, any::<u32>()];
    let block = prop::collection::vec(any::<u8>(), 0..5000);
    let len = prop_oneof![0..5000usize, any::<usize>()];
    let any_pack = (0..10u8, any::<u32>()).prop_map(|(code, len)| Pack {
        code: PackCode::from_number(code).unwrap(),
        source: PackSource::Site,
        len,
        crc: 0,
        version: Pack::padded(V2),
    });
    let reader = (prop::sample::select(packs), any::<bool>(), 0..14u8, 0..4u32).prop_map(
        |(mut pack, alter, place, serial)| {
            if alter {
                pack = PackRef { place, serial };
            }
            pack
        },
    );
    prop_oneof![
        place.clone().prop_map(|place| PackOp::Drop { place }),
        (place.clone(), 0..12u8).prop_map(|(place, sector)| PackOp::Erase { place, sector }),
        (
            place.clone(),
            at.clone(),
            block.clone(),
            len.clone(),
            len.clone()
        )
            .prop_map(|(place, at, block, from, len)| PackOp::Write {
                place,
                at: at & !3,
                block,
                from,
                len: len & !3,
            }),
        (place.clone(), at.clone(), block.clone(), len.clone()).prop_map(
            |(place, at, block, len)| PackOp::ReadBack {
                place,
                at,
                block,
                len
            }
        ),
        (place.clone(), any_pack.clone())
            .prop_map(|(place, pack)| PackOp::Describe { place, pack }),
        (place, any_pack).prop_map(|(place, pack)| PackOp::List { place, pack }),
        (reader, at, block, len).prop_map(|(pack, at, block, len)| PackOp::Read {
            pack,
            at,
            block,
            len
        }),
    ]
}

proptest! {
    /// "No flash call for a pack leaves its places", and none but a drop changes a listed one.
    #[test]
    fn no_call_leaves_the_area_nor_changes_a_listed_pack(
        large in any::<bool>(),
        ops in {
            let (mut flash, ..) = before_a_replacement();
            let refs: Vec<PackRef> = scan(&mut flash, V1).kept().map(|(at, _)| at).collect();
            prop::collection::vec(any_op(refs), 1..60)
        }
    ) {
        let mut flash = flash_of(if large { LARGE } else { SMALL });
        let mut packs = scan(&mut flash, V1);
        let (fr, de) = (pack_bytes(1, 6000), pack_bytes(2, 3000));
        add(&mut packs, &mut flash, PackCode::Fr, V1, &fr).unwrap();
        add(&mut packs, &mut flash, PackCode::De, V1, &de).unwrap();
        for mut op in ops {
            if let PackOp::Drop { .. } = op {
                // A drop is a removal: left to the tests of it.
                continue;
            }
            block_on(packs.perform(&mut flash, &mut op));
        }
        assert_others_untouched(&flash);
        prop_assert_eq!(read(&mut packs, &mut flash, PackCode::Fr), Some(fr));
        prop_assert_eq!(read(&mut packs, &mut flash, PackCode::De), Some(de));
    }
}
