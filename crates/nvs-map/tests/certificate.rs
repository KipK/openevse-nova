//! The broker certificate in sector 30 of the data partition (change `m6-mqtt-tls`, design D2; spec
//! `config`), driven by the real job of `config`. L1.
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use config::{CertificateOp, Completion, ConfigManager, OpResult, Step, CERTIFICATE_MAX};
use nvs_map::{
    find_certificate_sector, find_history_sectors, Certificate, CertificateArea, RamFlash,
    CERTIFICATE_SECTOR, PARTITION_TABLE_LEN,
};
use proptest::prelude::*;

const SECTOR: usize = 0x1000;
/// The data partition of `min_spiffs.csv`, 32 sectors, and what lies around it.
const START: usize = 0xA000;
const AT: usize = START + 30 * SECTOR;
const FLASH_LEN: usize = START + 33 * SECTOR;
const GUARD: u8 = 0x5A;

type Flash = RamFlash<Vec<u8>>;

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0; 32];
    e[..4].copy_from_slice(&[0xAA, 0x50, kind, subtype]);
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e
}

fn table(entries: &[[u8; 32]]) -> Vec<u8> {
    let mut table = vec![0xFF; PARTITION_TABLE_LEN];
    for (to, from) in table.as_chunks_mut::<32>().0.iter_mut().zip(entries) {
        *to = *from;
    }
    table
}

fn spiffs(offset: u32, sectors: u32) -> [u8; 32] {
    entry(1, 0x82, offset, sectors * SECTOR as u32)
}

fn area() -> CertificateArea {
    let table = table(&[spiffs(START as u32, 32)]);
    find_certificate_sector(&table, FLASH_LEN as u32).expect("32 sectors")
}

/// Sector 30 holds `ours`, everything else the guard.
fn flash_of(ours: &[u8]) -> Flash {
    let mut bytes = vec![GUARD; FLASH_LEN];
    let sector = &mut bytes[AT..AT + SECTOR];
    sector.fill(0xFF);
    sector[..ours.len()].copy_from_slice(ours);
    RamFlash::new(bytes)
}

fn blank() -> Flash {
    flash_of(&[])
}

fn untouched_around(flash: &Flash) {
    let bytes = flash.bytes();
    assert!(
        bytes[..AT].iter().all(|&b| b == GUARD),
        "sectors 0 to 29 of the partition, and before it"
    );
    assert!(
        bytes[AT + SECTOR..].iter().all(|&b| b == GUARD),
        "sector 31, and after"
    );
}

fn load(flash: &mut Flash) -> Certificate {
    block_on(area().load(flash))
}

fn manager(flash: &mut Flash) -> ConfigManager {
    let mut c = ConfigManager::load(&[], [1, 2, 3]);
    c.image_confirmed();
    let marked = block_on(area().marked(flash));
    c.restore_certificate(Some(marked));
    c
}

/// The `config` task on a store or a removal, to its completion.
fn run(c: &mut ConfigManager, flash: &mut Flash, certificate: Option<&[u8]>) -> Completion {
    c.stage_certificate(certificate).expect("staged");
    for now in 0..10 {
        match c.poll_write(now).expect("the job is due") {
            Step::Certificate(mut op) => {
                let ok = block_on(area().perform(flash, &mut op));
                if let Some(completion) = c.done_certificate(now, op, ok) {
                    return completion;
                }
            }
            step => panic!("{step:?}"),
        }
    }
    panic!("the job never ends");
}

fn der(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_add(i as u8) | 1).collect()
}

#[test]
fn a_certificate_is_stored_read_back_replaced_and_removed() {
    let mut flash = blank();
    let mut c = manager(&mut flash);
    assert!(!c.certificate_set());
    assert_eq!(load(&mut flash), Certificate::None);
    for der in [der(1, 701), der(2, CERTIFICATE_MAX), der(3, 1)] {
        let stored = run(&mut c, &mut flash, Some(&der));
        assert_eq!(stored, Completion::CertificateStored);
        assert!(c.certificate_set() && manager(&mut flash).certificate_set());
        assert_eq!(load(&mut flash), Certificate::Stored(der));
        untouched_around(&flash);
    }
    assert_eq!(run(&mut c, &mut flash, None), Completion::CertificateStored);
    assert!(!c.certificate_set() && !manager(&mut flash).certificate_set());
    assert_eq!(load(&mut flash), Certificate::None);
    untouched_around(&flash);
}

/// One flash call per step: erase, write, read back, mark.
#[test]
fn a_store_is_four_flash_calls() {
    let mut flash = blank();
    let mut c = manager(&mut flash);
    c.stage_certificate(Some(&der(1, 900))).unwrap();
    let mut calls = Vec::new();
    while let Some(Step::Certificate(mut op)) = c.poll_write(0) {
        let before = flash.stats();
        let ok = block_on(area().perform(&mut flash, &mut op));
        let after = flash.stats();
        calls.push((
            after.erases - before.erases,
            after.writes - before.writes,
            after.reads - before.reads,
        ));
        c.done_certificate(0, op, ok);
    }
    assert_eq!(calls, [(1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 1, 0)]);
}

/// Spec "Power cut during a store": at each flash word of the writes and at each byte of the erase,
/// the first certificate, the second one or none, and another one can be stored.
#[test]
fn scenario_power_cut_during_a_store() {
    let (first, second) = (der(1, 600), der(2, 801));
    let written = {
        let mut flash = blank();
        run(&mut manager(&mut flash), &mut flash, Some(&first));
        flash.bytes()[AT..AT + SECTOR].to_vec()
    };
    // The erase, then the words written: the mark, the rest.
    let budget = SECTOR + 4 + (8 + second.len()).next_multiple_of(4);
    for cut in (0..=SECTOR).chain((SECTOR..=budget).step_by(4)) {
        let mut flash = flash_of(&written);
        let mut c = manager(&mut flash);
        flash.cut_after = Some(cut);
        run(&mut c, &mut flash, Some(&second));
        flash.cut_after = None;
        let after = load(&mut flash);
        assert!(
            [
                Certificate::None,
                Certificate::Stored(first.clone()),
                Certificate::Stored(second.clone())
            ]
            .contains(&after),
            "cut after {cut}: {after:?}"
        );
        assert_eq!(
            cut == 0,
            after == Certificate::Stored(first.clone()),
            "{cut}"
        );
        assert_eq!(
            cut == budget,
            after == Certificate::Stored(second.clone()),
            "{cut}"
        );
        let mut c = manager(&mut flash);
        let third = der(3, 500);
        assert_eq!(
            run(&mut c, &mut flash, Some(&third)),
            Completion::CertificateStored
        );
        assert_eq!(load(&mut flash), Certificate::Stored(third));
        untouched_around(&flash);
    }
}

/// A real cut during an erase may leave the mark and take what follows it, in any order: the
/// certificate is then damaged, never absent and never handed out, and another one can be stored.
#[test]
fn a_cut_erase_that_keeps_the_mark_leaves_it_damaged() {
    let stored = {
        let mut flash = blank();
        run(&mut manager(&mut flash), &mut flash, Some(&der(1, 600)));
        flash.bytes()[AT..AT + SECTOR].to_vec()
    };
    for erased in [4..8, 4..SECTOR, 8..12, 12..13, 300..SECTOR, 611..612] {
        let mut bytes = stored.clone();
        bytes[erased.clone()].fill(0xFF);
        let mut flash = flash_of(&bytes);
        assert_eq!(load(&mut flash), Certificate::Damaged, "{erased:?}");
        let mut c = manager(&mut flash);
        assert!(c.certificate_set());
        assert_eq!(
            run(&mut c, &mut flash, Some(&der(2, 300))),
            Completion::CertificateStored
        );
        assert_eq!(load(&mut flash), Certificate::Stored(der(2, 300)));
    }
}

/// Everything a store needs is held before its erase.
#[test]
fn a_store_is_allocated_before_the_erase() {
    let mut c = manager(&mut blank());
    c.stage_certificate(Some(&der(1, 901))).unwrap();
    let Some(Step::Certificate(CertificateOp::Erase { then: Some(staged) })) = c.poll_write(0)
    else {
        panic!("not the erase")
    };
    assert_eq!(staged.image.len(), 912);
    assert_eq!(staged.read_back.len(), staged.image.len());
}

/// Spec "Failed write": refused, and what is reported is what the sector holds.
#[test]
fn scenario_failed_write() {
    let first = der(1, 300);
    let stored = {
        let mut flash = blank();
        run(&mut manager(&mut flash), &mut flash, Some(&first));
        flash.bytes()[AT..AT + SECTOR].to_vec()
    };
    // Counted from the start of the store: the erase, the write, the read back, the mark.
    for (failing, left) in [(0, true), (1, false), (2, false), (3, false)] {
        let mut flash = flash_of(&stored);
        let mut c = manager(&mut flash);
        let reads = flash.stats().reads;
        flash.fail_call = Some(reads + failing);
        let completion = run(&mut c, &mut flash, Some(&der(2, 300)));
        assert_eq!(completion, Completion::CertificateRefused, "call {failing}");
        assert_eq!(c.certificate_set(), left, "call {failing}");
        let expected = if left {
            Certificate::Stored(first.clone())
        } else {
            Certificate::None
        };
        assert_eq!(load(&mut flash), expected, "call {failing}");
        untouched_around(&flash);
    }
}

/// A write that reports success and changes nothing is caught by the read back.
#[test]
fn a_dropped_write_stores_nothing() {
    let mut flash = blank();
    let mut c = manager(&mut flash);
    flash.drop_calls = 1..2;
    let completion = run(&mut c, &mut flash, Some(&der(1, 300)));
    assert_eq!(completion, Completion::CertificateRefused);
    assert!(!c.certificate_set());
    assert_eq!(load(&mut flash), Certificate::None);
}

/// Spec "Data of another firmware".
#[test]
fn scenario_data_of_another_firmware() {
    let littlefs = [&[0x01, 0, 0, 0], &b"littlefs"[..], &[0x2F; 100]].concat();
    for bytes in [&littlefs[..], &[0; SECTOR], &[GUARD; SECTOR]] {
        let mut flash = flash_of(bytes);
        assert!(!manager(&mut flash).certificate_set());
        assert_eq!(load(&mut flash), Certificate::None);
    }
}

/// Spec "Damaged certificate": the mark is there, so it is stored, and it is never handed out.
#[test]
fn scenario_damaged_certificate() {
    let mut flash = blank();
    run(&mut manager(&mut flash), &mut flash, Some(&der(1, 400)));
    let good = flash.bytes()[AT..AT + SECTOR].to_vec();
    for at in 4..12 + 400 {
        let mut flash = flash_of(&good);
        flash.bytes_mut()[AT + at] ^= 0x10;
        assert_eq!(load(&mut flash), Certificate::Damaged, "byte {at}");
        assert!(manager(&mut flash).certificate_set(), "byte {at}");
    }
    // A mark that cannot be read counts as a damaged certificate.
    let mut flash = flash_of(&good);
    flash.fail_call = Some(0);
    assert!(manager(&mut flash).certificate_set());
    let mut flash = flash_of(&good);
    flash.fail_call = Some(0);
    assert_eq!(load(&mut flash), Certificate::Damaged);
    // Removed, or replaced.
    let mut flash = flash_of(b"NvC\x01garbage");
    let mut c = manager(&mut flash);
    assert_eq!(load(&mut flash), Certificate::Damaged);
    assert_eq!(run(&mut c, &mut flash, None), Completion::CertificateStored);
    assert_eq!(load(&mut flash), Certificate::None);
}

/// Both partition tables of Nova hold sector 30, and the history stays apart from it.
#[test]
fn both_partition_tables() {
    for (start, size, flash_size) in [
        (0x3D_0000, 0x2_0000, 0x40_0000),
        (0xC9_0000, 0x36_0000, 0x100_0000),
    ] {
        let table = table(&[entry(1, 0x82, start, size)]);
        let area = find_certificate_sector(&table, flash_size).expect("a sector");
        let at = start + CERTIFICATE_SECTOR * SECTOR as u32;
        assert_eq!(area.range(), at..at + SECTOR as u32);
        let history = find_history_sectors(&table, flash_size).expect("two sectors");
        assert!(history.range().end <= area.range().start);
        assert!(area.range().end < start + size, "not the last sector");
    }
}

#[test]
fn a_smaller_or_malformed_table_gives_no_sector() {
    let find =
        |entries: &[[u8; 32]]| find_certificate_sector(&table(entries), FLASH_LEN as u32).is_some();
    let start = START as u32;
    assert!(find(&[spiffs(start, 32)]));
    // Sector 30 would be the last one, or is not there.
    assert!(!find(&[spiffs(start, 31)]));
    assert!(!find(&[spiffs(start, 30)]));
    assert!(!find(&[]));
    assert!(!find(&[entry(1, 0x81, start, 32 * SECTOR as u32)]));
    assert!(!find(&[spiffs(start + 1, 32)]), "not aligned");
    assert!(!find(&[spiffs(0, 32)]), "over the table");
    assert!(!find(&[spiffs(start, 40)]), "past the flash");
    assert!(
        !find(&[entry(1, 0x82, start, u32::MAX - 0xFFF)]),
        "overflow"
    );
    // Another partition over sector 30.
    let other = entry(1, 2, AT as u32, SECTOR as u32);
    assert!(!find(&[spiffs(start, 32), other]));
}

proptest! {
    /// Whatever the sector holds, no panic, and a certificate only within its bound.
    #[test]
    fn any_sector_is_read_without_a_panic(
        marked in any::<bool>(),
        mut bytes in proptest::collection::vec(any::<u8>(), 0..2100),
    ) {
        if marked && bytes.len() >= 4 {
            bytes[..4].copy_from_slice(b"NvC\x01");
        }
        let mut flash = flash_of(&bytes);
        if let Certificate::Stored(der) = load(&mut flash) {
            prop_assert!((1..=CERTIFICATE_MAX).contains(&der.len()));
        }
    }
}

/// A job that is not the one in flight, and the record path, leave it alone.
#[test]
fn a_certificate_job_is_not_a_record_operation() {
    let mut flash = blank();
    let mut c = manager(&mut flash);
    c.stage_certificate(Some(&der(1, 10))).unwrap();
    let Some(Step::Certificate(op)) = c.poll_write(0) else {
        panic!("the erase");
    };
    assert!(c.poll_write(0).is_none() && c.certificate_busy());
    assert_eq!(
        c.done(0, config::RecordKey::Mqtt, OpResult::unlatched(true)),
        None
    );
    assert!(c.certificate_busy());
    assert_eq!(c.done_certificate(0, op, true), None);
    assert!(matches!(
        c.poll_write(0),
        Some(Step::Certificate(CertificateOp::Write(_)))
    ));
}
