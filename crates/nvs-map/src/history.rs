//! The rows of the session history in two sectors of the data partition (change
//! `m4-session-history`, design D3, D4; spec `session-history`). The list itself and the choice of
//! what to write and when are in `config`.
//!
//! A row is 32 B: format 1 and three `0xFF`, its number (one more than the newest), start, charging
//! seconds, Wh (all `u32` LE), 8 B of `0xFF` for later, CRC-32 of the bytes before.
//!
//! A sector is erased before its first row, and only the one that does not hold the newest row.

use alloc::vec::Vec;

use config::{crc32, HistoryOp, HistoryResult, HistoryStorage, HISTORY_ROWS, HISTORY_SECTORS};
use embedded_storage_async::nor_flash::NorFlash;
use evse_core::energy::ClosedSession;

use crate::{HistoryArea, FLASH_SECTOR};

const ROW: usize = 32;
const SLOTS: u8 = (FLASH_SECTOR / ROW) as u8;
const FORMAT: [u8; 4] = [1, 0xFF, 0xFF, 0xFF];
const CRC_AT: usize = ROW - 4;

impl HistoryArea {
    /// Whether `len` bytes at `at` lie whole inside the two sectors: asked before every write and
    /// erase, as the check of the record map protects `nvs` only.
    fn holds(&self, at: u32, len: usize) -> bool {
        let end = u32::try_from(len).ok().and_then(|len| at.checked_add(len));
        at >= self.0 && end.is_some_and(|end| end <= self.range().end)
    }
}

/// Where the next row goes.
#[derive(Clone, Copy, Debug)]
struct Tail {
    sector: u8,
    /// [`SLOTS`]: the other sector is erased first.
    slot: u8,
    number: u32,
}

impl Tail {
    /// Nothing to keep: sector 0 is erased before the next row.
    fn fresh(number: u32) -> Tail {
        Tail {
            sector: 1,
            slot: SLOTS,
            number,
        }
    }
}

/// The read at boot, fed the two sectors in order.
pub struct HistoryScan {
    area: HistoryArea,
    fed: u8,
    /// The newest rows, by number.
    rows: Vec<(u32, ClosedSession)>,
    /// The number and the sector of the newest row.
    newest: Option<(u32, u8)>,
    /// Per sector, the slot after the last one that is not blank.
    used: [u8; HISTORY_SECTORS as usize],
}

impl HistoryScan {
    pub fn new(area: HistoryArea) -> HistoryScan {
        HistoryScan {
            area,
            fed: 0,
            rows: Vec::with_capacity(HISTORY_ROWS),
            newest: None,
            used: [0; HISTORY_SECTORS as usize],
        }
    }

    /// The bytes of the next sector; anything that is not one whole sector is not counted.
    pub fn add(&mut self, bytes: &[u8]) {
        if bytes.len() != FLASH_SECTOR || self.fed >= HISTORY_SECTORS {
            return;
        }
        let sector = self.fed;
        self.fed += 1;
        for (slot, row) in (1..).zip(bytes.as_chunks::<ROW>().0) {
            if row.iter().all(|&b| b == 0xFF) {
                continue;
            }
            self.used[usize::from(sector)] = slot;
            if let Some((number, session)) = decode(row) {
                self.keep(number, session);
                if self.newest.is_none_or(|(newest, _)| number > newest) {
                    self.newest = Some((number, sector));
                }
            }
        }
    }

    /// The same number is kept once, and only the [`HISTORY_ROWS`] newest.
    fn keep(&mut self, number: u32, session: ClosedSession) {
        match self.rows.binary_search_by_key(&number, |r| r.0) {
            Ok(at) => self.rows[at].1 = session,
            Err(at) if self.rows.len() < HISTORY_ROWS => self.rows.insert(at, (number, session)),
            Err(0) => {}
            Err(at) => {
                self.rows.remove(0);
                self.rows.insert(at - 1, (number, session));
            }
        }
    }

    /// The store, and its rows from the oldest to the newest, for
    /// [`ConfigManager::restore_history`](config::ConfigManager::restore_history). Unless both
    /// sectors were fed (a read error), there are no rows and the store only erases.
    pub fn finish(mut self) -> (HistoryStore, impl Iterator<Item = ClosedSession>) {
        let tail = (self.fed == HISTORY_SECTORS).then(|| match self.newest {
            Some((number, sector)) => Tail {
                sector,
                slot: self.used[usize::from(sector)],
                number: number.saturating_add(1),
            },
            None => Tail::fresh(0),
        });
        if tail.is_none() {
            self.rows.clear();
        }
        let store = HistoryStore {
            area: self.area,
            tail,
        };
        (store, self.rows.into_iter().map(|r| r.1))
    }
}

/// The flash side of the history, from [`HistoryScan::finish`].
#[derive(Debug)]
pub struct HistoryStore {
    area: HistoryArea,
    /// `None`: the boot read failed, nothing is written.
    tail: Option<Tail>,
}

impl HistoryStore {
    pub fn storage(&self) -> HistoryStorage {
        match self.tail {
            Some(_) => HistoryStorage::Usable,
            None => HistoryStorage::EraseOnly,
        }
    }

    /// One flash call at most. [`HistoryOp::Store`] writes the row, or only erases the sector
    /// where it goes ([`HistoryResult::RowLeft`]). A dropped future is like a failed call.
    pub async fn perform<F: NorFlash>(&mut self, flash: &mut F, op: &HistoryOp) -> HistoryResult {
        match op {
            HistoryOp::Store(row) => self.append(flash, row).await,
            HistoryOp::Erase { sector } if *sector < HISTORY_SECTORS => {
                // Set before the call: whatever comes of it, the next row starts on an erase.
                self.tail = self.tail.map(|t| Tail::fresh(t.number));
                if self.erase(flash, *sector).await {
                    HistoryResult::Done
                } else {
                    HistoryResult::Failed
                }
            }
            HistoryOp::Erase { .. } => HistoryResult::Failed,
        }
    }

    async fn append<F: NorFlash>(&mut self, flash: &mut F, row: &ClosedSession) -> HistoryResult {
        let Some(mut tail) = self.tail else {
            return HistoryResult::Failed;
        };
        if tail.slot >= SLOTS {
            let other = tail.sector ^ 1;
            if !self.erase(flash, other).await {
                return HistoryResult::Failed;
            }
            (tail.sector, tail.slot) = (other, 0);
            self.tail = Some(tail);
            return HistoryResult::RowLeft;
        }
        let at = self.area.sector_offset(tail.sector) + u32::from(tail.slot) * ROW as u32;
        let bytes = encode(tail.number, row);
        if !self.area.holds(at, bytes.len()) {
            return HistoryResult::Failed;
        }
        // The slot is spent before the call: a failed or torn write is never written over.
        tail.slot += 1;
        self.tail = Some(tail);
        if flash.write(at, &bytes).await.is_err() {
            return HistoryResult::Failed;
        }
        tail.number = tail.number.saturating_add(1);
        self.tail = Some(tail);
        HistoryResult::Done
    }

    async fn erase<F: NorFlash>(&self, flash: &mut F, sector: u8) -> bool {
        let at = self.area.sector_offset(sector);
        self.area.holds(at, FLASH_SECTOR) && flash.erase(at, at + FLASH_SECTOR as u32).await.is_ok()
    }
}

fn encode(number: u32, row: &ClosedSession) -> [u8; ROW] {
    let mut bytes = [0xFF; ROW];
    bytes[..4].copy_from_slice(&FORMAT);
    let words = [number, row.started_at_s, row.charge_time_s, row.energy_wh];
    for (to, word) in bytes[4..].as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *to = word.to_le_bytes();
    }
    let crc = crc32(&bytes[..CRC_AT]);
    bytes[CRC_AT..].copy_from_slice(&crc.to_le_bytes());
    bytes
}

/// The bytes kept for later are not checked, only covered by the CRC.
fn decode(bytes: &[u8; ROW]) -> Option<(u32, ClosedSession)> {
    let word =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    (bytes[..4] == FORMAT && word(CRC_AT) == crc32(&bytes[..CRC_AT])).then(|| {
        let row = ClosedSession {
            started_at_s: word(8),
            charge_time_s: word(12),
            energy_wh: word(16),
        };
        (word(4), row)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_lies_whole_inside_the_two_sectors_is_admitted() {
        let area = HistoryArea(0xA000);
        assert!(area.holds(0xA000, ROW) && area.holds(0xBFE0, ROW));
        assert!(area.holds(0xA000, FLASH_SECTOR) && area.holds(0xB000, FLASH_SECTOR));
        assert!(!area.holds(0x9FFC, ROW), "starts before");
        assert!(!area.holds(0x9000, FLASH_SECTOR), "the sector before");
        assert!(!area.holds(0xBFE4, ROW), "ends after");
        assert!(!area.holds(0xC000, ROW), "starts after");
        assert!(!area.holds(0xC000, FLASH_SECTOR), "the sector after");
        assert!(!area.holds(u32::MAX, ROW));
    }
}
