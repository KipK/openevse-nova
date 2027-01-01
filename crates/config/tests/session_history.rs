//! Spec `session-history` and `config`: the list of the last sessions in the `ConfigManager`, when
//! its rows are stored, and the factory reset (change `m4-session-history`, task 1.3). L1.
//!
//! Core 1 is simulated by its counters, the flash of the history by a list of rows. The restart is
//! in `crates/api/tests/handlers/reset.rs`, the format of the rows in `nvs-map`.
mod common;

use std::collections::BTreeMap;

use common::*;
use config::{
    decode_energy, Completion, ConfigManager, HistoryOp, HistoryResult, HistoryStorage, Op,
    OpResult, RecordKey, Step, ENERGY_CLOSE_SAVE_MIN_SPACING_MS, ENERGY_SAVE_PERIOD_MS,
    HISTORY_ROWS, RESET_ORDER,
};
use evse_core::charger::{Mode, UserSettings};
use evse_core::energy::ClosedSession;
use proptest::prelude::*;

/// 2027-01-01 10:00:00 UTC, the start of every run.
const TEN: u32 = 1_798_797_600;
/// 36 kW, so 1 Wh takes 100 ms.
const MS_PER_WH: u64 = 100;
const POWER_UW: u64 = 36_000_000_000;

/// What reached the flash, or was tried.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Store(RecordKey, Vec<u8>),
    Erase(RecordKey),
    Row(ClosedSession),
    EraseSector(u8),
}

struct Unit {
    m: ConfigManager,
    records: BTreeMap<u8, Vec<u8>>,
    storage: HistoryStorage,
    /// The rows on flash, oldest first.
    rows: Vec<ClosedSession>,
    /// The next row needs an erase of its sector first.
    sector_full: bool,
    core1: Core1,
    now: u64,
    /// Time before this boot.
    earlier_ms: u64,
    clock_set: bool,
    plugged: bool,
    fail_records: bool,
    fail_history: bool,
    /// With the time of the start, since the first boot.
    calls: Vec<(u64, Call)>,
    completions: Vec<Completion>,
}

fn load(records: &BTreeMap<u8, Vec<u8>>) -> ConfigManager {
    let keys: Vec<(RecordKey, &[u8])> = records
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&keys, [1, 2, 3])
}

impl Unit {
    /// A commissioned unit in mode Normal, past the image mark, without a vehicle.
    fn new(storage: HistoryStorage) -> Unit {
        let mut u = Unit::unmarked(storage);
        u.m.image_confirmed();
        u
    }

    fn unmarked(storage: HistoryStorage) -> Unit {
        let records = BTreeMap::from([
            (1, user_bytes(false, 16_000, None)),
            (2, installer_bytes(32_000)),
            (4, credentials_bytes(1, 2)),
        ]);
        let mut m = load(&records);
        m.restore_history(storage, []);
        let mut u = Unit {
            m,
            records,
            storage,
            rows: Vec::new(),
            sector_full: false,
            core1: Core1::default(),
            now: 0,
            earlier_ms: 0,
            clock_set: true,
            plugged: false,
            fail_records: false,
            fail_history: false,
            calls: Vec::new(),
            completions: Vec::new(),
        };
        u.reading();
        u.reading();
        u
    }

    fn at_ms(&self) -> u64 {
        self.earlier_ms + self.now
    }

    fn utc_s(&self) -> u32 {
        TEN + u32::try_from(self.at_ms() / 1000).unwrap()
    }

    fn observe(&mut self) {
        let utc_s = self.clock_set.then(|| self.utc_s());
        let counters = self.core1.c;
        let seen = self.m.observe_energy(self.now, self.now, &counters, utc_s);
        assert!(!seen.rebaselined, "the simulated counters are plausible");
    }

    fn reading(&mut self) {
        self.now += 1;
        self.core1.reading(self.now, self.plugged);
        self.turn();
    }

    /// The `config` task's turn.
    fn turn(&mut self) {
        self.observe();
        self.write_due();
    }

    fn write_due(&mut self) {
        for _ in 0..500 {
            let Some(step) = self.m.poll_write(self.now) else {
                let next = self.m.next_deadline_ms();
                assert!(next.is_none_or(|t| t > self.now), "asleep until {next:?}");
                return;
            };
            self.perform(step);
        }
        panic!("the writer loop did not settle");
    }

    fn perform(&mut self, step: Step) {
        let at = self.at_ms();
        match step {
            Step::Certificate(op) => panic!("no certificate here: {op:?}"),
            Step::Report(c) => self.completions.push(c),
            Step::Run(op) => {
                self.calls.push((at, call(&op)));
                if !self.fail_records {
                    self.land(&op);
                }
                let done = self
                    .m
                    .done(self.now, op.key(), OpResult::unlatched(!self.fail_records));
                self.completions.extend(done);
            }
            Step::History(op) => {
                self.calls.push((
                    at,
                    match op {
                        HistoryOp::Store(row) => Call::Row(row),
                        HistoryOp::Erase { sector } => Call::EraseSector(sector),
                    },
                ));
                let result = if self.fail_history {
                    HistoryResult::Failed
                } else {
                    self.land_history(op)
                };
                self.m.done_history(self.now, result);
            }
        }
    }

    fn land(&mut self, op: &Op) {
        match op {
            Op::Write { key, bytes } => self.records.insert(*key as u8, bytes.to_vec()),
            Op::Erase { key } => self.records.remove(&(*key as u8)),
        };
    }

    fn land_history(&mut self, op: HistoryOp) -> HistoryResult {
        match op {
            HistoryOp::Store(_) if self.sector_full => {
                self.sector_full = false;
                return HistoryResult::RowLeft;
            }
            HistoryOp::Store(row) => self.rows.push(row),
            HistoryOp::Erase { .. } => self.rows.clear(),
        }
        HistoryResult::Done
    }

    /// `ms` in snapshots of 500 ms, without charging.
    fn wait(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now += 500.min(end - self.now);
            self.turn();
        }
    }

    fn charge(&mut self, wh: u64) {
        let end = self.now + wh * MS_PER_WH;
        while self.now < end {
            let step = 500.min(end - self.now);
            self.now += step;
            self.core1.count(step, POWER_UW);
            self.turn();
        }
    }

    fn plug(&mut self, plugged: bool) {
        self.plugged = plugged;
        self.reading();
        self.reading();
    }

    /// The task observes an unplug, and writes nothing yet.
    fn unplug_before_writes(&mut self) {
        self.plugged = false;
        for _ in 0..2 {
            self.now += 1;
            self.core1.reading(self.now, false);
            self.observe();
        }
    }

    /// Plug-in, `wh`, unplug, with no writer turn after the unplug.
    fn session_ends(&mut self, wh: u64) {
        self.plug(true);
        self.charge(wh);
        self.unplug_before_writes();
    }

    /// A session of `wh`, and time for its meter save.
    fn session(&mut self, wh: u64) {
        self.session_ends(wh);
        self.write_due();
        self.wait(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    }

    /// The meter is on flash.
    fn save_meter(&mut self) {
        self.m.flush_energy(self.now);
        self.write_due();
        assert!(!self.m.energy_save_pending());
    }

    /// The next step due, not performed.
    fn step(&mut self) -> Option<Step> {
        self.m.poll_write(self.now)
    }

    /// Power cut or restart: only the flash stays.
    fn reboot(&mut self) {
        self.earlier_ms += self.now;
        self.now = 0;
        self.core1 = Core1::default();
        self.m = load(&self.records);
        self.m.restore_history(self.storage, self.rows.clone());
        self.m.image_confirmed();
    }

    fn command(&mut self, mode: Mode) {
        let settings = UserSettings {
            mode,
            ..self.m.boot_settings()
        };
        self.m.observe_user(self.now, &settings, None, false);
    }

    fn listed_wh(&self) -> Vec<u32> {
        self.m.history().iter().map(|r| r.energy_wh).collect()
    }

    fn stored_wh(&self) -> Vec<u32> {
        self.rows.iter().map(|r| r.energy_wh).collect()
    }

    /// The list is what a restart would show.
    fn all_stored(&self) -> bool {
        let newest = self.rows.iter().rev().take(HISTORY_ROWS);
        self.m.history().iter().eq(newest)
    }
}

fn call(op: &Op) -> Call {
    match op {
        Op::Write { key, bytes } => Call::Store(*key, bytes.to_vec()),
        Op::Erase { key } => Call::Erase(*key),
    }
}

fn usable() -> Unit {
    Unit::new(HistoryStorage::Usable)
}

fn is_row(step: &Option<Step>, wh: u32) -> bool {
    matches!(step, Some(Step::History(HistoryOp::Store(r))) if r.energy_wh == wh)
}

fn is_store(step: &Step, key: RecordKey) -> bool {
    matches!(step, Step::Run(Op::Write { key: k, .. }) if *k == key)
}

// ---- the list ----

#[test]
fn scenario_charge_with_a_pause() {
    let mut u = usable();
    u.plug(true);
    let started_at_s = u.utc_s();
    u.charge(3000);
    u.wait(600_000);
    u.charge(2000);
    u.plug(false);
    let row = ClosedSession {
        started_at_s,
        charge_time_s: 500,
        energy_wh: 5000,
    };
    assert_eq!(u.m.history(), [row]);
    u.wait(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    assert_eq!(u.rows, [row]);
}

#[test]
fn scenario_faulty_plug() {
    let mut u = usable();
    for _ in 0..200 {
        u.session_ends(0);
        u.write_due();
        u.session_ends(99);
        u.write_due();
        u.wait(9000);
    }
    assert!(u.at_ms() > 3_600_000);
    assert!(u.m.history().is_empty());
    u.session(100);
    assert_eq!(u.listed_wh(), [100]);
    assert_eq!(u.stored_wh(), [100]);
}

#[test]
fn scenario_next_vehicle_in_the_same_snapshot() {
    let mut u = usable();
    u.plug(true);
    u.charge(5000);
    for raw in [false, false, true] {
        u.now += 1;
        u.core1.reading(u.now, raw);
    }
    u.turn();
    assert_eq!(u.listed_wh(), [5000]);
    assert!(u.m.energy_meter().session_open());
    assert_eq!(u.m.energy_meter().session_wh(), 0);
}

#[test]
fn scenario_more_than_50_sessions() {
    let mut u = usable();
    for wh in 101..=151 {
        u.session(wh);
    }
    let newest: Vec<u32> = (102..=151).rev().collect();
    assert_eq!(u.listed_wh(), newest);
    assert_eq!(u.rows.len(), 51);
    u.reboot();
    assert_eq!(u.listed_wh(), newest);
}

#[test]
fn scenario_counter_reset_during_a_session() {
    let mut u = usable();
    u.session(300);
    u.plug(true);
    let started_at_s = u.utc_s();
    u.charge(7000);
    u.m.stage_energy_reset().unwrap();
    u.write_due();
    u.charge(2000);
    u.plug(false);
    assert_eq!(u.listed_wh(), [2000, 300]);
    assert_eq!(u.m.history()[0].started_at_s, started_at_s);
    u.wait(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    assert!(u.all_stored());
}

#[test]
fn scenario_clock_moved_back() {
    let mut u = usable();
    u.session(300);
    // Corrected by 1 h.
    u.earlier_ms = 3_600_000;
    let first = u.m.history()[0];
    u.session(400);
    u.earlier_ms = 0;
    u.session(500);
    assert_eq!(u.listed_wh(), [500, 400, 300]);
    assert!(u.m.history()[0].started_at_s < u.m.history()[1].started_at_s);
    assert_eq!(u.m.history()[2], first);
}

// ---- restarts ----

#[test]
fn scenario_restart_during_a_session() {
    let mut u = usable();
    u.plug(true);
    let started_at_s = u.utc_s();
    u.charge(4000);
    u.save_meter();
    u.reboot();
    u.plug(true);
    u.charge(1000);
    u.plug(false);
    let row = ClosedSession {
        started_at_s,
        charge_time_s: 500,
        energy_wh: 5000,
    };
    assert_eq!(u.m.history(), [row]);
}

#[test]
fn scenario_clock_never_set_before_a_restart() {
    let mut u = usable();
    u.clock_set = false;
    u.plug(true);
    u.charge(4000);
    u.save_meter();
    u.reboot();
    u.clock_set = true;
    u.plug(true);
    u.plug(false);
    assert_eq!(u.listed_wh(), [4000]);
    assert_eq!(u.m.history()[0].started_at_s, 0);
}

#[test]
fn scenario_update() {
    let mut u = usable();
    for wh in 101..=160 {
        u.session(wh);
    }
    let before = u.m.history().to_vec();
    u.reboot();
    assert_eq!(u.m.history(), before);
    assert_eq!(u.listed_wh(), (111..=160).rev().collect::<Vec<_>>());
}

#[test]
fn scenario_power_cut_before_the_meter_save() {
    for (saved_wh, listed) in [(3000, vec![3000]), (90, vec![])] {
        let mut u = usable();
        u.plug(true);
        u.charge(saved_wh);
        u.save_meter();
        u.charge(500);
        u.plug(false);
        assert!(u.rows.is_empty(), "no row before the meter save");
        u.reboot();
        assert!(u.m.history().is_empty());
        u.reading();
        u.reading();
        assert_eq!(u.listed_wh(), listed);
        u.wait(2 * ENERGY_SAVE_PERIOD_MS);
        assert_eq!(u.stored_wh(), listed);
        u.reboot();
        assert_eq!(u.listed_wh(), listed);
    }
}

#[test]
fn scenario_power_cut_after_the_meter_save() {
    let mut u = usable();
    u.session(300);
    u.wait(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    u.session_ends(400);
    let save = u.step().unwrap();
    assert!(is_store(&save, RecordKey::Energy));
    u.perform(save);
    assert!(is_row(&u.step(), 400), "the next step, cut");
    u.reboot();
    u.reading();
    u.reading();
    u.wait(2 * ENERGY_SAVE_PERIOD_MS);
    assert_eq!(u.listed_wh(), [300]);
}

/// Staged before the close, the record says that the session is still open, even when its store
/// starts after the close.
#[test]
fn scenario_import_around_an_unplug() {
    for (reset, started_before) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut u = usable();
        u.plug(true);
        u.charge(3000);
        u.stage(reset);
        let early = if started_before { u.step() } else { None };
        u.unplug_before_writes();
        assert_eq!(u.listed_wh(), [3000], "listed at once, with what it held");
        let store = early.or_else(|| u.step()).unwrap();
        assert!(is_store(&store, RecordKey::Energy));
        u.perform(store);
        let next = u.step();
        assert!(!matches!(next, Some(Step::History(_))), "reset {reset}");
        // Power lost before the next meter save: the session goes on, and closes again.
        u.reboot();
        u.reading();
        u.reading();
        u.wait(2 * ENERGY_SAVE_PERIOD_MS);
        let expected: &[u32] = if reset { &[] } else { &[3000] };
        assert_eq!(u.listed_wh(), expected);
        assert_eq!(u.stored_wh(), expected);
    }
}

/// Staged after the close, it says that the session is closed: its store is enough.
#[test]
fn a_reset_staged_after_the_close_makes_the_row_due() {
    let mut u = usable();
    // A meter save just before the close: the close save waits 60 s.
    u.plug(true);
    u.charge(3000);
    u.save_meter();
    u.charge(10);
    u.plug(false);
    assert!(u.rows.is_empty());
    u.m.stage_energy_reset().unwrap();
    u.write_due();
    assert_eq!(u.stored_wh(), [3010]);
    u.reboot();
    u.reading();
    u.reading();
    assert_eq!(u.listed_wh(), [3010]);
}

/// The save in flight was built before the close, a reset is staged after it: the end of the first
/// one makes nothing due.
#[test]
fn a_save_built_before_the_close_does_not_count() {
    let mut u = usable();
    u.plug(true);
    u.charge(2500);
    assert!(u.m.flush_energy(u.now));
    let save = u.step().unwrap();
    u.unplug_before_writes();
    u.m.stage_energy_reset().unwrap();
    u.perform(save);
    let reset = u.step().unwrap();
    assert!(is_store(&reset, RecordKey::Energy));
    u.perform(reset);
    assert!(is_row(&u.step(), 2500));
}

// ---- the order of the steps ----

#[test]
fn two_closes_within_60_s_are_stored_after_one_save() {
    let mut u = usable();
    // The save of this one starts the 60 s.
    u.session_ends(100);
    u.write_due();
    let from = u.calls.len();
    for wh in [110, 120] {
        u.session_ends(wh);
        u.write_due();
    }
    assert_eq!(u.listed_wh(), [120, 110, 100]);
    assert_eq!(u.calls.len(), from, "nothing yet");
    u.wait(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    let calls: Vec<&Call> = u.calls[from..].iter().map(|(_, c)| c).collect();
    assert!(
        matches!(
            calls[..],
            [Call::Store(RecordKey::Energy, _), Call::Row(a), Call::Row(b)]
                if a.energy_wh == 110 && b.energy_wh == 120
        ),
        "{calls:?}"
    );
    assert!(u.all_stored());
}

#[test]
fn a_failed_meter_save_makes_no_row_due() {
    let mut u = usable();
    u.fail_records = true;
    u.session(300);
    assert!(u.calls.iter().any(|(_, c)| matches!(c, Call::Store(..))));
    assert!(!u.calls.iter().any(|(_, c)| matches!(c, Call::Row(_))));
    assert_eq!(u.listed_wh(), [300]);
    u.fail_records = false;
    u.wait(ENERGY_SAVE_PERIOD_MS);
    assert_eq!(u.stored_wh(), [300]);
}

#[test]
fn rows_that_leave_the_list_while_they_wait_are_not_stored() {
    let mut u = usable();
    u.fail_records = true;
    for wh in 101..=155 {
        u.session(wh);
    }
    u.fail_records = false;
    u.wait(ENERGY_SAVE_PERIOD_MS);
    assert_eq!(u.stored_wh(), (106..=155).collect::<Vec<_>>());
    assert!(u.all_stored());
}

/// The list turns over while a row is being written: the next one is still the right one.
#[test]
fn a_row_that_leaves_the_list_during_its_write() {
    let mut u = usable();
    u.fail_records = true;
    for wh in 101..=150 {
        u.session(wh);
    }
    u.fail_records = false;
    u.now += ENERGY_SAVE_PERIOD_MS;
    let save = u.step().unwrap();
    u.perform(save);
    let first = u.step();
    assert!(is_row(&first, 101));
    for wh in [151, 152] {
        u.plugged = true;
        for _ in 0..2 {
            u.now += 1;
            u.core1.reading(u.now, true);
        }
        u.now += wh * MS_PER_WH;
        u.core1.count(wh * MS_PER_WH, POWER_UW);
        u.observe();
        u.plugged = false;
        for _ in 0..2 {
            u.now += 1;
            u.core1.reading(u.now, false);
        }
        u.observe();
    }
    u.perform(first.unwrap());
    u.wait(ENERGY_SAVE_PERIOD_MS);
    let mut expected = vec![101];
    expected.extend(103..=152);
    assert_eq!(u.stored_wh(), expected);
    assert!(u.all_stored());
}

#[test]
fn scenario_off_while_sessions_wait() {
    let mut u = usable();
    u.sector_full = true;
    u.fail_records = true;
    u.session(300);
    u.session(400);
    u.fail_records = false;
    u.now += ENERGY_SAVE_PERIOD_MS;
    let save = u.step().unwrap();
    u.perform(save);
    // The erase of the sector, then the Off, then the rows.
    let erase = u.step();
    assert!(is_row(&erase, 300));
    u.command(Mode::Off);
    u.perform(erase.unwrap());
    assert!(u.rows.is_empty(), "one flash call");
    let off = u.step().unwrap();
    assert!(is_store(&off, RecordKey::User));
    u.perform(off);
    let row = u.step();
    assert!(is_row(&row, 300));
    u.command(Mode::Normal);
    u.command(Mode::Off);
    u.perform(row.unwrap());
    u.write_due();
    assert_eq!(u.stored_wh(), [300, 400]);
}

#[test]
fn scenario_write_that_landed_but_was_reported_failed() {
    let mut u = usable();
    u.fail_history = true;
    u.session(300);
    u.fail_history = false;
    let rows = |u: &Unit| {
        let rows = u.calls.iter().filter(|(_, c)| matches!(c, Call::Row(_)));
        rows.count()
    };
    assert_eq!(rows(&u), 1);
    u.wait(ENERGY_SAVE_PERIOD_MS);
    assert_eq!(rows(&u), 1, "not before the next meter store");
    // The same row first, so `nvs-map` gives it the same number.
    u.session(400);
    assert_eq!(u.stored_wh(), [300, 400]);
}

#[test]
fn scenario_history_cannot_be_written() {
    let mut u = usable();
    let mut plain = Unit::new(HistoryStorage::Absent);
    u.fail_history = true;
    for unit in [&mut u, &mut plain] {
        for wh in [300, 400, 500] {
            unit.session(wh);
        }
        unit.command(Mode::Off);
        unit.write_due();
    }
    assert_eq!(u.listed_wh(), [500, 400, 300]);
    assert_eq!(stores(&u), stores(&plain));
    assert_eq!(u.m.warnings(), plain.m.warnings());
    u.reboot();
    assert!(u.m.history().is_empty());
}

fn stores(u: &Unit) -> Vec<(u64, Call)> {
    let stores = u.calls.iter().filter(|(_, c)| matches!(c, Call::Store(..)));
    stores.cloned().collect()
}

#[test]
fn scenario_no_data_partition() {
    let mut u = Unit::new(HistoryStorage::Absent);
    u.session(300);
    u.session(400);
    assert_eq!(u.listed_wh(), [400, 300]);
    assert!(!u.calls.iter().any(|(_, c)| matches!(c, Call::Row(_))));
    // `write_due` checks that nothing keeps the task awake.
    u.m.factory_reset(u.now);
    u.write_due();
    assert!(u.m.reset_complete());
    assert!(!u
        .calls
        .iter()
        .any(|(_, c)| matches!(c, Call::EraseSector(_))));
}

#[test]
fn scenario_data_partition_that_cannot_be_read_at_boot() {
    let mut u = Unit::new(HistoryStorage::EraseOnly);
    u.session(300);
    assert_eq!(u.listed_wh(), [300]);
    assert!(!u.calls.iter().any(|(_, c)| matches!(c, Call::Row(_))));
    u.m.factory_reset(u.now);
    u.write_due();
    let sectors = u.calls.iter().filter_map(|(_, c)| match c {
        Call::EraseSector(n) => Some(*n),
        _ => None,
    });
    assert_eq!(sectors.collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn no_row_before_the_image_mark() {
    let mut u = Unit::unmarked(HistoryStorage::Usable);
    u.session(300);
    assert!(u.calls.is_empty());
    u.m.image_confirmed();
    u.write_due();
    assert_eq!(u.stored_wh(), [300]);
}

/// `write_due` checks the deadline each time that nothing is due.
#[test]
fn a_row_that_a_restart_does_not_allow_gives_no_deadline() {
    for until_ms in [None, Some(0)] {
        let mut u = usable();
        u.session_ends(300);
        let save = u.step().unwrap();
        assert!(!u.m.restart_allows_history(until_ms), "not due yet");
        u.perform(save);
        u.write_due();
        assert!(u.rows.is_empty(), "{until_ms:?}");
        // Once again allowed, one step.
        u.sector_full = true;
        assert!(u.m.restart_allows_history(Some(u.now)));
        u.write_due();
        assert!(u.rows.is_empty() && !u.sector_full, "the erase only");
        assert!(u.m.restart_allows_history(Some(u.now + 10)));
        u.now += 11;
        u.write_due();
        assert!(u.rows.is_empty(), "too late");
        assert!(u.m.restart_allows_history(Some(u.now)));
        u.write_due();
        assert_eq!(u.stored_wh(), [300]);
        assert!(!u.m.restart_allows_history(Some(u.now)), "none left");
    }
}

/// The firmware reads a waiting snapshot before the next step only while this is true.
#[test]
fn a_row_may_start_from_the_save_that_makes_it_due_until_it_is_stored() {
    let mut u = usable();
    u.session_ends(300);
    let save = u.step().unwrap();
    assert!(!u.m.history_may_start(), "not due yet");
    u.perform(save);
    assert!(u.m.history_may_start());
    u.write_due();
    assert!(!u.m.history_may_start(), "stored");
    u.wait(ENERGY_CLOSE_SAVE_MIN_SPACING_MS);
    u.session_ends(400);
    let save = u.step().unwrap();
    u.perform(save);
    assert!(u.m.history_may_start());
    u.m.factory_reset(u.now);
    assert!(!u.m.history_may_start(), "the reset empties the list");
}

// ---- factory reset ----

/// The calls of a reset, by name.
fn reset_calls(u: &Unit, from: usize) -> Vec<String> {
    u.calls[from..]
        .iter()
        .map(|(_, c)| match c {
            Call::Store(key, _) => format!("store {key:?}"),
            Call::Erase(key) => format!("erase {key:?}"),
            Call::Row(_) => "row".into(),
            Call::EraseSector(n) => format!("sector {n}"),
        })
        .collect()
}

fn expected_reset(sectors: &[&str]) -> Vec<String> {
    let mut calls = vec!["store User".to_string()];
    calls.extend(sectors.iter().map(|s| s.to_string()));
    calls.extend(RESET_ORDER.iter().map(|key| format!("erase {key:?}")));
    calls
}

#[test]
fn scenario_new_owner() {
    let mut u = usable();
    for wh in 101..=120 {
        u.session(wh);
    }
    assert_eq!(u.rows.len(), 20);
    let from = u.calls.len();
    u.m.factory_reset(u.now);
    assert!(u.m.history().is_empty(), "from the start of the reset");
    u.write_due();
    assert!(u.m.reset_complete());
    assert_eq!(
        reset_calls(&u, from),
        expected_reset(&["sector 0", "sector 1"])
    );
    u.reboot();
    assert!(u.m.history().is_empty());
}

#[test]
fn nothing_is_listed_during_a_factory_reset() {
    let mut u = usable();
    // The row of a session is being written when the reset begins.
    u.session_ends(400);
    let save = u.step().unwrap();
    u.perform(save);
    let row = u.step();
    assert!(is_row(&row, 400));
    u.m.factory_reset(u.now);
    u.perform(row.unwrap());
    u.session_ends(500);
    u.write_due();
    assert!(u.m.history().is_empty() && u.rows.is_empty());
    assert!(u.m.reset_complete());
    let calls = reset_calls(&u, 0);
    let expected = expected_reset(&["sector 0", "sector 1"]);
    assert_eq!(calls[calls.len() - expected.len()..], expected);
}

#[test]
fn scenario_history_that_cannot_be_erased() {
    let mut u = usable();
    u.session(300);
    u.fail_history = true;
    let from = u.calls.len();
    let start = u.at_ms();
    u.m.factory_reset(u.now);
    while !u.m.reset_complete() {
        u.write_due();
        assert!(!u.m.warnings().reset_stalled);
        u.now += 100;
        assert!(u.at_ms() < start + 10_000, "the reset goes on");
    }
    let tries = [
        "sector 0", "sector 0", "sector 0", "sector 1", "sector 1", "sector 1",
    ];
    assert_eq!(reset_calls(&u, from), expected_reset(&tries));
    let at: Vec<u64> = u.calls[from..].iter().map(|(at, _)| at - start).collect();
    assert_eq!(at[1..=7], [0, 1000, 2000, 2000, 3000, 4000, 4000]);
}

/// A failed sector leaves its count behind: the next step stalls after its own three failures.
#[test]
fn a_record_that_cannot_be_erased_still_stalls_the_reset() {
    let mut u = usable();
    u.fail_history = true;
    u.m.factory_reset(u.now);
    u.write_due();
    u.fail_records = true;
    for (after_ms, stalled) in [(4000, false), (1000, false), (1000, true)] {
        for _ in 0..after_ms / 1000 {
            u.now += 1000;
            u.write_due();
        }
        assert_eq!(u.m.warnings().reset_stalled, stalled, "{after_ms}");
    }
}

// ---- properties ----

#[derive(Clone, Debug)]
enum Act {
    Plug(bool),
    Charge(u64),
    Wait(u64),
    Reset,
    Import,
    Mode(bool),
    Fail {
        records: bool,
        history: bool,
    },
    SectorFull,
    /// Take this many steps, then lose power, the last one landed or not.
    Cut {
        steps: u8,
        landed: bool,
    },
    /// Stage a reset or an import while the next step is in flight, then an unplug.
    StageInFlight {
        reset: bool,
        unplug: bool,
    },
}

fn act(cuts: bool) -> impl Strategy<Value = Act> {
    let cut_weight = if cuts { 2 } else { 0 };
    prop_oneof![
        5 => any::<bool>().prop_map(Act::Plug),
        4 => prop_oneof![Just(99u64), Just(100), 1u64..=4000].prop_map(Act::Charge),
        2 => prop_oneof![1u64..=70_000, 200_000u64..=400_000].prop_map(Act::Wait),
        1 => Just(Act::Reset),
        1 => Just(Act::Import),
        1 => any::<bool>().prop_map(Act::Mode),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(records, history)| Act::Fail { records, history }),
        1 => Just(Act::SectorFull),
        cut_weight => (0u8..4, any::<bool>())
            .prop_map(|(steps, landed)| Act::Cut { steps, landed }),
        2 => (any::<bool>(), any::<bool>())
            .prop_map(|(reset, unplug)| Act::StageInFlight { reset, unplug }),
    ]
}

impl Unit {
    fn stage(&mut self, reset: bool) {
        if reset {
            let _ = self.m.stage_energy_reset();
        } else {
            let _ = self.m.stage_energy_import(400_000, 400_000, 0);
        }
    }

    fn take(&mut self, act: &Act) {
        match *act {
            Act::Plug(plugged) => self.plug(plugged),
            Act::Charge(wh) if self.plugged => self.charge(wh),
            Act::Charge(wh) => self.wait(wh * MS_PER_WH),
            Act::Wait(ms) => self.wait(ms),
            Act::Reset | Act::Import => {
                self.stage(matches!(act, Act::Reset));
                self.write_due();
            }
            Act::Mode(normal) => {
                self.command(if normal { Mode::Normal } else { Mode::Off });
                self.write_due();
            }
            Act::Fail { records, history } => {
                self.fail_records = records;
                self.fail_history = history;
            }
            Act::SectorFull => self.sector_full = true,
            Act::Cut { steps, landed } => {
                if self.plugged {
                    // Something to save, and a close.
                    self.now += 200_000;
                    self.core1.count(200_000, POWER_UW);
                    self.unplug_before_writes();
                }
                self.now += ENERGY_CLOSE_SAVE_MIN_SPACING_MS;
                for _ in 0..steps {
                    let Some(step) = self.step() else { break };
                    self.perform(step);
                }
                match self.step() {
                    Some(Step::Run(op)) if landed => self.land(&op),
                    Some(Step::History(op)) if landed => {
                        self.land_history(op);
                    }
                    _ => {}
                }
                self.reboot();
                self.plug(self.plugged);
            }
            Act::StageInFlight { reset, unplug } => {
                let _ = self.m.flush_energy(self.now);
                let step = self.step();
                self.stage(reset);
                if unplug {
                    self.unplug_before_writes();
                }
                if let Some(step) = step {
                    self.perform(step);
                }
                self.write_due();
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// "A session SHALL never be stored twice", whatever is staged, fails or loses power; and no row
    /// is left waiting: after one more session without a failure, all of the list is on flash. Each
    /// session has its own date, which the meter record keeps.
    #[test]
    fn a_session_is_never_stored_twice_and_no_row_is_left_waiting(
        acts in prop::collection::vec(act(true), 1..40),
    ) {
        let mut u = usable();
        for act in &acts {
            u.take(act);
            let dates: Vec<u32> = u.rows.iter().map(|r| r.started_at_s).collect();
            prop_assert!(dates.windows(2).all(|w| w[0] < w[1]), "{:?}", dates);
            prop_assert!(u.rows.iter().all(|r| r.energy_wh >= 100));
        }
        u.fail_records = false;
        u.fail_history = false;
        u.plug(false);
        u.session(100);
        u.wait(2 * ENERGY_SAVE_PERIOD_MS);
        prop_assert!(u.all_stored(), "{:?} {:?}", u.m.history(), u.rows);
        prop_assert_eq!(u.listed_wh()[0], 100);
    }

    /// "The history SHALL NOT change ... the times of the meter saves": the same trace gives the same
    /// stores, at the same times, with the same bytes and warnings, with and without a flash for it.
    #[test]
    fn the_history_changes_no_store_of_a_record(
        acts in prop::collection::vec(act(false), 1..40),
    ) {
        // The step in flight of `StageInFlight` may be a row in one run only.
        let acts = acts.iter().filter(|a| !matches!(a, Act::StageInFlight { .. }));
        let mut with = usable();
        let mut without = Unit::new(HistoryStorage::Absent);
        for act in acts {
            with.take(act);
            without.take(act);
            prop_assert_eq!(with.m.history(), without.m.history());
        }
        prop_assert_eq!(stores(&with), stores(&without));
        prop_assert_eq!(&with.records, &without.records);
        prop_assert_eq!(&with.completions, &without.completions);
        prop_assert_eq!(with.m.warnings(), without.m.warnings());
        let total = |u: &Unit| (u.m.energy_meter().total_wh(), u.m.energy_meter().session_wh());
        prop_assert_eq!(total(&with), total(&without));
        if let Some(record) = with.records.get(&6) {
            prop_assert!(decode_energy(record).is_ok());
        }
    }
}
