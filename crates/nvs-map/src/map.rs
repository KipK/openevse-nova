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
//!   - reads run with writes and erases refused. Reading never writes, so a refused write
//!     during a read can only be the repair: the map is corrupted, nothing reached the flash;
//!   - `load` and every store first check the whole map, read-only ([`check`]). A map that
//!     fails it is latched before anything is written. Residual: corruption the crate finds
//!     only in the middle of a store, on data that passed the check (an item it cannot find
//!     again during a migration), is repaired by the crate with writes allowed; the
//!     `Corrupted` it may still return then latches.
//!
//! # Power cuts (what the check admits, and what is done about it)
//! A power cut is a normal event: it must never latch, and never show a value that was not
//! the last one acknowledged for a record that limits charging. What it can leave:
//! - **a torn item** at the tail of the partially open page (the crate writes the header,
//!   then the data, in address order). Before the next store it is turned into an erased
//!   item (header CRC 0), writing the flash directly (the crate's cache is `Uncached`, it
//!   keeps no item positions), so the crate's next item does not follow damage:
//!   - cut in the data: the CRC word set to 0, the length kept: what the crate's own
//!     `ItemHeader::erase_data` writes, one word. A cut in that write leaves a CRC that still
//!     fails, the same torn item; the next store writes it again;
//!   - cut in the header (its length CRC fails; the crate would skip one word at a time and
//!     append mid-header): a whole erased header, with the smallest length whose bits can
//!     still be programmed over what the cut left and that fits the page. The length the
//!     cut store meant always qualifies (its data was never written). A cut in that write
//!     leaves a header the same rule maps to the same length (it only cleared bits of it),
//!     or an intact header of that length, a data cut above.
//!
//!   Both need a flash where a word can be programmed again (`MultiwriteNorFlash`).
//! - **the key of a torn store is unreadable**, not its previous version: a torn item cannot
//!   be told apart from bit rot of an acknowledged one (an installer maximum lowered to
//!   16 A must never read back as the 32 A before it). Its suspects are the keys its first
//!   data byte may have been programmed to (a write only clears bits); none when no data
//!   byte was written (nothing acknowledged can be lost there). `load` reports a suspect as
//!   an empty record (unreadable: no envelope is empty). Before the next store, every
//!   suspect gets a poison item ([`POISON`], a record no envelope decodes), so it stays
//!   unreadable until it is stored again, also once garbage collection has dropped the
//!   erased item and copied the key's previous version forward. A key is a suspect while
//!   no poison of it follows a torn or erased item it is suspected of; a later ordinary
//!   store does not count (a copy cannot be told apart from it), so a store of a suspect
//!   key writes its poison first.
//! - **an interrupted garbage collection** (`store_item_inner`: close the full page, mark the
//!   next one partially open, copy the live items of the page after it, erase that page):
//!   - the partially open page holds nothing but copies of the items of the intact closed
//!     page after it (compared by header, in order): the crate redoes the migration at the
//!     next store (its own repair, writes allowed). Reads are right meanwhile (copies and
//!     originals are the same bytes); a torn copy is no torn store;
//!   - the page after the partially open one is half erased (the erase starts after the
//!     last copy): `load` and stores finish erasing it first;
//!   - an open page that is not blank, with no partially open page (the crate's repair
//!     began erasing the copies): erased first. The crate never reads an open page.
//! - **a partly written page marker** (fewer than 4 zero bits): the crate reads it as not
//!   written; the check does the same.
//!
//! Every acknowledged store is read back, with writes refused, and compared: a store whose
//! bytes are not what the next boot will read returns [`MapError::ReadBack`].
//!
//! Corruption found by any call latches read-only until the map is rebuilt (reboot): later
//! stores and erases return [`MapError::ReadOnly`] without touching the flash. Flash I/O
//! errors, a read-back mismatch and a full map are not latched by the call that sees them (the
//! old record is intact; m1-config retries), but what they leave on the flash may fail a later
//! check. Not cancellation-safe: a store future must run to completion (the crate's own rule).
//! The map needs at least three pages (the page a garbage collection empties is never the
//! one being written).

mod check;

use core::ops::Range;

use config::{Op, RecordBytes, RecordKey, MAX_RECORD_LEN};
use embedded_storage_async::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use sequential_storage::cache::{Cache, Uncached};
use sequential_storage::map::{MapConfig, MapConfigError, MapStorage};
use sequential_storage::Error;

use crate::FLASH_WORD;
use check::{erased_header, Repair, Survey, Torn};

/// The map's work buffer: a `u8` key plus the largest record, rounded up to a flash word.
pub const DATA_BUFFER_LEN: usize = (1 + MAX_RECORD_LEN).next_multiple_of(FLASH_WORD);

/// The value of a poison item: shorter than any record envelope, so it never decodes
/// (m1-config D4: unreadable, the fail-safe of that record).
pub const POISON: [u8; 1] = [0x00];

/// Bits that must be 0 for a page marker word to count as written (sequential-storage 8.0.2
/// `GenericStorage::get_page_state`, `HALF_MARKER_BITS`).
const MARKER_ZERO_BITS: u32 = 4;
/// sequential-storage's `MAX_WORD_SIZE`; `MapConfig::try_new` refuses larger words.
const MAX_WORD: usize = 32;
/// sequential-storage's item header: data CRC (`u32` LE, 0 = erased item), data length
/// (`u16` LE), CRC of the length (`u16` LE); written before the data (8.0.2 `ItemHeader`).
const HEADER_LEN: usize = 8;
/// The data CRC field at the start of the header.
const CRC_LEN: usize = 4;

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
    /// A write went through but reading it back gave other bytes (a store, a poison, the
    /// neutralizing of a torn item or a repair before it): a flash fault. Not latched; the
    /// record must be treated as not written.
    ReadBack,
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

type Map<F> = MapStorage<u8, Guard<F>, Cache<Uncached, Uncached, Uncached, u8>>;

/// The records of one `nvs` partition. One instance per partition, owned by one task.
pub struct RecordMap<F: NorFlash> {
    map: Map<F>,
    buf: [u8; DATA_BUFFER_LEN],
    read_only: bool,
}

impl<F: MultiwriteNorFlash> RecordMap<F> {
    /// A map over `range` (flash addresses, whole sectors, at least three). Reads nothing.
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

    /// The flash underneath, **bypassing the guard and the latch**: tests only (feature
    /// `test-util`), e.g. to damage a map or cut the power.
    #[cfg(feature = "test-util")]
    pub fn flash(&mut self) -> &mut F {
        &mut self.map.flash().inner
    }

    /// The boot read (design D2, D7): every record present, in [`RecordKey::ALL`] order, to
    /// `found`; an empty record is unreadable (a torn store's suspect, module doc). On any
    /// error the map turns read-only and the error is returned; the caller then treats every
    /// record as unreadable ("a map that does not open reads as corrupted"). Writes only to
    /// finish an interrupted erase (module doc), never when read-only.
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
        let suspects = self.settle(false).await?.suspects;
        for key in RecordKey::ALL {
            if suspects.contains(key) {
                found(key, RecordBytes::new());
            } else if let Some(bytes) = self.fetch(key).await? {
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
        self.write(key, bytes).await
    }

    /// Erase `key`'s record (stores the empty tombstone).
    pub async fn erase(&mut self, key: RecordKey) -> Result<(), MapError<F::Error>> {
        self.write(key, &[]).await
    }

    /// Run one `ConfigManager` operation (m1-config D1); `Ok` is `done(ok = true)`.
    pub async fn perform(&mut self, op: &Op) -> Result<(), MapError<F::Error>> {
        match op {
            Op::Write { key, bytes } => self.store(*key, bytes).await,
            Op::Erase { key } => self.erase(*key).await,
        }
    }

    async fn write(&mut self, key: RecordKey, value: &[u8]) -> Result<(), MapError<F::Error>> {
        if self.read_only {
            return Err(MapError::ReadOnly);
        }
        // `key` included: its own store would not clear it (module doc).
        for suspect in self.settle(true).await?.suspects.iter() {
            self.put(suspect, &POISON).await?;
        }
        self.put(key, value).await
    }

    /// Check the map and do what loses nothing first (module doc): finish an interrupted
    /// erase, and before a store (`storing`) neutralize a torn item. Every such write is
    /// checked again after.
    async fn settle(&mut self, storing: bool) -> Result<Survey, MapError<F::Error>> {
        let mut survey = self.check().await?;
        if let Repair::Erase(page) = survey.repair {
            if self.read_only {
                return Err(MapError::ReadOnly);
            }
            let end = page + F::ERASE_SIZE as u32;
            let inner = &mut self.map.flash().inner;
            inner.erase(page, end).await.map_err(MapError::Flash)?;
            survey = self.check().await?;
            if matches!(survey.repair, Repair::Erase(_)) {
                return Err(MapError::ReadBack);
            }
        }
        if let (true, Some(torn)) = (storing, survey.torn) {
            self.neutralize(torn).await?;
            survey = self.check().await?;
            if survey.torn.is_some() {
                return Err(MapError::ReadBack);
            }
        }
        Ok(survey)
    }

    /// One crate store, read back.
    async fn put(&mut self, key: RecordKey, value: &[u8]) -> Result<(), MapError<F::Error>> {
        self.map.flash().writable = true;
        let res = self
            .map
            .store_item(&mut self.buf, &(key as u8), &value)
            .await;
        self.map.flash().writable = false;
        self.outcome(res)?;

        // Acknowledge only what the next boot will read (an erase reads back as absent).
        let back = self.fetch(key).await?;
        if back.as_deref().unwrap_or_default() == value {
            Ok(())
        } else {
            Err(MapError::ReadBack)
        }
    }

    /// The newest intact item of `key`, `None` if absent or erased: what the crate reads,
    /// without the suspects of [`RecordMap::load`]. Never writes.
    async fn fetch(&mut self, key: RecordKey) -> Result<Option<RecordBytes>, MapError<F::Error>> {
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

    /// Turn `torn` into an erased item (module doc). Writes the flash directly; the caller
    /// checked that the map is writable and checks the result.
    async fn neutralize(&mut self, torn: Torn) -> Result<(), MapError<F::Error>> {
        let word = word::<F>();
        let header_len = HEADER_LEN.next_multiple_of(word);
        let (at, length, len) = match torn {
            // Only the words that hold the CRC: the rest of the header is already this.
            Torn::Data { at, length } => (at, length, CRC_LEN.next_multiple_of(word)),
            Torn::Header { at, data_end } => {
                let mut buf = [0u8; MAX_WORD];
                let now = buf.get_mut(..header_len).ok_or(MapError::Corrupted)?;
                read(&mut self.map.flash().inner, at, now).await?;
                let now = buf.first_chunk::<HEADER_LEN>().ok_or(MapError::Corrupted)?;
                let room = data_end.saturating_sub(at.saturating_add(header_len as u32));
                let length = (0..=u16::MAX)
                    .take_while(|&l| usize::from(l).next_multiple_of(word) as u32 <= room)
                    .find(|&l| {
                        let target = erased_header(l);
                        target.iter().zip(now).all(|(t, n)| t & n == *t)
                    });
                let Some(length) = length else {
                    // Not what a cut store leaves (its own length would do).
                    self.read_only = true;
                    return Err(MapError::Corrupted);
                };
                (at, length, header_len)
            }
        };
        // Programming 0xFF changes nothing: only the header fields are written.
        let mut raw = [0xFFu8; MAX_WORD];
        for (r, h) in raw.iter_mut().zip(erased_header(length)) {
            *r = h;
        }
        let bytes = raw.get(..len).ok_or(MapError::Corrupted)?;
        self.map
            .flash()
            .inner
            .write(at, bytes)
            .await
            .map_err(MapError::Flash)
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

/// Whether `sector` (one whole page, as read) holds anything the record map reads: its start
/// marker is written (at least 4 zero bits in its first flash word, as sequential-storage
/// 8.0.2 reads it). A sector without it is blank, foreign, or what an erase that did not
/// finish left of a sector; the map never reads it, so erasing it loses no record. For the
/// boot format rule (firmware `storage`).
pub fn holds_map_data(sector: &[u8]) -> bool {
    sector
        .get(..FLASH_WORD)
        .is_some_and(|w| w.iter().map(|b| b.count_zeros()).sum::<u32>() >= MARKER_ZERO_BITS)
}

async fn read<F: NorFlash>(
    flash: &mut F,
    address: u32,
    bytes: &mut [u8],
) -> Result<(), MapError<F::Error>> {
    flash.read(address, bytes).await.map_err(MapError::Flash)
}

/// The flash word: the item layout unit.
const fn word<F: NorFlash>() -> usize {
    if F::READ_SIZE > F::WRITE_SIZE {
        F::READ_SIZE
    } else {
        F::WRITE_SIZE
    }
}
