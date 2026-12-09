//! The record map and its read-only latch (design D7 "Read-only mode" and "Run-time latch").
//!
//! One `sequential-storage` map item per record: key = [`RecordKey`] as `u8`, value = the
//! record envelope (m1-config D2, at most [`MAX_RECORD_LEN`] bytes). An erase stores an empty
//! value (a tombstone): one item write, as atomic as a store, where the crate's
//! `remove_item` would mark every old item of the key one by one.
//!
//! # Corruption and the crate's auto-repair (sequential-storage 8.0.2, checked in its source)
//! - The variant is `Error::Corrupted { .. }` (a struct variant).
//! - Every public map call wraps its body in `run_with_auto_repair!`: on `Corrupted` it erases
//!   half-erased pages and redoes an interrupted migration, then runs the body again. A
//!   `Corrupted` error therefore reaches the caller only when that repair did not help, and
//!   the repair has already written by then. Design D7 forbids any write or erase on a map
//!   that is not known to be sound, so this adapter puts a guard between the map and the
//!   flash:
//!   - reads (`fetch`, `load`) run with writes and erases refused. Reading never writes, so a
//!     refused write during a read can only be the repair: the map is corrupted, nothing
//!     reached the flash;
//!   - `load` and every store first audit the page markers of every page, read-only, for the
//!     states that make a store, its garbage collection or the repair return or act on
//!     `Corrupted` (a half-erased page; a partially open page whose next page is not open;
//!     two partially open pages; no open page at all). Such a map is latched before
//!     anything is written. Residual: corruption the crate finds only in the middle of a
//!     store (an item it cannot find again during a migration) is repaired by the crate
//!     with writes allowed; the `Corrupted` it may still return then latches.
//! - Items whose data fails the crate's CRC are skipped silently (no error): a damaged newest
//!   item makes an older version of the record, or none, visible.
//!
//! Corruption found by any call latches read-only until the map is rebuilt (reboot): later
//! stores and erases return [`MapError::ReadOnly`] without touching the flash. Flash I/O
//! errors and a full map are not latched (the old record is intact; m1-config retries).
//! Not cancellation-safe: a store future must run to completion (the crate's own rule).

use core::ops::Range;

use config::{Op, RecordBytes, RecordKey, MAX_RECORD_LEN};
use embedded_storage_async::nor_flash::{
    ErrorType, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use sequential_storage::cache::{Cache, Uncached};
use sequential_storage::map::{MapConfig, MapConfigError, MapStorage};
use sequential_storage::Error;

use crate::FLASH_WORD;

/// The map's work buffer: a `u8` key plus the largest record, rounded up to a flash word.
pub const DATA_BUFFER_LEN: usize = (1 + MAX_RECORD_LEN).next_multiple_of(FLASH_WORD);

/// Bits that must be 0 for a page marker word to count as written (sequential-storage 8.0.2
/// `GenericStorage::get_page_state`, `HALF_MARKER_BITS`).
const MARKER_ZERO_BITS: u32 = 4;
/// sequential-storage's `MAX_WORD_SIZE`; `MapConfig::try_new` refuses larger words.
const MAX_WORD: usize = 32;

/// What a map call reports. Only [`MapError::Corrupted`] changes the map's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapError<E> {
    /// The map is read-only (corruption seen earlier, or set at boot); nothing was sent to
    /// the flash.
    ReadOnly,
    /// This call found corruption; the map is read-only from now on and nothing was written
    /// after the corruption was seen.
    Corrupted,
    /// A flash I/O error. Not latched.
    Flash(E),
    /// No room left, even after garbage collection. Not latched.
    Full,
    /// Empty or longer than [`MAX_RECORD_LEN`]; nothing was sent to the flash.
    BadRecord,
}

/// The guard between the map and the flash: writes and erases go through only while
/// `writable` is set, which is only inside [`RecordMap::write`]'s store call.
struct Guard<F> {
    inner: F,
    writable: bool,
    refused: bool,
}

#[derive(Debug)]
enum GuardError<E> {
    Refused,
    Flash(E),
}

impl<E: NorFlashError> NorFlashError for GuardError<E> {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            GuardError::Refused => NorFlashErrorKind::Other,
            GuardError::Flash(e) => e.kind(),
        }
    }
}

impl<F: ErrorType> ErrorType for Guard<F> {
    type Error = GuardError<F::Error>;
}

impl<F: NorFlash> Guard<F> {
    fn admit(&mut self) -> Result<(), GuardError<F::Error>> {
        if self.writable {
            Ok(())
        } else {
            self.refused = true;
            Err(GuardError::Refused)
        }
    }
}

impl<F: NorFlash> ReadNorFlash for Guard<F> {
    const READ_SIZE: usize = F::READ_SIZE;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.inner
            .read(offset, bytes)
            .await
            .map_err(GuardError::Flash)
    }

    fn capacity(&self) -> usize {
        self.inner.capacity()
    }
}

impl<F: NorFlash> NorFlash for Guard<F> {
    const WRITE_SIZE: usize = F::WRITE_SIZE;
    const ERASE_SIZE: usize = F::ERASE_SIZE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        self.admit()?;
        self.inner
            .write(offset, bytes)
            .await
            .map_err(GuardError::Flash)
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.admit()?;
        self.inner.erase(from, to).await.map_err(GuardError::Flash)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageState {
    Open,
    PartialOpen,
    Closed,
    HalfErased,
}

type Map<F> = MapStorage<u8, Guard<F>, Cache<Uncached, Uncached, Uncached, u8>>;

/// The records of one `nvs` partition. One instance per partition, owned by one task.
pub struct RecordMap<F: NorFlash> {
    map: Map<F>,
    buf: [u8; DATA_BUFFER_LEN],
    read_only: bool,
}

impl<F: NorFlash> RecordMap<F> {
    /// A map over `range` (flash addresses, whole sectors, at least two). Reads nothing.
    pub fn new(flash: F, range: Range<u32>) -> Result<Self, MapConfigError> {
        let config = MapConfig::try_new(range)?;
        let guard = Guard {
            inner: flash,
            writable: false,
            refused: false,
        };
        Ok(RecordMap {
            map: MapStorage::new(guard, config, Cache::new_uncached()),
            buf: [0; DATA_BUFFER_LEN],
            read_only: false,
        })
    }

    /// True once corruption was seen or [`RecordMap::set_read_only`] was called.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Refuse every later store and erase (boot read-only mode, design D7).
    pub fn set_read_only(&mut self) {
        self.read_only = true;
    }

    /// The flash underneath, e.g. to read back an image built on a [`crate::RamFlash`].
    pub fn flash(&mut self) -> &mut F {
        &mut self.map.flash().inner
    }

    /// The stored record, `None` if absent or erased. Never writes, also when read-only.
    pub async fn fetch(
        &mut self,
        key: RecordKey,
    ) -> Result<Option<RecordBytes>, MapError<F::Error>> {
        self.map.flash().writable = false;
        let res = match self
            .map
            .fetch_item::<&[u8]>(&mut self.buf, &(key as u8))
            .await
        {
            // The empty tombstone is an erased record.
            Ok(Some([])) | Ok(None) => Ok(Some(None)),
            // `None`: longer than any record, i.e. damaged.
            Ok(Some(bytes)) => Ok(RecordBytes::from_slice(bytes).ok().map(Some)),
            Err(e) => Err(e),
        };
        match self.outcome(res)? {
            Some(record) => Ok(record),
            None => {
                self.read_only = true;
                Err(MapError::Corrupted)
            }
        }
    }

    /// The boot read (design D2, D7): every present record, in [`RecordKey::ALL`] order, to
    /// `found`. On any error the map turns read-only and the error is returned; the caller
    /// then treats every record as unreadable ("a map that does not open reads as
    /// corrupted"). Never writes.
    pub async fn load(
        &mut self,
        mut found: impl FnMut(RecordKey, RecordBytes),
    ) -> Result<(), MapError<F::Error>> {
        let res = self.read_all(&mut found).await;
        if res.is_err() {
            self.read_only = true;
        }
        res
    }

    async fn read_all(
        &mut self,
        found: &mut impl FnMut(RecordKey, RecordBytes),
    ) -> Result<(), MapError<F::Error>> {
        self.audit().await?;
        for key in RecordKey::ALL {
            if let Some(bytes) = self.fetch(key).await? {
                found(key, bytes);
            }
        }
        Ok(())
    }

    /// Replace `key`'s record with `bytes` (one map item).
    pub async fn store(&mut self, key: RecordKey, bytes: &[u8]) -> Result<(), MapError<F::Error>> {
        if bytes.is_empty() || bytes.len() > MAX_RECORD_LEN {
            return Err(MapError::BadRecord);
        }
        self.write(key as u8, bytes).await
    }

    /// Erase `key`'s record (stores the empty tombstone).
    pub async fn erase(&mut self, key: RecordKey) -> Result<(), MapError<F::Error>> {
        self.write(key as u8, &[]).await
    }

    /// Run one `ConfigManager` operation (m1-config D1); `Ok` is `done(ok = true)`.
    pub async fn perform(&mut self, op: &Op) -> Result<(), MapError<F::Error>> {
        match op {
            Op::Write { key, bytes } => self.store(*key, bytes).await,
            Op::Erase { key } => self.erase(*key).await,
        }
    }

    async fn write(&mut self, key: u8, value: &[u8]) -> Result<(), MapError<F::Error>> {
        if self.read_only {
            return Err(MapError::ReadOnly);
        }
        self.audit().await?;

        self.map.flash().writable = true;
        let res = self.map.store_item(&mut self.buf, &key, &value).await;
        self.map.flash().writable = false;
        self.outcome(res)
    }

    /// Read every page's two marker words and check the invariants sequential-storage relies
    /// on (module doc). Reads only; latches on a violation.
    async fn audit(&mut self) -> Result<(), MapError<F::Error>> {
        let range = self.map.flash_range();
        let page_len = F::ERASE_SIZE as u32;
        let pages = (range.end - range.start) / page_len;
        let (mut first, mut prev) = (None, None);
        let (mut partial, mut open, mut sound) = (0u32, false, true);
        for page in 0..pages {
            let start = range.start + page * page_len;
            let head = self.marked(start).await?;
            let tail = self.marked(start + page_len - F::READ_SIZE as u32).await?;
            let state = match (head, tail) {
                (false, false) => PageState::Open,
                (true, false) => PageState::PartialOpen,
                (true, true) => PageState::Closed,
                // An erase that did not finish.
                (false, true) => PageState::HalfErased,
            };
            sound &= state != PageState::HalfErased
                && !(prev == Some(PageState::PartialOpen) && state != PageState::Open);
            partial += u32::from(state == PageState::PartialOpen);
            open |= state == PageState::Open;
            first.get_or_insert(state);
            prev = Some(state);
        }
        // The last page's next page is the first one.
        sound &= !(prev == Some(PageState::PartialOpen) && first != Some(PageState::Open));
        if sound && partial <= 1 && open {
            Ok(())
        } else {
            self.read_only = true;
            Err(MapError::Corrupted)
        }
    }

    async fn marked(&mut self, address: u32) -> Result<bool, MapError<F::Error>> {
        let mut word = [0u8; MAX_WORD];
        let word = word.get_mut(..F::READ_SIZE).ok_or(MapError::Corrupted)?;
        let flash = &mut self.map.flash().inner;
        flash.read(address, word).await.map_err(MapError::Flash)?;
        Ok(word.iter().map(|b| b.count_zeros()).sum::<u32>() >= MARKER_ZERO_BITS)
    }

    /// Map the crate's result, latching read-only on corruption (design D7).
    fn outcome<T>(
        &mut self,
        res: Result<T, Error<GuardError<F::Error>>>,
    ) -> Result<T, MapError<F::Error>> {
        let repair_refused = core::mem::take(&mut self.map.flash().refused);
        let err = match res {
            _ if repair_refused => MapError::Corrupted,
            Ok(v) => return Ok(v),
            Err(Error::Storage {
                value: GuardError::Flash(e),
                ..
            }) => MapError::Flash(e),
            Err(Error::FullStorage) => MapError::Full,
            Err(Error::ItemTooBig | Error::BufferTooBig) => MapError::BadRecord,
            // `Corrupted`, and what only damaged data can cause here (`BufferTooSmall`: an
            // item longer than any record; `SerializationError`: an item without a key
            // byte; `LogicBug`).
            Err(_) => MapError::Corrupted,
        };
        if matches!(err, MapError::Corrupted) {
            self.read_only = true;
        }
        Err(err)
    }
}
