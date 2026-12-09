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
//!   - `load` and every store first check the whole map, read-only (the "check" below). A
//!     map that fails it is latched before anything is written. Residual: corruption the
//!     crate finds only in the middle of a store, on data that passed the check (an item it
//!     cannot find again during a migration), is repaired by the crate with writes allowed;
//!     the `Corrupted` it may still return then latches.
//! - Items whose header or data fails the crate's CRC are skipped silently (no error): a
//!   damaged newest item would make an older version of the record, or none, visible. The
//!   check below admits such an item only where a power cut leaves one.
//!
//! # The check (layout of sequential-storage 8.0.2, `item.rs` and `lib.rs`)
//! Page markers: the states that make a store, its garbage collection or the repair return
//! or act on `Corrupted` (a half-erased page; a partially open page whose next page is not
//! open, wrapping around; two partially open pages; no open page at all). Items: every page
//! in use is walked the way the crate walks it, with the crate's CRCs. Damage anywhere but
//! the tail of the partially open page is corruption: an open page that is not blank; a
//! damaged item or header on a closed page or followed by anything the crate can read;
//! anything but erased bytes after the last item. The one damage a power cut makes is the
//! torn item of the store it interrupted, at that tail, never acknowledged ([`Torn`]); it
//! reads as the old value. Bit rot of the newest item at that tail looks the same and also
//! reads as the old value. Erased items (header CRC 0) are skipped by the crate and admitted
//! anywhere: this adapter makes them, below.
//!
//! # Neutralizing a torn item before the next store
//! The crate appends the next item after a torn one, which would leave damage before an
//! intact item. So a store first turns a torn item into an erased one, writing the flash
//! directly (the crate's cache is `Uncached`, it keeps no item positions):
//! - cut in the data: the CRC word of the header set to 0, the length kept: what the crate's
//!   own `ItemHeader::erase_data` writes, one word. A cut in that write leaves a CRC that
//!   still fails, the same torn item; the next store writes it again;
//! - cut in the header (its length CRC fails; the crate would skip one word at a time and
//!   append mid-header): a whole erased header, with the smallest length whose bits can still
//!   be programmed over what the cut left and that fits the page. The length the cut store
//!   meant always qualifies (its data was never written). A cut in that write leaves either
//!   a header the same rule maps to the same length (it only cleared bits of it), or an
//!   intact header of that length, a data cut above.
//!
//! Both need a flash where a word can be programmed again (`MultiwriteNorFlash`). A torn
//! item made by bit rot of the newest item is neutralized the same way: its previous version
//! stays visible for good (design D7 residual).
//!
//! Every acknowledged store is read back, with writes refused, and compared: a store whose
//! bytes are not what the next boot will read returns [`MapError::ReadBack`].
//!
//! Corruption found by any call latches read-only until the map is rebuilt (reboot): later
//! stores and erases return [`MapError::ReadOnly`] without touching the flash. Flash I/O
//! errors, a read-back mismatch and a full map are not latched by the call that sees them (the
//! old record is intact; m1-config retries), but what they leave on the flash may fail a later
//! check. Not cancellation-safe: a store future must run to completion (the crate's own rule).

use core::ops::Range;

use config::{Op, RecordBytes, RecordKey, MAX_RECORD_LEN};
use embedded_storage_async::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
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
    /// A write went through but reading it back gave other bytes (the store, or the
    /// neutralizing of a torn item before it): a flash fault. Not latched; the record must be
    /// treated as not written.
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

/// The item a power cut during a store leaves at the tail of the partially open page (the
/// crate writes the header, then the data, in address order).
#[derive(Clone, Copy)]
enum Torn {
    /// The cut was in the data: the header is intact, its data CRC fails.
    Data { at: u32, length: u16 },
    /// The cut was in the header: its length CRC fails. `data_end`: where the page's items end.
    Header { at: u32, data_end: u32 },
}

/// What the check found.
enum Survey {
    /// Damage a power cut does not leave: latch.
    Corrupt,
    /// Sound, but for at most one torn item.
    Sound(Option<Torn>),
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

impl<F: MultiwriteNorFlash> RecordMap<F> {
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

    /// The flash underneath, **bypassing the guard and the latch**: for tools and tests only
    /// (e.g. to read back an image built on a [`crate::RamFlash`]). Firmware code never calls
    /// it.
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
        self.check().await?;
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
        if let Some(torn) = self.check().await? {
            self.neutralize(torn).await?;
            if self.check().await?.is_some() {
                return Err(MapError::ReadBack);
            }
        }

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

    /// The check of the module doc. Reads only; latches on a violation and returns the torn
    /// item, if any. Flash I/O errors are returned, not latched.
    async fn check(&mut self) -> Result<Option<Torn>, MapError<F::Error>> {
        match self.survey().await? {
            Survey::Sound(torn) => Ok(torn),
            Survey::Corrupt => {
                self.read_only = true;
                Err(MapError::Corrupted)
            }
        }
    }

    async fn survey(&mut self) -> Result<Survey, MapError<F::Error>> {
        let range = self.map.flash_range();
        let page_len = F::ERASE_SIZE as u32;
        let pages = (range.end - range.start) / page_len;
        let (mut first, mut prev) = (None, None);
        let (mut partial, mut open, mut torn) = (0u32, false, None);
        for page in 0..pages {
            let start = range.start + page * page_len;
            let end = start + page_len;
            let head = self.marked(start).await?;
            let tail = self.marked(end - F::READ_SIZE as u32).await?;
            let state = match (head, tail) {
                (false, false) => PageState::Open,
                (true, false) => PageState::PartialOpen,
                (true, true) => PageState::Closed,
                // An erase that did not finish.
                (false, true) => PageState::HalfErased,
            };
            let content = match state {
                PageState::HalfErased => Survey::Corrupt,
                PageState::Open if self.blank(start, end).await? => Survey::Sound(None),
                PageState::Open => Survey::Corrupt,
                PageState::PartialOpen => self.items(start, end).await?,
                PageState::Closed => match self.items(start, end).await? {
                    Survey::Sound(None) => Survey::Sound(None),
                    _ => Survey::Corrupt,
                },
            };
            let Survey::Sound(found) = content else {
                return Ok(Survey::Corrupt);
            };
            if prev == Some(PageState::PartialOpen) && state != PageState::Open {
                return Ok(Survey::Corrupt);
            }
            torn = torn.or(found);
            partial += u32::from(state == PageState::PartialOpen);
            open |= state == PageState::Open;
            first.get_or_insert(state);
            prev = Some(state);
        }
        // The last page's next page is the first one.
        let wraps = prev == Some(PageState::PartialOpen) && first != Some(PageState::Open);
        Ok(if !wraps && partial <= 1 && open {
            Survey::Sound(torn)
        } else {
            Survey::Corrupt
        })
    }

    async fn marked(&mut self, address: u32) -> Result<bool, MapError<F::Error>> {
        let mut word = [0u8; MAX_WORD];
        let word = word.get_mut(..F::READ_SIZE).ok_or(MapError::Corrupted)?;
        read(&mut self.map.flash().inner, address, word).await?;
        Ok(word.iter().map(|b| b.count_zeros()).sum::<u32>() >= MARKER_ZERO_BITS)
    }

    /// Whether `from..to` holds erased bytes only.
    async fn blank(&mut self, from: u32, to: u32) -> Result<bool, MapError<F::Error>> {
        let chunk = DATA_BUFFER_LEN / F::READ_SIZE * F::READ_SIZE;
        let mut at = from;
        while at < to {
            let len = chunk.min((to - at) as usize);
            let Some(piece) = self.buf.get_mut(..len) else {
                return Ok(false);
            };
            read(&mut self.map.flash().inner, at, piece).await?;
            if piece.iter().any(|&b| b != 0xFF) {
                return Ok(false);
            }
            at += len as u32;
        }
        Ok(true)
    }

    /// Walk the items of the page at `start..end` as sequential-storage does (`ItemHeaderIter`
    /// and `ItemIter`) and judge any damage found (module doc): at most one torn item, last.
    async fn items(&mut self, start: u32, end: u32) -> Result<Survey, MapError<F::Error>> {
        let word = F::READ_SIZE.max(F::WRITE_SIZE);
        let header_len = HEADER_LEN.next_multiple_of(word);
        let data_end = end - word as u32;
        let mut at = start + word as u32;
        let mut torn = None;
        let mut raw = [0u8; MAX_WORD];
        let Some(raw) = raw.get_mut(..header_len) else {
            return Ok(Survey::Corrupt);
        };
        while at.saturating_add(header_len as u32) <= data_end {
            read(&mut self.map.flash().inner, at, raw).await?;
            if raw.iter().all(|&b| b == 0xFF) {
                break;
            }
            let Some(head) = raw.first_chunk::<HEADER_LEN>() else {
                return Ok(Survey::Corrupt);
            };
            let header = Header::parse(head);
            let data_len = usize::from(header.length).next_multiple_of(word);
            let next = at.saturating_add((header_len + data_len) as u32);
            if !header.length_intact || next > data_end {
                // The crate skips one word and reads a header there. A cut in a header damages
                // the words of that header only.
                match torn {
                    None => torn = Some(Torn::Header { at, data_end }),
                    Some(Torn::Header { at: first, .. }) if at < first + header_len as u32 => {}
                    Some(_) => return Ok(Survey::Corrupt),
                }
                at += word as u32;
                continue;
            }
            if torn.is_some() {
                // Something the crate reads after a torn item: not a power cut.
                return Ok(Survey::Corrupt);
            }
            // CRC 0: an erased item (a neutralized torn item), skipped by the crate.
            if header.crc != 0 {
                // Longer than any record: the crate's fetch fails on it too.
                let Some(data) = self.buf.get_mut(..data_len) else {
                    return Ok(Survey::Corrupt);
                };
                read(&mut self.map.flash().inner, at + header_len as u32, data).await?;
                let intact = data
                    .get(..usize::from(header.length))
                    .is_some_and(|data| item_crc(data) == header.crc);
                if !intact {
                    torn = Some(Torn::Data {
                        at,
                        length: header.length,
                    });
                }
            }
            at = next;
        }
        Ok(if self.blank(at, data_end).await? {
            Survey::Sound(torn)
        } else {
            Survey::Corrupt
        })
    }

    /// Turn `torn` into an erased item (module doc). Writes the flash directly; the caller
    /// checked that the map is writable and checks the result.
    async fn neutralize(&mut self, torn: Torn) -> Result<(), MapError<F::Error>> {
        let word = F::READ_SIZE.max(F::WRITE_SIZE);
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

async fn read<F: NorFlash>(
    flash: &mut F,
    address: u32,
    bytes: &mut [u8],
) -> Result<(), MapError<F::Error>> {
    flash.read(address, bytes).await.map_err(MapError::Flash)
}

/// An item header as read, before any check.
struct Header {
    crc: u32,
    length: u16,
    length_intact: bool,
}

impl Header {
    fn parse(raw: &[u8; HEADER_LEN]) -> Header {
        let [c0, c1, c2, c3, l0, l1, k0, k1] = *raw;
        Header {
            crc: u32::from_le_bytes([c0, c1, c2, c3]),
            length: u16::from_le_bytes([l0, l1]),
            length_intact: length_crc(&[l0, l1]) == u16::from_le_bytes([k0, k1]),
        }
    }
}

/// The header sequential-storage 8.0.2 writes for an erased item of `length` data bytes
/// (`ItemHeader::write` with no CRC).
fn erased_header(length: u16) -> [u8; HEADER_LEN] {
    let [l0, l1] = length.to_le_bytes();
    let [k0, k1] = length_crc(&[l0, l1]).to_le_bytes();
    [0, 0, 0, 0, l0, l1, k0, k1]
}

/// sequential-storage 8.0.2 `crc16` (CRC-16F/4.2, never 0xFFFF), over the length field.
fn length_crc(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0x1A2E
            } else {
                crc >> 1
            };
        }
    }
    match crc ^ 0xFFFF {
        0xFFFF => 0xFFFE,
        crc => crc,
    }
}

/// sequential-storage 8.0.2 `adapted_crc32` (CRC-32C, initial value 0xEEEEEEEE, never 0, low
/// byte never 0x00 or 0xFF), over an item's data.
fn item_crc(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xEEEE_EEEE;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0x82F6_3B78
            } else {
                crc >> 1
            };
        }
    }
    match !crc {
        0 => 1,
        crc if matches!(crc & 0xFF, 0x00 | 0xFF) => crc ^ 1,
        crc => crc,
    }
}
