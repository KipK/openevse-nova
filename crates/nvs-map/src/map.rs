//! The record map and its read-only latch (design D7 "Read-only mode" and "Run-time latch").
//!
//! One `sequential-storage` map item per record. Key: the record's [`map_code`]. Value, the
//! frame: the code again, zero pad bytes, the body, then the trailer byte 0x00. The body is
//! the record envelope (m1-config D2, at most [`MAX_RECORD_LEN`] bytes, starting with its key,
//! never 0), empty for a tombstone, `[0xA5]` for a poison. The pad makes the item's data (the
//! crate's key byte, then the frame) one byte longer than a multiple of the flash word: the
//! crate writes the whole words first, then the last word, which holds the trailer alone
//! (8.0.2 `Item::write_raw`), so the key bytes are complete before the trailer is written.
//! An erase stores a tombstone: one item write, as atomic as a store, where the crate's
//! `remove_item` would mark every old item of the key one by one. Every record keeps an item: a store first writes a tombstone for any
//! record without one, so a page that holds no record's newest version can be told.
//!
//! "Every record" is every *kept* kind ([`RecordMap::keep_every_kind`]; m2-mqtt-client D7 "Keys
//! before the mark"): until the running image is marked valid, the kinds the image it may roll
//! back to knows ([`config::ROLLBACK_KINDS`]). Before the mark, a kind outside them gets no
//! item it does not already have: no tombstone, no poison, and its erase while it has no
//! intact item writes nothing. An image older than "Kinds of a later image" below reads a copy of an
//! unknown kind on a page whose collection a cut interrupted as no copy, and latches read-only
//! (design A10). So the MQTT and vehicle kinds may have no item at all, before the mark and until the
//! first store after it; the first recovery rule below therefore asks for them only where the map
//! shows an item of them.
//!
//! # Kinds of a later image (m6-github-update 2.8)
//! An image installed over a later one finds items of kinds that it does not know. They are of the
//! same scheme: the same frame, one of the 28 codes of two bits ([`map_code`]), at most
//! [`MAX_RECORD_LEN`] bytes. The check then counts them as any other: their copies are copies, the
//! page that holds their newest version is not erased, and damage that names one of them names no
//! known kind. So they never make the known records unreadable, and the later image finds its own
//! again. Nothing is written for them: `load` does not give them, no tombstone, no poison.
//! Residuals: damage to the last item written, if of such a kind, is forgotten once a collection ran,
//! and the later image then reads the version before; with a flash fault, where a page whose erase
//! did not take alone holds the newest item of such a kind, that item is lost (the known kinds would
//! latch).
//!
//! For whoever adds a kind: by these residuals its record may read as an older one, or as absent,
//! after a stay on an image that does not know it. One that limits charging or access must not
//! take either for a permission.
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
//! # Power cuts and damage (what the check admits, and what is done about it)
//! A power cut is a normal event: it must never latch, and a record being written reads as its
//! old or its new value. Damage after a write (bit rot) must never show an older value of a
//! record that limits charging: that record is unreadable (its fail-safe) instead.
//! - **A damaged item** at the tail of the partially open page (any other damaged item
//!   latches). The crate writes the header, then the data, in address order, so a store cut
//!   short has its last byte unwritten (0xFF), and the trailer makes the last byte of every
//!   finished store 0x00. So:
//!   - last byte 0xFF: **torn**, never acknowledged. The record reads as its previous
//!     version, as the crate reads it (old or new: the spec's power cut);
//!   - last byte neither 0xFF nor 0x00, and the CRC passing with it 0x00: **unfinished**,
//!     the cut fell in the trailer's own write, after every other byte. The record reads as
//!     the value written (old or new: the spec's power cut; the CRC vouches for every byte
//!     of it), not as the crate reads it; before the next store the trailer's word is
//!     programmed to what the crate meant (the trailer and its zero padding: only bits
//!     cleared), and the crate reads the item from then on. A cut in that write leaves the
//!     same state. Damage to the trailer alone reads the same way: the value written;
//!   - otherwise, last byte written and CRC failing: **damaged after it was written**. Its
//!     record is unreadable (`load` reports it as an empty record, no envelope is empty)
//!     until stored again. Which record: the one either key byte names, the map key or the
//!     frame's copy (a byte with one bit flipped, or partly programmed, is no other code:
//!     [`map_code`]). With the trailer 0x00 and both key bytes damaged, every record whose
//!     code bits both hold (damage that only set bits), all of them if none (one bit flipped
//!     in each byte names its record either way); with a trailer partly written, only a
//!     record a key byte names. These rules depend on the codes only; `check::tests` proves them
//!     over the codes in use (m2-mqtt-client task 0.4) and the free ones. Damage to both key bytes,
//!     two or more bits in one of them, can name other records only, those of a later image
//!     included; so the record of this image for whose code the CRC passes, in both key bytes, is
//!     named too. Erasing the item (below) loses that CRC: the map remembers the record until its
//!     poison is written. Residuals: damage that turns the trailer into 0xFF (8 bit flips) reads
//!     as torn; damage to both key bytes and elsewhere in the item, or a power cut between that
//!     erase and the poison, can leave the record as its previous version.
//!
//!   Before the next store a torn or damaged item becomes an erased item (header CRC 0),
//!   writing the flash directly (the crate keeps item positions only inside one store call,
//!   below), so the crate's next item does not follow damage:
//!   - damage in the data: the CRC word set to 0, the length kept: what the crate's own
//!     `ItemHeader::erase_data` writes, one word. A cut in that write leaves a CRC that still
//!     fails, the same item; the next store writes it again;
//!   - damage in the header (its length CRC fails; the crate would skip one word at a time
//!     and append mid-header), only from a cut (the data after it unwritten): a whole erased
//!     header, with the smallest length whose bits can still be programmed over what the cut
//!     left and that fits the page. The length the cut store meant always qualifies. A cut in
//!     that write leaves a header the same rule maps to the same length (it only cleared bits
//!     of it), or an intact header of that length, a data cut above.
//!
//!   Both need a flash where a word can be programmed again (`MultiwriteNorFlash`). An erased
//!   item is judged as above from its data, which it keeps. A record a damaged item makes
//!   unreadable gets a poison item (the body `[0xA5]`) before the next
//!   store, its own store included (before the mark, a kind that is not kept and has no intact
//!   item gets none, except the RFID record when a key byte names it exactly: without it a
//!   collection would leave free access), so it stays unreadable once garbage collection has
//!   dropped the erased item and copied the previous version forward. It is unreadable while
//!   no poison of it follows a damaged or erased item that names it; a later ordinary store
//!   does not count (a copy cannot be told apart from it).
//! - **An interrupted garbage collection** (`store_item_inner`: close the full page, mark the
//!   next one partially open, copy the newest items of the page after it, erase that page),
//!   or the crate's repair of one (erase the partially open page, mark it again, copy again,
//!   erase the source page). The page after the partially open one, the source, when it is
//!   not the open buffer page:
//!   - **the first recovery rule** (m2-mqtt-client D7): every kind of *needed* has an intact
//!     item on another page: the source holds no newest version, whatever its state or damage.
//!     Erased first, by `load` too. *Needed*: the required kinds (every kind but the MQTT
//!     settings, which may have no item, module doc above), the kinds damaged or erased items
//!     on the other pages name, and, when the source walks intact, the kinds it holds items of
//!     and those its erased items name. Why no newest version is lost (an erase loses one only
//!     if it is a kind's newest and on the source): (1) a kind with an intact item on another
//!     page has a newer one there, the source being the oldest page; every required kind and
//!     every kind named off the source is such a kind. (2) The MQTT kind with the source
//!     intact: an item of it on the source puts it in *needed*, case (1); otherwise the source
//!     holds no version of it. (3) The MQTT kind with the source damaged and no item of it,
//!     intact or damaged, on another page: a power cut damages a closed source only in its
//!     erase, which the crate starts once the migration has copied every newest item (a copy
//!     of MQTT would then be on another page); a cut during the copies leaves the source
//!     intact, case (2). The other erases of a source, this adapter's own `Repair::Erase` and
//!     the crate's repair (`try_repair`), run only once this rule or the erase-began branch
//!     held: a cut in them leaves what is seen off the source unchanged and only shrinks what
//!     the source adds to *needed*, so the rule still holds. A newest MQTT version on that
//!     source needs a second fault, bit rot of
//!     the source during a migration that had not copied it yet: MQTT then reads absent
//!     (disabled). The same double fault on the vehicle topics, the RFID record or the input
//!     token, not required either, reads them as absent: for the RFID record that is free access
//!     (accepted, m4-rfid D5). The required kinds latch.
//!     The rule repairs a cut in the source's erase that leaves both page markers written,
//!     a plain power cut, while MQTT has no item;
//!   - its erase began (a marker reads unwritten, or bytes are left on an open page): the
//!     crate erases it only after the migration. Erased first;
//!   - intact and closed, the partially open page holding copies of its items only
//!     (compared by header, in order, each of a key with no item on the pages between and
//!     copied once; the last one may be cut short, torn or unfinished): the crate
//!     redoes the migration at the next store (its own repair, writes allowed). Reads are
//!     right meanwhile (copies and originals are the same bytes);
//!   - intact, closed, not empty, and the partially open page damaged with copies only
//!     before the damage: the crate's repair was erasing the copies, or a copy was damaged.
//!     That page is erased first;
//!   - the partially open page holding an item that is no copy is the newest page: the
//!     migration finished and the source's erase did not take (a flash fault). The first
//!     rule erases the source; if a record still lacks an item elsewhere, it latches;
//!   - anything else (the source damaged while it still holds a newest version) latches.
//!
//!   With no partially open page, the only open page holding bytes is the copies page whose
//!   erase the crate's repair began: erased first. The crate never reads an open page.
//! - **A partly written page marker** (fewer than 4 zero bits): the crate reads it as not
//!   written; the check does the same.
//!
//! Every acknowledged store is read back, with writes refused, and compared: a store whose
//! bytes are not what the next boot will read returns [`MapError::ReadBack`].
//!
//! Corruption found by any call latches read-only until the map is rebuilt (reboot): later
//! stores and erases return [`MapError::ReadOnly`] without touching the flash. Flash I/O
//! errors, a read-back mismatch and a full map are not latched by the call that sees them (the
//! old record is intact; m1-config retries), but what they leave on the flash may fail a later
//! check. One exception: a store written whose read-back fails `GUARD_TRIES` times cannot be
//! told from a stored one, so it is reported stored (m1-config D5: never "failed" over changed
//! bytes) and the map latches with [`RecordMap::storage_fault`]. Not cancellation-safe: a store
//! future must run to completion (the crate's own rule).
//! The map needs at least three pages (the page a garbage collection empties is never the
//! one being written); [`RecordMap::new`] refuses fewer.
//!
//! Every access of the map's range, the crate's and this adapter's own (the check, the repairs,
//! the read-back), goes through the read cache of [`crate::cache`], which lives for one public
//! call and drops what a write or erase touches before it is issued: the bytes seen are the
//! flash's, only fewer read calls reach it (design D7, task 9.4).
//!
//! # The crate's key cache and the collection guard (design D17)
//! Each crate store runs with the crate's key-pointer cache (`ArrayKeyPointers`, [`KEY_SLOTS`]
//! keys), so a garbage collection looks each key up once, not once per item it copies. That
//! cache lives in a crate map built for that one `store_item` call, which holds the only `&mut`
//! to the guard: nothing this adapter writes (the repairs, `outside`) can reach a live cache, an
//! error drops it, and every other crate call (the read-back, `load`) runs uncached. The crate
//! returns a cached item without comparing its key, so a store that erased (a collection, or the
//! crate's repair inside the store) is followed by the check again, `Ok` or not: every other
//! record must keep its newest item (data CRC and length) or be a suspect. If one does not (lost,
//! or an older version copied forward), the map latches with [`RecordMap::storage_fault`] set,
//! and a changed user, installer, RFID or input token record (`NEUTRALIZED_ON_REGRESSION`, owner
//! decision 2026-12-13) has its newest item neutralized like a damaged one; the store is reported stored
//! if it reads back (or its read-back keeps failing), `Corrupted` otherwise. The latch keeps the
//! settings in RAM; the next boot reads a lost record as missing and a neutralized one as
//! unreadable (both fail safe, m1-config "Unreadable or missing records fail safe"). Residual: an
//! RFID record lost altogether reads as absent, which is free access: no poison is written, since
//! the flash just failed and the map is latched. A regressed
//! system, credentials or provisioning record keeps its older value, as does one of the four above
//! whose neutralization was refused or cut before it programmed (design D17 residual).
//! A check that proves
//! corruption is `Corrupted`; one whose reads keep failing latches with the fault and leaves the
//! store's own outcome.

mod check;

use crate::cache::{CacheAdmit, Cached};

use core::ops::Range;

use config::{max_record_len, Op, OpResult, RecordBytes, RecordKey, MAX_RECORD_LEN};
use embedded_storage_async::nor_flash::{
    ErrorType, MultiwriteNorFlash, NorFlash, NorFlashError, NorFlashErrorKind, ReadNorFlash,
};
use sequential_storage::cache::key_pointers::ArrayKeyPointers;
use sequential_storage::cache::{Cache, CacheImpl, Uncached};
use sequential_storage::map::{MapConfig, MapConfigError, MapStorage};
use sequential_storage::Error;

use crate::FLASH_WORD;
use check::{erased_header, item_crc, Keys, Newest, Repair, Survey, Torn};

/// Keys the crate's key cache holds during one store (design D17): every record's key. More key
/// bytes on the flash (the check admits items of other keys) only evict entries.
pub const KEY_SLOTS: usize = RecordKey::ALL.len();

/// Bytes the frame adds around a record (module doc): the key code before, the trailer after.
const FRAME_LEN: usize = 2;
/// The largest frame: the zero bytes that pad it are fewer than a flash word (module doc).
const MAX_FRAME_LEN: usize = FRAME_LEN + FLASH_WORD - 1 + MAX_RECORD_LEN;
/// The last byte of every item this adapter writes: never 0xFF, so an item whose last byte
/// reads 0xFF was cut before its store finished (module doc).
const TRAILER: u8 = 0x00;
/// The pad byte between the key code and the body (module doc).
const PAD: u8 = 0x00;
/// The body of a poison item (module doc): no record envelope is one byte long, and this is
/// no pad byte.
const POISON: u8 = 0xA5;

/// The map's work buffer: the key byte plus the largest frame, rounded up to a flash word.
pub const DATA_BUFFER_LEN: usize = (1 + MAX_FRAME_LEN).next_multiple_of(FLASH_WORD);
/// What the newest items of all kinds take at their largest, headers included.
const fn largest_items() -> usize {
    let mut bytes = 0;
    let mut i = 0;
    while i < KEY_SLOTS {
        let data = 1 + FRAME_LEN + FLASH_WORD - 1 + max_record_len(RecordKey::ALL[i]);
        bytes += HEADER_LEN + data.next_multiple_of(FLASH_WORD);
        i += 1;
    }
    bytes
}
/// A page holds them all: it has 4,088 B for items (evolve-nvs-config D7).
const _: () = assert!(largest_items() <= 4088);
/// An image reads no longer item, of any kind, and one makes its whole map read-only: once a version
/// is published, a longer record would cost the units that go back to it every setting (module doc,
/// "Kinds of a later image").
const _: () = assert!(MAX_RECORD_LEN <= 560, "no published image reads it");

/// The code that stands for `key` in the map (its `u8` key, repeated as the first value
/// byte): two of eight bits set, so that no code's bits hold another's. A key byte that a cut
/// left partly programmed, or bit rot changed by one bit, is no other record's code (module
/// doc).
///
/// The six two-of-four-bit codes are taken (0x03, 0x05, 0x06, 0x09, 0x0A, 0x0C). The seventh
/// kind, the MQTT settings, takes 0x11, which keeps every damage rule beside them
/// (m2-mqtt-client task 0.4); any other two-of-eight code would too. The vehicle topics take 0x60,
/// the access settings and badges 0x90, and the verifier of the input token 0xC0, which shares a bit
/// with those two only (m3-http-inputs D3). Every image counts on two of eight bits for the kinds
/// that it does not know (module doc).
pub const fn map_code(key: RecordKey) -> u8 {
    match key {
        RecordKey::User => 0x03,
        RecordKey::Installer => 0x05,
        RecordKey::System => 0x06,
        RecordKey::Credentials => 0x09,
        RecordKey::Provisioning => 0x0A,
        RecordKey::Energy => 0x0C,
        RecordKey::Mqtt => 0x11,
        RecordKey::Vehicle => 0x60,
        RecordKey::Rfid => 0x90,
        RecordKey::InputToken => 0xC0,
    }
}

/// Read a framed value (module doc) written for `code`: `None` for a tombstone, an empty
/// record (unreadable) for a poison or a frame this adapter does not write.
fn unframe(code: u8, value: &[u8]) -> Option<RecordBytes> {
    let [c, padded @ .., TRAILER] = value else {
        return Some(RecordBytes::new());
    };
    if *c != code {
        return Some(RecordBytes::new());
    }
    // A body never starts with a pad byte (`store`).
    let pad = padded.iter().take_while(|&&b| b == PAD).count();
    match padded.get(pad..).unwrap_or_default() {
        [] => None,
        [POISON] => Some(RecordBytes::new()),
        record => Some(RecordBytes::from_slice(record).unwrap_or_default()),
    }
}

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
    /// Empty or longer than the kind may be ([`max_record_len`]); nothing was sent to the flash.
    BadRecord,
}

/// The records the collection guard neutralizes when a collection changed them (design D17,
/// owner decision 2026-12-13): unreadable, the user record boots Off, the installer record at
/// 0 mA with its gate closed, the access settings closed (m4-rfid D5: an older badge list, or
/// free access, must not come back), and no input token (m3-http-inputs D3: a retired one must not
/// come back). Never the others, which keep the older value under the latch
/// and its `storage_read_only` warning: unreadable credentials put the unit in "recovery
/// required", which only a physical erase clears, and an unreadable provisioning record brings
/// back the public default AP password, weaker than an older one the installer chose.
const NEUTRALIZED_ON_REGRESSION: [RecordKey; 4] = [
    RecordKey::User,
    RecordKey::Installer,
    RecordKey::Rfid,
    RecordKey::InputToken,
];

/// Checks the collection guard tries before it gives up on flash errors (design D17).
const GUARD_TRIES: u32 = 3;

/// What the collection guard found after a store that erased (design D17).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Collection {
    /// Every other record keeps its newest item, or is a suspect.
    Kept,
    /// The map is sound, but another record lost its newest item or has another one (now
    /// neutralized, when there was one).
    Changed,
    /// The check proved the map corrupted (and latched it).
    Corrupt,
    /// The check's reads failed [`GUARD_TRIES`] times: nothing is known of the other records.
    Unreadable,
}

/// The guard between the map and the flash: writes and erases go through only while
/// `writable` is set, which is only inside [`RecordMap::write`]'s store call. Under it, the
/// read cache; the adapter's own accesses use that cache directly (`inner`), past the guard.
struct Guard<F> {
    inner: Cached<F>,
    writable: bool,
    refused: bool,
    /// Erases let through since the start of the crate store in progress (design D17: a store
    /// that erased is checked again).
    erases: u8,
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
        self.erases = self.erases.saturating_add(1);
        self.inner.erase(from, to).await.map_err(GuardError::Flash)
    }
}

/// The flash outside the map's range ([`RecordMap::outside`]).
pub struct OutsideFlash<'a, F> {
    map: Range<u32>,
    flash: &'a mut F,
}

/// An error of [`OutsideFlash`].
#[derive(Debug)]
pub enum OutsideFlashError<E> {
    /// A write or erase that touches the map's range: refused, nothing reached the flash.
    InsideTheMap,
    Flash(E),
}

impl<E: NorFlashError> NorFlashError for OutsideFlashError<E> {
    fn kind(&self) -> NorFlashErrorKind {
        match self {
            OutsideFlashError::InsideTheMap => NorFlashErrorKind::Other,
            OutsideFlashError::Flash(e) => e.kind(),
        }
    }
}

impl<F: ErrorType> ErrorType for OutsideFlash<'_, F> {
    type Error = OutsideFlashError<F::Error>;
}

impl<F: NorFlash> OutsideFlash<'_, F> {
    /// `from..to` clear of the map's range (a reversed or overflowing span counts as inside).
    fn admit(&self, from: u32, to: u32) -> Result<(), OutsideFlashError<F::Error>> {
        if to >= from && (to <= self.map.start || from >= self.map.end) {
            Ok(())
        } else {
            Err(OutsideFlashError::InsideTheMap)
        }
    }
}

impl<F: NorFlash> ReadNorFlash for OutsideFlash<'_, F> {
    const READ_SIZE: usize = F::READ_SIZE;

    async fn read(&mut self, offset: u32, bytes: &mut [u8]) -> Result<(), Self::Error> {
        self.flash
            .read(offset, bytes)
            .await
            .map_err(OutsideFlashError::Flash)
    }

    fn capacity(&self) -> usize {
        self.flash.capacity()
    }
}

impl<F: NorFlash> NorFlash for OutsideFlash<'_, F> {
    const WRITE_SIZE: usize = F::WRITE_SIZE;
    const ERASE_SIZE: usize = F::ERASE_SIZE;

    async fn write(&mut self, offset: u32, bytes: &[u8]) -> Result<(), Self::Error> {
        let end = u32::try_from(bytes.len())
            .ok()
            .and_then(|len| offset.checked_add(len))
            .ok_or(OutsideFlashError::InsideTheMap)?;
        self.admit(offset, end)?;
        self.flash
            .write(offset, bytes)
            .await
            .map_err(OutsideFlashError::Flash)
    }

    async fn erase(&mut self, from: u32, to: u32) -> Result<(), Self::Error> {
        self.admit(from, to)?;
        self.flash
            .erase(from, to)
            .await
            .map_err(OutsideFlashError::Flash)
    }
}

/// The crate's map over `guard` for one call, with `cache` (design D17): the cache cannot
/// outlive the call, and nothing else can write while the crate map holds the guard.
fn crate_map<'g, F: NorFlash, C: CacheImpl<u8>>(
    guard: &'g mut Guard<F>,
    range: &Range<u32>,
    cache: C,
) -> MapStorage<u8, &'g mut Guard<F>, C> {
    // `RecordMap::new` checked this range with the same flash geometry: no panic here.
    MapStorage::new(guard, MapConfig::new(range.clone()), cache)
}

/// The records of one `nvs` partition. One instance per partition, owned by one task.
pub struct RecordMap<F: NorFlash> {
    guard: Guard<F>,
    range: Range<u32>,
    buf: [u8; DATA_BUFFER_LEN],
    /// The framed value of the store in progress.
    frame: [u8; MAX_FRAME_LEN],
    read_only: bool,
    storage_fault: bool,
    /// The kinds that keep an item (module doc): [`config::ROLLBACK_KINDS`] until
    /// [`RecordMap::keep_every_kind`].
    kept: Keys,
    /// The kinds of the older image to emulate ([`RecordMap::as_older_image`]).
    #[cfg(feature = "test-util")]
    known: Keys,
    /// The last check found an item that names the RFID record exactly.
    rfid_named: bool,
    /// The record a damaged item's CRC vouches for, until its poison is written (module doc).
    vouched: Keys,
    #[cfg(feature = "key-cache-switch")]
    key_cache: bool,
    #[cfg(feature = "key-cache-switch")]
    collection_checks: u32,
}

impl<F: MultiwriteNorFlash> RecordMap<F> {
    /// A map over `range` (flash addresses, whole sectors, at least three). Reads nothing.
    pub fn new(flash: F, range: Range<u32>) -> Result<Self, MapConfigError> {
        // The page a garbage collection empties is never the one being written (module doc).
        if range.end.saturating_sub(range.start) < 3 * F::ERASE_SIZE as u32 {
            return Err(MapConfigError::RangeTooSmall);
        }
        MapConfig::<Guard<F>>::try_new(range.clone())?;
        let guard = Guard {
            inner: Cached::new(flash),
            writable: false,
            refused: false,
            erases: 0,
        };
        Ok(RecordMap {
            guard,
            range,
            buf: [0; DATA_BUFFER_LEN],
            frame: [0; MAX_FRAME_LEN],
            read_only: false,
            storage_fault: false,
            kept: Keys::of(config::ROLLBACK_KINDS),
            #[cfg(feature = "test-util")]
            known: Keys::all(),
            rfid_named: false,
            vouched: Keys::NONE,
            #[cfg(feature = "key-cache-switch")]
            key_cache: true,
            #[cfg(feature = "key-cache-switch")]
            collection_checks: 0,
        })
    }

    /// The flash for the partitions the map does not own (`otadata`, design D9): reads anywhere,
    /// writes and erases only outside the map's own range. Unlike the test-only
    /// `RecordMap::flash`, a wrong offset cannot reach the map's sectors through it.
    pub fn outside(&mut self) -> OutsideFlash<'_, F> {
        OutsideFlash {
            map: self.range.clone(),
            // Past the cache: it holds only the map's range, which this flash never writes,
            // and is empty between map calls.
            flash: &mut self.guard.inner.inner,
        }
    }

    /// True once corruption was seen or [`RecordMap::set_read_only`] was called.
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// True once a garbage collection lost or changed another record (the collection guard,
    /// design D17); the map is then read-only too.
    pub fn storage_fault(&self) -> bool {
        self.storage_fault
    }

    /// Run the crate's stores with its key cache (`on`, the default) or uncached: the
    /// differential tests of design D17 (feature `key-cache-switch`, tests only).
    #[cfg(feature = "key-cache-switch")]
    pub fn set_key_cache(&mut self, on: bool) {
        self.key_cache = on;
    }

    /// How many times the collection guard ran (feature `key-cache-switch`, tests only).
    #[cfg(feature = "key-cache-switch")]
    pub fn collection_checks(&self) -> u32 {
        self.collection_checks
    }

    /// The running image is marked valid (or nothing can roll it back): every record kind keeps
    /// an item from the next store on (module doc; m2-mqtt-client D7). Never undone: a map is
    /// built at boot, before any mark.
    pub fn keep_every_kind(&mut self) {
        self.kept = Keys::all();
    }

    /// Read and write as an image that knows `kinds` only (its check, its tombstones): the
    /// rollback target of an image that added a kind (m2-mqtt-client task 2.8). Tests only
    /// (feature `test-util`).
    #[cfg(feature = "test-util")]
    pub fn as_older_image(&mut self, kinds: &[RecordKey]) {
        (self.known, self.kept) = (Keys::of(kinds), Keys::of(kinds));
    }

    /// The kinds the check reads: every kind of this image.
    fn known(&self) -> Keys {
        #[cfg(feature = "test-util")]
        return self.known;
        #[cfg(not(feature = "test-util"))]
        Keys::all()
    }

    /// Refuse every later store and erase (boot read-only mode, design D7).
    pub fn set_read_only(&mut self) {
        self.read_only = true;
    }

    /// The flash underneath, **bypassing the guard and the latch**: tests only (feature
    /// `test-util`), e.g. to damage a map or cut the power.
    #[cfg(feature = "test-util")]
    pub fn flash(&mut self) -> &mut F {
        &mut self.guard.inner.inner
    }

    /// Let the read cache take heap only while `admit` says so (default [`crate::always`]; the
    /// firmware keeps its free-heap floor). The cache holds memory only during a map call.
    pub fn set_cache_admit(&mut self, admit: CacheAdmit) {
        self.guard.inner.set_admit(admit);
    }

    /// Make the map yield once to the executor when it has run `budget_us` since its last await,
    /// by `now_us` (0, the default: never; an executor that polls once, like `RamFlash` callers,
    /// needs 0). The firmware yields so a collecting store does not hold its core's other tasks
    /// (design D7; `cache` module doc).
    pub fn set_cache_yield(&mut self, budget_us: u32, now_us: crate::CacheClock) {
        self.guard.inner.set_yield(budget_us, now_us);
    }

    /// Report each read call and yield of the map to `probe` (feature `probe`, test images).
    #[cfg(feature = "probe")]
    pub fn set_cache_probe(&mut self, probe: crate::CacheProbe) {
        self.guard.inner.set_probe(probe);
    }

    /// Start or end a map call: free the read cache (it never outlives a call, `cache` doc).
    fn clear_cache(&mut self) {
        self.guard.inner.clear();
    }

    /// The boot read (design D2, D7): every record present, in [`RecordKey::ALL`] order, to
    /// `found`; an empty record is unreadable (damaged after it was written, module doc). On any
    /// error the map turns read-only and the error is returned; the caller then treats every
    /// record as unreadable ("a map that does not open reads as corrupted"). Writes only to
    /// finish an interrupted erase (module doc), never when read-only.
    pub async fn load(
        &mut self,
        mut found: impl FnMut(RecordKey, RecordBytes),
    ) -> Result<(), MapError<F::Error>> {
        self.clear_cache();
        let res = self.read_all(&mut found).await;
        self.clear_cache();
        if res.is_err() {
            self.read_only = true;
        }
        res
    }

    async fn read_all(
        &mut self,
        found: &mut impl FnMut(RecordKey, RecordBytes),
    ) -> Result<(), MapError<F::Error>> {
        let survey = self.settle(false, None).await?;
        // A store whose trailer's write was cut reads as written (module doc); the crate,
        // until the next store finishes it, reads the previous version.
        let mut unfinished = match survey.torn {
            Some(Torn::Unfinished { at, length }) => self.unfinished_record(at, length).await?,
            _ => None,
        };
        for key in self.known().iter() {
            let record = match unfinished.take_if(|(k, _)| *k == key) {
                _ if survey.suspects.contains(key) => Some(RecordBytes::new()),
                Some((_, record)) => record,
                None => self.fetch(key).await?,
            };
            if let Some(bytes) = record {
                found(key, bytes);
            }
        }
        Ok(())
    }

    /// Replace `key`'s record with `bytes` (one map item).
    pub async fn store(&mut self, key: RecordKey, bytes: &[u8]) -> Result<(), MapError<F::Error>> {
        // Neither a tombstone nor a poison, and no pad byte first (module doc). A record
        // envelope starts with its key, never 0.
        if matches!(bytes, [] | [POISON] | [PAD, ..]) || bytes.len() > max_record_len(key) {
            return Err(MapError::BadRecord);
        }
        self.write(key, bytes).await
    }

    /// Erase `key`'s record (stores the empty tombstone).
    pub async fn erase(&mut self, key: RecordKey) -> Result<(), MapError<F::Error>> {
        self.write(key, &[]).await
    }

    /// Run one `ConfigManager` operation (m1-config D1): the result for `done`, and the error for the
    /// log.
    pub async fn perform(&mut self, op: &Op) -> (OpResult, Option<MapError<F::Error>>) {
        let was_read_only = self.read_only;
        let res = match op {
            Op::Write { key, bytes } => self.store(*key, bytes).await,
            Op::Erase { key } => self.erase(*key).await,
        };
        let result = OpResult {
            ok: res.is_ok(),
            turned_read_only: self.read_only && !was_read_only,
        };
        (result, res.err())
    }

    async fn write(&mut self, key: RecordKey, value: &[u8]) -> Result<(), MapError<F::Error>> {
        self.clear_cache();
        let res = self.write_records(key, value).await.map(|_| ());
        self.clear_cache();
        res
    }

    /// The stores of [`RecordMap::write`]; `Ok`: each record's newest item after them, as the
    /// collection guard's reference followed them (design D17).
    async fn write_records(
        &mut self,
        key: RecordKey,
        value: &[u8],
    ) -> Result<Newest, MapError<F::Error>> {
        if self.read_only {
            return Err(MapError::ReadOnly);
        }
        // An erase of a kind that is not kept and has no intact item writes nothing (module
        // doc), not even the repairs: the next store makes them.
        if value.is_empty() && !self.kept.contains(key) {
            let survey = self.check(None).await?;
            let damaged_rfid = key == RecordKey::Rfid && self.rfid_named;
            if !survey.present.contains(key) && !damaged_rfid {
                return Ok(Newest::default());
            }
        }
        // Exact before every `put`: the check's, then each `put` records its own item.
        let mut newest = Newest::default();
        let survey = self.settle(true, Some(&mut newest)).await?;
        // The kinds that may get an item now: kept, already holding one, or being stored.
        let mut writable = self.kept.union(survey.present).with(key);
        // Also the RFID record that damage names exactly (module doc): never through the broad
        // rules, which would give a unit that never had badges a poisoned record.
        if self.rfid_named {
            writable = writable.with(RecordKey::Rfid);
        }
        // `key` included: its own store would not clear it (module doc).
        for suspect in survey.suspects.iter().filter(|k| writable.contains(*k)) {
            self.put(suspect, &[POISON], &mut newest).await?;
        }
        // Every kept record keeps an item, so a page none of them needs is known (module doc).
        // A suspect has its poison now.
        let missing = self.kept.minus(survey.present).minus(survey.suspects);
        for missing in missing.iter() {
            if missing != key {
                self.put(missing, &[], &mut newest).await?;
            }
        }
        self.put(key, value, &mut newest).await?;
        Ok(newest)
    }

    /// Check the map and do what loses nothing first (module doc): finish an interrupted
    /// erase, and before a store (`storing`) neutralize a torn item. Every such write is
    /// checked again after. `table`: as [`RecordMap::check`] fills it, for the survey returned.
    async fn settle(
        &mut self,
        storing: bool,
        mut table: Option<&mut Newest>,
    ) -> Result<Survey, MapError<F::Error>> {
        let mut survey = self.check(table.as_deref_mut()).await?;
        if let Repair::Erase(page) = survey.repair {
            if self.read_only {
                return Err(MapError::ReadOnly);
            }
            let end = page + F::ERASE_SIZE as u32;
            let inner = &mut self.guard.inner;
            inner.erase(page, end).await.map_err(MapError::Flash)?;
            survey = self.check(table.as_deref_mut()).await?;
            if matches!(survey.repair, Repair::Erase(_)) {
                return Err(MapError::ReadBack);
            }
        }
        if let (true, Some(torn)) = (storing, survey.torn) {
            self.neutralize(torn).await?;
            survey = self.check(table).await?;
            if survey.torn.is_some() {
                return Err(MapError::ReadBack);
            }
        }
        Ok(survey)
    }

    /// One crate store of `body` framed (module doc), checked by the collection guard if it
    /// erased, then read back; `newest` (the guard's reference) then holds its item.
    async fn put(
        &mut self,
        key: RecordKey,
        body: &[u8],
        newest: &mut Newest,
    ) -> Result<(), MapError<F::Error>> {
        // Latched by an earlier `put` of this write (its guard, or a read-back refused for good).
        if self.read_only {
            return Err(MapError::Corrupted);
        }
        let code = map_code(key);
        // The item's data (the crate's key byte, then the frame) ends one byte past a word, so
        // the crate writes the trailer alone, after the rest (module doc).
        let len = (FRAME_LEN + body.len()).next_multiple_of(word::<F>());
        let Some([first, padded @ .., last]) = self.frame.get_mut(..len) else {
            return Err(MapError::BadRecord);
        };
        (*first, *last) = (code, TRAILER);
        let pad = padded.len() - body.len();
        let (zeros, record) = padded.split_at_mut(pad);
        zeros.fill(PAD);
        for (slot, byte) in record.iter_mut().zip(body) {
            *slot = *byte;
        }
        (self.guard.writable, self.guard.erases) = (true, 0);
        let res = self.store_item(code, len).await;
        self.guard.writable = false;
        let erased = core::mem::take(&mut self.guard.erases) > 0;
        let stored = self.outcome(res);
        // `newest` is still the reference: it takes this item only once read back.
        let verdict = if erased {
            self.collection_guard(key, newest).await
        } else {
            Collection::Kept
        };
        // The m1-config D5 backend contract: "failed" only while the old record is intact; a
        // store that was written but cannot be read back is reported stored, and latched.
        match verdict {
            Collection::Kept => {}
            // That map does not open at the next boot: nothing it holds can be acknowledged.
            Collection::Corrupt => return self.fault(Err(MapError::Corrupted)),
            // Nothing is known of the other records; the store's own outcome stands.
            Collection::Unreadable => return self.fault(stored),
            // What was stored stays true for RAM and for the next boot.
            Collection::Changed => {
                let back = match stored {
                    Ok(()) => self.reads_back(code, len).await,
                    Err(_) => Ok(false),
                };
                return self.fault(match back {
                    Ok(true) | Err(MapError::Flash(_)) => Ok(()),
                    _ => Err(MapError::Corrupted),
                });
            }
        }
        stored?;
        // Acknowledge only what the next boot will read.
        match self.reads_back(code, len).await {
            Ok(true) => {}
            Ok(false) => return Err(MapError::ReadBack),
            Err(MapError::Flash(_)) => return self.fault(Ok(())),
            Err(e) => return Err(e),
        }
        let value = self.frame.get(..len).unwrap_or_default();
        let crc = item_crc(&[code], value);
        newest.set(key, crc, (1 + len) as u16, 0);
        self.vouched = self.vouched.minus(Keys::of(&[key]));
        Ok(())
    }

    /// The crate's store of the framed value `frame[..len]` under `code`, with its key cache
    /// (design D17).
    async fn store_item(
        &mut self,
        code: u8,
        len: usize,
    ) -> Result<(), Error<GuardError<F::Error>>> {
        let value = self.frame.get(..len).unwrap_or_default();
        #[cfg(feature = "key-cache-switch")]
        if !self.key_cache {
            let mut map = crate_map(&mut self.guard, &self.range, Cache::new_uncached());
            return map.store_item(&mut self.buf, &code, &value).await;
        }
        let cache = Cache::new(Uncached, Uncached, ArrayKeyPointers::<u8, KEY_SLOTS>::new());
        let mut map = crate_map(&mut self.guard, &self.range, cache);
        map.store_item(&mut self.buf, &code, &value).await
    }

    /// Latch the map with the storage fault (design D17), then `res`.
    fn fault(&mut self, res: Result<(), MapError<F::Error>>) -> Result<(), MapError<F::Error>> {
        (self.read_only, self.storage_fault) = (true, true);
        res
    }

    /// Whether the newest item of `code` is `frame[..len]`, read uncached, with writes refused.
    /// Only reads, so a flash error is tried again, [`GUARD_TRIES`] reads in all (a refused read,
    /// design D7).
    async fn reads_back(&mut self, code: u8, len: usize) -> Result<bool, MapError<F::Error>> {
        let mut res = Ok(false);
        for _ in 0..GUARD_TRIES {
            let value = self.frame.get(..len).unwrap_or_default();
            let mut map = crate_map(&mut self.guard, &self.range, Cache::new_uncached());
            let back = map.fetch_item::<&[u8]>(&mut self.buf, &code).await;
            let same = back.map(|back| back == Some(value));
            res = self.outcome(same);
            if !matches!(res, Err(MapError::Flash(_))) {
                break;
            }
        }
        res
    }

    /// The collection guard (design D17): after a store of `key` that erased, the check again,
    /// and every other record keeps its newest item of `reference` or is a suspect of it. The
    /// check only reads, so a flash error is tried again, [`GUARD_TRIES`] times in all: a refused
    /// read (the firmware's `ParkedFlash`, design D7) must not latch, and the guard cannot be
    /// left for later (its reference lives only in this write).
    async fn collection_guard(&mut self, key: RecordKey, reference: &Newest) -> Collection {
        #[cfg(feature = "key-cache-switch")]
        {
            self.collection_checks += 1;
        }
        let mut after = Newest::default();
        for _ in 0..GUARD_TRIES {
            match self.check(Some(&mut after)).await {
                Ok(survey) => {
                    let changed = reference.changed_in(&after, survey.suspects, key);
                    if changed == Keys::NONE {
                        return Collection::Kept;
                    }
                    self.neutralize_changed(changed, &after).await;
                    return Collection::Changed;
                }
                Err(MapError::Flash(_)) => {}
                // Corruption, latched by the check.
                Err(_) => return Collection::Corrupt,
            }
        }
        Collection::Unreadable
    }

    /// Make the newest item of each `changed` record of [`NEUTRALIZED_ON_REGRESSION`] (never
    /// the one just stored) an erased item, one CRC word as for a damaged item (module doc):
    /// the next boot reads that record as unreadable, its fail-safe, never as the older value
    /// a collection brought back (design D17). A record lost has no item: it reads as missing.
    /// Each write is tried [`GUARD_TRIES`] times (a refused write, design D7); one that still
    /// fails leaves that item as it is (residual).
    async fn neutralize_changed(&mut self, changed: Keys, after: &Newest) {
        let allowed = changed
            .iter()
            .filter(|k| NEUTRALIZED_ON_REGRESSION.contains(k));
        for key in allowed {
            let Some(item) = after.item(key) else {
                continue;
            };
            for _ in 0..GUARD_TRIES {
                if self.neutralize(item).await.is_ok() {
                    break;
                }
            }
        }
    }

    /// The record of the newest intact item of `key` ([`unframe`]), `None` if absent: what the
    /// crate reads, without the suspects of [`RecordMap::load`]. Never writes.
    async fn fetch(&mut self, key: RecordKey) -> Result<Option<RecordBytes>, MapError<F::Error>> {
        let code = map_code(key);
        let mut map = crate_map(&mut self.guard, &self.range, Cache::new_uncached());
        let res = map.fetch_item::<&[u8]>(&mut self.buf, &code).await;
        let record = res.map(|value| value.and_then(|v| unframe(code, v)));
        self.outcome(record)
    }

    /// Turn `torn` into an erased item, or finish an unfinished trailer (module doc). Writes
    /// the flash directly; the caller checked that the map is writable and checks the result.
    async fn neutralize(&mut self, torn: Torn) -> Result<(), MapError<F::Error>> {
        let word = word::<F>();
        let header_len = HEADER_LEN.next_multiple_of(word);
        let (at, length, len) = match torn {
            // The trailer's word as the crate writes it, the trailer and its zero padding:
            // programming only clears bits.
            Torn::Unfinished { at, length } => {
                let trailer = at + header_len as u32 + u32::from(length) - 1;
                let zeros = [0u8; MAX_WORD];
                let bytes = zeros.get(..word).ok_or(MapError::Corrupted)?;
                let inner = &mut self.guard.inner;
                return inner.write(trailer, bytes).await.map_err(MapError::Flash);
            }
            // Only the words that hold the CRC: the rest of the header is already this.
            Torn::Data { at, length } => (at, length, CRC_LEN.next_multiple_of(word)),
            Torn::Header { at, data_end } => {
                let mut buf = [0u8; MAX_WORD];
                let now = buf.get_mut(..header_len).ok_or(MapError::Corrupted)?;
                read(&mut self.guard.inner, at, now).await?;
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
        self.guard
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
        let repair_refused = core::mem::take(&mut self.guard.refused);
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

/// Whether `sector` (one whole page, as read) is a page of the map: its start marker is
/// written (at least 4 zero bits in its first flash word, as sequential-storage 8.0.2 reads
/// it). For the boot format rule ([`crate::BootScan`]).
pub(crate) fn holds_map_data(sector: &[u8]) -> bool {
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

#[cfg(test)]
mod size_tests {
    /// m3-http-inputs D3: the newest item of every kind at its largest, headers included.
    #[test]
    fn the_largest_items_take_3360_bytes() {
        assert_eq!(super::largest_items(), 3_360);
    }
}
