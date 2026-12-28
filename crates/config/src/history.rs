//! The last charging sessions (change `m4-session-history`, design D1, D4, D5): the list, and which
//! of its rows may be written to flash.
//!
//! Owned by the [`ConfigManager`](crate::ConfigManager), which gives the steps last, after the
//! energy meter. A row may be written once a meter record built after its close is stored, so a power
//! cut never makes two rows of one session. A restart forgets the rows not written yet.
use evse_core::energy::ClosedSession;
use heapless::Vec;

/// Sessions in the list.
pub const HISTORY_ROWS: usize = 50;
/// A session under this is not listed: a faulty plug would fill the list.
pub const HISTORY_MIN_WH: u32 = 100;
/// The flash sectors that a factory reset erases, numbered from 0.
pub(crate) const HISTORY_SECTORS: u8 = 2;

/// What the flash of the history allows, found at boot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryStorage {
    /// No usable partition: the list lives in RAM, and a factory reset has nothing to erase.
    #[default]
    Absent,
    /// Not readable at boot: nothing is written in this run, a factory reset still erases.
    EraseOnly,
    Usable,
}

/// One flash call at most, then [`ConfigManager::done_history`](crate::ConfigManager::done_history).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryOp {
    /// Write this row after the newest one, or first erase the sector where it goes.
    Store(ClosedSession),
    /// Factory reset: erase sector 0 or 1.
    Erase { sector: u8 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryResult {
    /// The row is stored, or the sector erased.
    Done,
    /// The call went well, but it was the erase before the row: the row is still to write.
    RowLeft,
    Failed,
}

/// [`History::start_until_ms`] while no restart is asked.
const NO_RESTART: u64 = u64::MAX;

/// The three counters count the sessions listed since boot, from the first one on.
#[derive(Debug)]
pub(crate) struct History {
    pub storage: HistoryStorage,
    /// Newest first.
    rows: Vec<ClosedSession, HISTORY_ROWS>,
    /// Listed.
    pub listed: u32,
    /// Written, or gone from the list before it could be.
    written: u32,
    /// Closed before the last stored meter record was built: these may be written.
    due: u32,
    /// A row starts at this time at the latest; 0: none starts.
    start_until_ms: u64,
}

impl History {
    pub const fn new() -> History {
        History {
            storage: HistoryStorage::Absent,
            rows: Vec::new(),
            listed: 0,
            written: 0,
            due: 0,
            start_until_ms: NO_RESTART,
        }
    }

    pub fn rows(&self) -> &[ClosedSession] {
        &self.rows
    }

    /// A row read at boot, newer than those before it.
    pub fn restore(&mut self, row: ClosedSession) {
        if self.rows.is_full() {
            self.rows.pop();
        }
        // Cannot fail: there is room.
        let _ = self.rows.insert(0, row);
    }

    pub fn closed(&mut self, row: ClosedSession) {
        if row.energy_wh < HISTORY_MIN_WH {
            return;
        }
        self.restore(row);
        self.listed = self.listed.saturating_add(1);
        self.written = self
            .written
            .max(self.listed.saturating_sub(HISTORY_ROWS as u32));
    }

    /// A factory reset begins: nothing is listed nor waits.
    pub fn clear(&mut self) {
        self.rows.clear();
    }

    /// A meter record is stored, built when `listed` sessions were listed.
    pub fn meter_stored(&mut self, listed: u32) {
        self.due = listed;
    }

    /// The oldest row that may be written, and its number.
    fn row_due(&self) -> Option<(u32, ClosedSession)> {
        if self.storage != HistoryStorage::Usable || self.written >= self.due {
            return None;
        }
        let newer = self.listed.checked_sub(self.written)?.checked_sub(1)?;
        let row = self.rows.get(usize::try_from(newer).ok()?)?;
        Some((self.written, *row))
    }

    /// The row to write now. A restart's permission is used up, whatever comes of it.
    pub fn next_row(&mut self, now_ms: u64) -> Option<(u32, ClosedSession)> {
        let row = self.row_due()?;
        let allowed = now_ms <= self.start_until_ms;
        if self.start_until_ms != NO_RESTART {
            self.start_until_ms = 0;
        }
        allowed.then_some(row)
    }

    /// Whether [`History::next_row`] may give a row now.
    pub fn may_start(&self) -> bool {
        self.start_until_ms > 0 && self.row_due().is_some()
    }

    /// After a failure no row starts before the next meter record is stored.
    pub fn row_done(&mut self, number: u32, result: HistoryResult) {
        match result {
            HistoryResult::Done => self.written = self.written.max(number.saturating_add(1)),
            HistoryResult::RowLeft => {}
            HistoryResult::Failed => self.due = self.written,
        }
    }

    /// See [`ConfigManager::restart_allows_history`](crate::ConfigManager::restart_allows_history).
    pub fn restart_allows(&mut self, until_ms: Option<u64>) -> bool {
        self.start_until_ms = until_ms.unwrap_or(0);
        self.may_start()
    }
}
