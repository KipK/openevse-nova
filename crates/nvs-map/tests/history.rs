//! The rows of the session history on flash (change `m4-session-history`, design D3, D4; spec
//! `session-history`). L1.
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use config::{HistoryOp, HistoryResult, HistoryStorage};
use embedded_storage_async::nor_flash::{ErrorType, NorFlash, ReadNorFlash};
use evse_core::energy::ClosedSession;
use nvs_map::{
    find_history_sectors, HistoryArea, HistoryScan, HistoryStore, RamFlash, RamFlashError,
    PARTITION_TABLE_LEN,
};
use proptest::prelude::*;

/// One sector before the partition, three sectors of it, the two first being ours.
const FLASH_LEN: usize = 0xD000;
const FIRST: usize = 0xA000;
const SECOND: usize = 0xB000;
const END: usize = 0xC000;
/// What the sectors around ours hold, and must keep.
const GUARD: u8 = 0x5A;

type Flash = RamFlash<Vec<u8>>;

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn area() -> HistoryArea {
    let mut table = vec![0xFF; PARTITION_TABLE_LEN];
    let entry = &mut table[..32];
    entry.fill(0);
    entry[..4].copy_from_slice(&[0xAA, 0x50, 0x01, 0x82]);
    entry[4..8].copy_from_slice(&(FIRST as u32).to_le_bytes());
    entry[8..12].copy_from_slice(&0x3000u32.to_le_bytes());
    find_history_sectors(&table, FLASH_LEN as u32).expect("three sectors")
}

fn flash_of(ours: u8) -> Flash {
    let mut bytes = vec![GUARD; FLASH_LEN];
    bytes[FIRST..END].fill(ours);
    RamFlash::new(bytes)
}

fn blank() -> Flash {
    flash_of(0xFF)
}

fn untouched_around(flash: &Flash) {
    let bytes = flash.bytes();
    assert!(bytes[..FIRST].iter().all(|&b| b == GUARD));
    assert!(bytes[END..].iter().all(|&b| b == GUARD));
}

/// A boot on these bytes: the store and the listed rows, oldest first.
fn boot(flash: &Flash) -> (HistoryStore, Vec<ClosedSession>) {
    let mut scan = HistoryScan::new(area());
    scan.add(&flash.bytes()[FIRST..SECOND]);
    scan.add(&flash.bytes()[SECOND..END]);
    let (store, rows) = scan.finish();
    (store, rows.collect())
}

fn listed(flash: &Flash) -> Vec<ClosedSession> {
    boot(flash).1
}

fn row(n: u32) -> ClosedSession {
    ClosedSession {
        started_at_s: 1_798_000_000 + n,
        charge_time_s: 60 + n,
        energy_wh: 100 + n,
    }
}

fn rows(range: std::ops::Range<u32>) -> Vec<ClosedSession> {
    range.map(row).collect()
}

fn newest_50(rows: &[ClosedSession]) -> &[ClosedSession] {
    &rows[rows.len().saturating_sub(50)..]
}

fn perform<F: NorFlash>(store: &mut HistoryStore, flash: &mut F, op: HistoryOp) -> HistoryResult {
    block_on(store.perform(flash, &op))
}

/// One step, which is one flash call at most.
fn step(store: &mut HistoryStore, flash: &mut Flash, n: u32) -> HistoryResult {
    let before = flash.stats();
    let result = perform(store, flash, HistoryOp::Store(row(n)));
    let after = flash.stats();
    assert!(after.writes + after.erases - before.writes - before.erases <= 1);
    assert_eq!(after.reads, before.reads);
    result
}

/// The steps of one row, as the `config` task runs them.
fn append(store: &mut HistoryStore, flash: &mut Flash, n: u32) {
    let mut result = step(store, flash, n);
    if result == HistoryResult::RowLeft {
        result = step(store, flash, n);
    }
    assert_eq!(result, HistoryResult::Done, "row {n}");
}

fn filled(count: u32) -> (HistoryStore, Flash) {
    let mut flash = blank();
    let mut store = boot(&flash).0;
    (0..count).for_each(|n| append(&mut store, &mut flash, n));
    (store, flash)
}

/// The write lands and is reported failed.
struct LostReply<'a>(&'a mut Flash);

impl ErrorType for LostReply<'_> {
    type Error = RamFlashError;
}

impl ReadNorFlash for LostReply<'_> {
    const READ_SIZE: usize = Flash::READ_SIZE;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), RamFlashError> {
        self.0.read(offset, bytes).await
    }

    fn capacity(&self) -> usize {
        self.0.capacity()
    }
}

impl NorFlash for LostReply<'_> {
    const WRITE_SIZE: usize = Flash::WRITE_SIZE;
    const ERASE_SIZE: usize = Flash::ERASE_SIZE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), RamFlashError> {
        self.0.write(offset, bytes).await?;
        Err(RamFlashError::Injected)
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), RamFlashError> {
        self.0.erase(from, to).await?;
        Err(RamFlashError::Injected)
    }
}

/// Bytes that no row nor erase produced.
fn garbage(bytes: &mut [u8], seed: u32) {
    let mut x = seed | 1;
    for b in bytes {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        *b = x as u8;
    }
}

#[test]
fn the_format_of_a_row() {
    let mut flash = blank();
    let mut store = boot(&flash).0;
    let session = ClosedSession {
        started_at_s: 0x0403_0201,
        charge_time_s: 0x0807_0605,
        energy_wh: 0x0C0B_0A09,
    };
    perform(&mut store, &mut flash, HistoryOp::Store(session));
    perform(&mut store, &mut flash, HistoryOp::Store(session));
    let mut expected = [0xFF; 32];
    expected[..20].copy_from_slice(&[
        1, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
    ]);
    let crc = config::crc32(&expected[..28]);
    expected[28..].copy_from_slice(&crc.to_le_bytes());
    assert_eq!(flash.bytes()[FIRST..FIRST + 32], expected);
}

#[test]
fn blank_flash_is_erased_before_the_first_row() {
    let mut flash = blank();
    let (mut store, found) = boot(&flash);
    assert_eq!(store.storage(), HistoryStorage::Usable);
    assert!(found.is_empty());
    assert_eq!(flash.stats().erases, 0, "nothing is erased at boot");
    assert_eq!(step(&mut store, &mut flash, 0), HistoryResult::RowLeft);
    assert_eq!((flash.stats().erases, flash.stats().writes), (1, 0));
    assert_eq!(step(&mut store, &mut flash, 0), HistoryResult::Done);
    assert_eq!((flash.stats().erases, flash.stats().writes), (1, 1));
    assert_eq!(listed(&flash), rows(0..1));
    untouched_around(&flash);
}

#[test]
fn scenario_partition_with_other_data() {
    let mut flash = blank();
    garbage(&mut flash.bytes_mut()[FIRST..END], 7);
    let other = flash.bytes()[SECOND..END].to_vec();
    let (mut store, found) = boot(&flash);
    assert!(found.is_empty());
    append(&mut store, &mut flash, 0);
    assert_eq!(listed(&flash), rows(0..1));
    assert_eq!(flash.stats().erases, 1);
    assert_eq!(
        flash.bytes()[SECOND..END],
        other,
        "the first sector only was erased"
    );
    untouched_around(&flash);
}

#[test]
fn scenario_update_with_60_stored_sessions() {
    let (_, flash) = filled(60);
    assert_eq!(listed(&flash), rows(10..60));
}

#[test]
fn a_full_sector_erases_the_other_one() {
    let (mut store, mut flash) = filled(256);
    assert_eq!(flash.stats().erases, 2);
    assert_eq!(listed(&flash), rows(206..256));
    // The oldest rows are in the first sector: it is the one erased.
    assert_eq!(step(&mut store, &mut flash, 256), HistoryResult::RowLeft);
    assert!(flash.bytes()[FIRST..SECOND].iter().all(|&b| b == 0xFF));
    assert_eq!(listed(&flash), rows(206..256));
    assert_eq!(step(&mut store, &mut flash, 256), HistoryResult::Done);
    assert_eq!(listed(&flash), rows(207..257));
    untouched_around(&flash);
}

/// 300 rows; before each flash call, every way a power cut can leave it, then a new boot that
/// lists what was stored before and can store again.
#[test]
fn scenario_power_cut_at_any_point_of_a_write_or_an_erase() {
    let mut flash = blank();
    let mut store = boot(&flash).0;
    let mut stored = Vec::new();
    let mut erases = 0;
    let check = |cut: &Flash, stored: &[ClosedSession], at: &str| {
        let (mut store, found) = boot(cut);
        assert_eq!(found, newest_50(stored), "{at}");
        let mut cut = RamFlash::new(cut.bytes().to_vec());
        append(&mut store, &mut cut, 1000);
        let mut expected = stored.to_vec();
        expected.push(row(1000));
        assert_eq!(listed(&cut), newest_50(&expected), "{at}, one more row");
        untouched_around(&cut);
    };
    let mut n = 0;
    while n < 300 {
        let before = flash.bytes().to_vec();
        let result = step(&mut store, &mut flash, n);
        if result == HistoryResult::RowLeft {
            // Sector 0 at the first use, then in turns.
            let at = FIRST + erases % 2 * 0x1000;
            erases += 1;
            assert!(flash.bytes()[at..at + 0x1000].iter().all(|&b| b == 0xFF));
            check(
                &RamFlash::new(before.clone()),
                &stored,
                "erase not started: old rows",
            );
            for done in [32, 0x800, 0xFE0, 0x1000] {
                let mut cut = RamFlash::new(before.clone());
                cut.bytes_mut()[at..at + done].fill(0xFF);
                check(&cut, &stored, "erase cut short");
            }
            let mut cut = RamFlash::new(before.clone());
            garbage(&mut cut.bytes_mut()[at..at + 0x1000], n);
            check(&cut, &stored, "erase left random bytes");
            continue;
        }
        assert_eq!(result, HistoryResult::Done);
        let slot = (0..256)
            .map(|s| FIRST + s * 32)
            .find(|&at| before[at..at + 32] != flash.bytes()[at..at + 32])
            .expect("the written slot");
        for words in 0..8 {
            let mut cut = RamFlash::new(before.clone());
            let written = flash.bytes()[slot..slot + words * 4].to_vec();
            cut.bytes_mut()[slot..slot + words * 4].copy_from_slice(&written);
            check(&cut, &stored, "write cut");
        }
        stored.push(row(n));
        check(&flash, &stored, "after the write");
        n += 1;
    }
    assert_eq!(erases, 3, "first use and two full sectors");
}

/// The same with the flash's own power cut, so that the store sees the failed call.
#[test]
fn a_torn_write_spends_its_slot_and_keeps_the_number() {
    for words in 0..8 {
        let (mut store, mut flash) = filled(3);
        flash.cut_after = Some(words * 4);
        assert_eq!(step(&mut store, &mut flash, 3), HistoryResult::Failed);
        flash.cut_after = None;
        let torn = flash.bytes()[FIRST + 3 * 32..FIRST + 4 * 32].to_vec();
        append(&mut store, &mut flash, 3);
        assert_eq!(
            flash.bytes()[FIRST + 3 * 32..FIRST + 4 * 32],
            torn,
            "never written over"
        );
        assert_eq!(
            flash.bytes()[FIRST + 4 * 32 + 4],
            3,
            "the number of the failed write"
        );
        assert_eq!(listed(&flash), rows(0..4));
    }
}

#[test]
fn scenario_write_that_landed_but_was_reported_failed() {
    let (mut store, mut flash) = filled(3);
    assert_eq!(
        perform(
            &mut store,
            &mut LostReply(&mut flash),
            HistoryOp::Store(row(3))
        ),
        HistoryResult::Failed
    );
    append(&mut store, &mut flash, 3);
    assert_eq!(listed(&flash), rows(0..4));
    append(&mut store, &mut flash, 4);
    assert_eq!(listed(&flash), rows(0..5));
}

#[test]
fn a_landed_write_in_the_last_slot_is_listed_once() {
    let (mut store, mut flash) = filled(127);
    assert_eq!(
        perform(
            &mut store,
            &mut LostReply(&mut flash),
            HistoryOp::Store(row(127))
        ),
        HistoryResult::Failed
    );
    append(&mut store, &mut flash, 127);
    assert_eq!(listed(&flash), rows(78..128));
    let mut store = boot(&flash).0;
    append(&mut store, &mut flash, 128);
    assert_eq!(listed(&flash), rows(79..129));
}

#[test]
fn a_failed_erase_is_done_again() {
    let (mut store, mut flash) = filled(128);
    flash.fail_writes = true;
    assert_eq!(step(&mut store, &mut flash, 128), HistoryResult::Failed);
    assert_eq!(step(&mut store, &mut flash, 128), HistoryResult::Failed);
    flash.fail_writes = false;
    // An erase whose reply is lost is done again too.
    assert_eq!(
        perform(
            &mut store,
            &mut LostReply(&mut flash),
            HistoryOp::Store(row(128))
        ),
        HistoryResult::Failed
    );
    let erases = flash.stats().erases;
    assert_eq!(step(&mut store, &mut flash, 128), HistoryResult::RowLeft);
    assert_eq!(flash.stats().erases, erases + 1);
    append(&mut store, &mut flash, 128);
    assert_eq!(listed(&flash), rows(79..129));
}

#[test]
fn after_an_erase_and_a_power_cut_the_sector_is_erased_again() {
    let (mut store, mut flash) = filled(128);
    assert_eq!(step(&mut store, &mut flash, 128), HistoryResult::RowLeft);
    let erases = flash.stats().erases;
    let mut store = boot(&flash).0;
    assert_eq!(step(&mut store, &mut flash, 128), HistoryResult::RowLeft);
    assert_eq!(flash.stats().erases, erases + 1);
}

#[test]
fn a_damaged_row_is_left_out_and_its_slot_stays_used() {
    let (_, mut flash) = filled(5);
    flash.bytes_mut()[FIRST + 2 * 32 + 12] ^= 1;
    flash.bytes_mut()[FIRST + 4 * 32 + 30] ^= 1;
    let (mut store, found) = boot(&flash);
    assert_eq!(found, vec![row(0), row(1), row(3)]);
    let damaged = flash.bytes()[FIRST + 4 * 32..FIRST + 5 * 32].to_vec();
    append(&mut store, &mut flash, 5);
    assert_eq!(flash.bytes()[FIRST + 4 * 32..FIRST + 5 * 32], damaged);
    assert_eq!(listed(&flash), vec![row(0), row(1), row(3), row(5)]);
}

/// The newest 50 are safe while at most 78 slots of the sector that stays are spent.
#[test]
fn the_50_newest_rows_are_never_in_the_erased_sector() {
    let (mut store, mut flash) = filled(128);
    let mut stored = 128;
    // Sectors 1, 0, 1: each takes 78 torn writes and 50 rows, then the other one is erased.
    for round in 0..3 {
        assert_eq!(
            step(&mut store, &mut flash, stored),
            HistoryResult::RowLeft,
            "round {round}"
        );
        for _ in 0..78 {
            flash.cut_after = Some(4);
            assert_eq!(step(&mut store, &mut flash, stored), HistoryResult::Failed);
        }
        flash.cut_after = None;
        for _ in 0..50 {
            append(&mut store, &mut flash, stored);
            stored += 1;
        }
        // Full: the next step erases the other sector, and 50 rows are still listed.
        let mut next = boot(&flash).0;
        let mut after = RamFlash::new(flash.bytes().to_vec());
        assert_eq!(step(&mut next, &mut after, stored), HistoryResult::RowLeft);
        assert_eq!(listed(&after), rows(stored - 50..stored), "round {round}");
    }
}

#[test]
fn a_read_error_at_boot_writes_nothing_and_still_erases() {
    let (_, mut flash) = filled(3);
    for sectors_read in 0..2 {
        let mut scan = HistoryScan::new(area());
        for sector in [FIRST, SECOND].into_iter().take(sectors_read) {
            scan.add(&flash.bytes()[sector..sector + 0x1000]);
        }
        let (mut store, found) = scan.finish();
        assert_eq!(store.storage(), HistoryStorage::EraseOnly);
        assert_eq!(found.count(), 0);
        let before = flash.stats();
        assert_eq!(step(&mut store, &mut flash, 3), HistoryResult::Failed);
        assert_eq!(flash.stats(), before, "no flash call");
        for sector in 0..2 {
            assert_eq!(
                perform(&mut store, &mut flash, HistoryOp::Erase { sector }),
                HistoryResult::Done
            );
        }
        assert_eq!(flash.stats().erases, before.erases + 2);
        assert_eq!(step(&mut store, &mut flash, 3), HistoryResult::Failed);
    }
    assert!(flash.bytes()[FIRST..END].iter().all(|&b| b == 0xFF));
    untouched_around(&flash);
}

#[test]
fn a_factory_reset_erases_both_sectors() {
    let (mut store, mut flash) = filled(200);
    flash.fail_writes = true;
    assert_eq!(
        perform(&mut store, &mut flash, HistoryOp::Erase { sector: 0 }),
        HistoryResult::Failed
    );
    flash.fail_writes = false;
    for sector in 0..2 {
        assert_eq!(
            perform(&mut store, &mut flash, HistoryOp::Erase { sector }),
            HistoryResult::Done
        );
    }
    assert!(listed(&flash).is_empty());
    assert!(flash.bytes()[FIRST..END].iter().all(|&b| b == 0xFF));
    let before = flash.stats();
    assert_eq!(
        perform(&mut store, &mut flash, HistoryOp::Erase { sector: 2 }),
        HistoryResult::Failed
    );
    assert_eq!(flash.stats(), before);
    // A row after the erase starts on an erase again.
    assert_eq!(step(&mut store, &mut flash, 200), HistoryResult::RowLeft);
    untouched_around(&flash);
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Row,
    /// The write stops after so many words.
    Torn(usize),
    LostReply,
    Reboot,
}

proptest! {
    // Against a plain list: every row that reached the flash is listed once, the 50 newest, whatever
    // failed or restarted between them.
    #[test]
    fn the_listed_rows_are_the_50_newest_that_reached_the_flash(
        events in prop::collection::vec(
            prop_oneof![
                12 => Just(Event::Row),
                1 => (0usize..8).prop_map(Event::Torn),
                1 => Just(Event::LostReply),
                1 => Just(Event::Reboot),
            ],
            0..400,
        ),
    ) {
        let mut flash = blank();
        let mut store = boot(&flash).0;
        let mut stored: Vec<ClosedSession> = Vec::new();
        // The row that waits, as `ConfigManager` retries it until it is written.
        let mut n = 0;
        for event in events {
            let result = match event {
                Event::Row => step(&mut store, &mut flash, n),
                Event::Torn(words) => {
                    flash.cut_after = Some(words * 4);
                    let result = step(&mut store, &mut flash, n);
                    flash.cut_after = None;
                    result
                }
                Event::LostReply => {
                    let writes = flash.stats().writes;
                    let op = HistoryOp::Store(row(n));
                    let result = perform(&mut store, &mut LostReply(&mut flash), op);
                    if flash.stats().writes > writes && stored.last() != Some(&row(n)) {
                        stored.push(row(n));
                    }
                    result
                }
                Event::Reboot => {
                    let found;
                    (store, found) = boot(&flash);
                    prop_assert_eq!(found, newest_50(&stored));
                    // The waiting row is forgotten.
                    n += 1;
                    continue;
                }
            };
            if result == HistoryResult::Done {
                if stored.last() != Some(&row(n)) {
                    stored.push(row(n));
                }
                n += 1;
            }
        }
        prop_assert_eq!(listed(&flash), newest_50(&stored));
        untouched_around(&flash);
    }
}
