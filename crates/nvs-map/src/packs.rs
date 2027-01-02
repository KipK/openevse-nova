//! The language packs in the data partition (change `m6-language-packs`, design
//! D2, D7; spec `language-packs`).
//!
//! Places of seven sectors, 4 to 12 of them, as many as the partition has room for: four in sectors 2
//! to 29, the others from sector 32, after the broker's certificate. The pack is at the start of its
//! place, and the last 64 B of the place describe it: the mark (Nova's and the number of the format), the code, the source, the
//! length (`u16` LE), the CRC-32 of the pack, the version of the image that stored it (48 B,
//! padded with zeros), and the CRC-32 of the 60 bytes before. A place without a description that
//! holds, or whose pack is not the one described, is free.
//!
//! A pack is written into a free place: its last sector is erased first, and its description is
//! written once the whole pack was read back. So a cut at any point leaves the former pack or the
//! new one.
//!
//! At most [`Packs::capacity`] packs are listed, one less than the places. The spare one may hold a
//! description: of an addition left after it, or of a pack whose description could not be read at a start. It counts as free
//! and is dropped by the next addition.
//!
//! [`Packs`] is the list, and [`Packs::perform`] the one way to the flash: **one [`PackOp`] is one
//! flash call**, which never leaves its place and never changes a pack that is listed. The list
//! belongs to whoever owns the flash; an [`Addition`] belongs to its request and gives the calls in
//! turn.

use alloc::vec::Vec;
use core::ops::Range;

use config::{crc32, crc32_update};
use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};
use evse_core::language::{PackCode, PACKS_KEPT_MAX, PACK_MAX_BYTES};

use crate::{CERTIFICATE_SECTOR, FLASH_SECTOR, FLASH_WORD};

/// The first sector of the packs, counted from 0 in the data partition.
const FIRST_SECTOR: u32 = 2;
/// The places before the certificate, which every usable partition has.
pub(crate) const PACK_PLACES_MIN: u8 = 4;
/// One for each language, and a spare one.
pub const PACK_PLACES_MAX: u8 = PACKS_KEPT_MAX as u8 + 1;
/// The first sector of the further places: the one between is the last of the smallest partition.
const FURTHER_SECTOR: u32 = CERTIFICATE_SECTOR + 2;
const PLACE_SECTORS: u8 = 7;
const PLACE_BYTES: u32 = PLACE_SECTORS as u32 * FLASH_SECTOR as u32;
const DESCRIPTION: usize = 64;
const DESCRIPTION_AT: u32 = PLACE_BYTES - DESCRIPTION as u32;
const _: () = assert!(DESCRIPTION_AT == PACK_MAX_BYTES);
const _: () =
    assert!(FIRST_SECTOR + PACK_PLACES_MIN as u32 * PLACE_SECTORS as u32 == CERTIFICATE_SECTOR);
/// The sector of the description: erased first, and alone by a removal.
const LAST_SECTOR: u8 = PLACE_SECTORS - 1;
const MARK: [u8; 4] = *b"NvL\x01";
const VERSION_MAX: usize = 48;
/// The most one call writes, and reads.
pub const PACK_WRITE: usize = 1024;
pub const PACK_READ: usize = 2048;

/// The places, from [`find_pack_area`](crate::find_pack_area) only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackArea {
    /// The flash address of the first sector of the packs.
    pub(crate) start: u32,
    /// [`PACK_PLACES_MIN`] to [`PACK_PLACES_MAX`].
    pub(crate) places: u8,
}

impl PackArea {
    /// The first sector of a place in the data partition.
    const fn sector(place: u8) -> u32 {
        let (first, nth) = match place.checked_sub(PACK_PLACES_MIN) {
            None => (FIRST_SECTOR, place),
            Some(nth) => (FURTHER_SECTOR, nth),
        };
        first + nth as u32 * PLACE_SECTORS as u32
    }

    /// From the first sector of `places` places to the one after the last.
    pub(crate) fn sectors(places: u8) -> Range<u32> {
        let last = Self::sector(places.saturating_sub(1));
        FIRST_SECTOR..last + u32::from(PLACE_SECTORS)
    }

    /// The flash address of `len` bytes at `at` of `place`, if they lie whole inside it: asked
    /// before every flash call.
    fn address(&self, place: u8, at: u32, len: usize) -> Option<u32> {
        let end = u32::try_from(len)
            .ok()
            .and_then(|len| at.checked_add(len))?;
        (place < self.places && end <= PLACE_BYTES)
            .then(|| self.start + (Self::sector(place) - FIRST_SECTOR) * FLASH_SECTOR as u32 + at)
    }
}

/// Where a pack comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackSource {
    Site = 1,
    Installer = 2,
}

/// What a description says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pack {
    pub code: PackCode,
    pub source: PackSource,
    /// Of the pack, in bytes.
    pub len: u32,
    pub crc: u32,
    version: [u8; VERSION_MAX],
}

impl Pack {
    /// `info.build` of the image that stored it.
    pub fn version(&self) -> &str {
        let end = self.version.iter().position(|&b| b == 0);
        let bytes = &self.version[..end.unwrap_or(VERSION_MAX)];
        core::str::from_utf8(bytes).unwrap_or_default()
    }

    /// A `build` too long is cut, as `info` cuts it.
    fn padded(build: &str) -> [u8; VERSION_MAX] {
        let mut version = [0; VERSION_MAX];
        let len = build.len().min(VERSION_MAX);
        version[..len].copy_from_slice(&build.as_bytes()[..len]);
        version
    }

    fn encode(&self) -> [u8; DESCRIPTION] {
        let mut bytes = [0; DESCRIPTION];
        bytes[..4].copy_from_slice(&MARK);
        bytes[4] = self.code.number();
        bytes[5] = self.source as u8;
        // At most `PACK_MAX_BYTES`, which fits.
        bytes[6..8].copy_from_slice(&(self.len as u16).to_le_bytes());
        bytes[8..12].copy_from_slice(&self.crc.to_le_bytes());
        bytes[12..60].copy_from_slice(&self.version);
        let own = crc32(&bytes[..60]);
        bytes[60..].copy_from_slice(&own.to_le_bytes());
        bytes
    }

    /// Total: any bytes give a verdict. A source or a code that this image does not know: none.
    fn decode(bytes: &[u8]) -> Option<Pack> {
        let bytes: &[u8; DESCRIPTION] = bytes.try_into().ok()?;
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        if bytes[..4] != MARK || word(60) != crc32(&bytes[..60]) {
            return None;
        }
        // An installer's pack reads as free until its factory reset removes it (D10, task 10.1).
        if bytes[5] != PackSource::Site as u8 {
            return None;
        }
        let len = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let mut version = [0; VERSION_MAX];
        version.copy_from_slice(&bytes[12..60]);
        (1..=PACK_MAX_BYTES).contains(&len).then_some(Pack {
            code: PackCode::from_number(bytes[4])?,
            source: PackSource::Site,
            len,
            crc: word(8),
            version,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Free,
    Kept {
        pack: Pack,
        serial: u32,
    },
    /// Free, but the flash may still describe a pack of this language: a removal erases it too.
    Stale(PackCode),
}

/// A place whose drop failed this often since the start is not erased again before the next one: a
/// removal may be asked for in a loop, and each erase stops the other core.
const DROP_FAILURES: u8 = 2;

/// Places of the area, at most all of them, in the order in which to [`PackOp::Drop`] them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Places {
    list: [u8; PACK_PLACES_MAX as usize],
    len: u8,
    next: u8,
}

impl Places {
    fn push(&mut self, place: u8) {
        if let Some(slot) = self.list.get_mut(usize::from(self.len)) {
            *slot = place;
            self.len += 1;
        }
    }

    fn get(&self, at: u8) -> Option<u8> {
        (at < self.len).then(|| self.list[usize::from(at)])
    }
}

impl Iterator for Places {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let place = self.get(self.next)?;
        self.next += 1;
        Some(place)
    }
}

/// A listed pack as one reader knows it: no longer good once its place changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackRef {
    place: u8,
    serial: u32,
}

/// One flash call. A block is the buffer of the request: it goes with the call and comes back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackOp {
    /// Erases the sector of the description: the place is no longer listed, whatever comes of it.
    Drop { place: u8 },
    /// Erases a sector of a place that is not listed, but the last one.
    Erase { place: u8, sector: u8 },
    /// Writes `block[from..from + len]` at `at` of a place that is not listed.
    Write {
        place: u8,
        at: u32,
        block: Vec<u8>,
        from: usize,
        len: usize,
    },
    /// Reads what was written back into the front of `block`.
    ReadBack {
        place: u8,
        at: u32,
        block: Vec<u8>,
        len: usize,
    },
    /// Writes the description.
    Describe { place: u8, pack: Pack },
    /// Reads the description back, and lists the pack if it is the one written.
    List { place: u8, pack: Pack },
    /// Reads `len` bytes of a listed pack into the front of `block`, for a browser. Refused once
    /// the place holds something else: the connection is then cut.
    Read {
        pack: PackRef,
        at: u32,
        block: Vec<u8>,
        len: usize,
    },
}

/// The list of the packs. It is on the heap, as long as the area has places.
#[derive(Clone, Debug)]
pub struct Packs {
    area: PackArea,
    /// One per place of `area`.
    places: Vec<Place>,
    /// The drops that failed, per place.
    failed: [u8; PACK_PLACES_MAX as usize],
    /// The last place written: the next one is taken after it, in turn.
    last: u8,
    serial: u32,
}

impl Packs {
    /// `None` without memory for the list.
    fn empty(area: PackArea) -> Option<Packs> {
        let count = usize::from(area.places);
        let mut places = Vec::new();
        places.try_reserve_exact(count).ok()?;
        places.resize(count, Place::Free);
        Some(Packs {
            area,
            places,
            failed: [0; PACK_PLACES_MAX as usize],
            last: area.places.saturating_sub(1),
            serial: 0,
        })
    }

    /// How many languages can be kept: one place stays spare, for the pack that replaces another one.
    pub fn capacity(&self) -> usize {
        self.places.len().saturating_sub(1)
    }

    /// Becomes `other`, the same list later: nothing is allocated.
    pub fn follow(&mut self, other: &Packs) {
        self.places.clone_from(&other.places);
        (self.area, self.failed) = (other.area, other.failed);
        (self.last, self.serial) = (other.last, other.serial);
    }

    /// The listed packs, in the order of their places.
    pub fn kept(&self) -> impl Iterator<Item = (PackRef, &Pack)> {
        (0..)
            .zip(&self.places)
            .filter_map(|(place, held)| match held {
                Place::Kept { pack, serial } => Some((
                    PackRef {
                        place,
                        serial: *serial,
                    },
                    pack,
                )),
                _ => None,
            })
    }

    pub fn find(&self, code: PackCode) -> Option<(PackRef, Pack)> {
        self.kept()
            .find(|(_, pack)| pack.code == code)
            .map(|(at, pack)| (at, *pack))
    }

    /// The addition of a pack of `len` bytes, stored by the image of `version`: `None` when the
    /// length is none of a pack, or [`capacity`](Self::capacity) other languages are kept. Nothing is written
    /// before its first call.
    pub fn addition(
        &self,
        code: PackCode,
        version: &str,
        source: PackSource,
        len: u32,
    ) -> Option<Addition> {
        let full = self.find(code).is_none() && self.kept().count() >= self.capacity();
        if full || !(1..=PACK_MAX_BYTES).contains(&len) {
            return None;
        }
        let places = self.area.places;
        let place = (1..=places)
            .map(|i| (self.last + i) % places)
            .filter(|&place| !self.listed(place))
            // The first of them, or else the first that is given up, which fails at its drop.
            .min_by_key(|&place| self.given_up(place))?;
        // The place taken is erased first: it needs no second drop.
        let mut former = Places::default();
        for other in self.holding(code).filter(|&other| other != place) {
            former.push(other);
        }
        let mut others = Places::default();
        for (other, held) in (0..).zip(&self.places) {
            if other != place && matches!(held, Place::Stale(stale) if *stale != code) {
                others.push(other);
            }
        }
        Some(Addition {
            place,
            others,
            pack: Pack {
                code,
                source,
                len,
                crc: 0,
                version: Pack::padded(version),
            },
            former,
            written: 0,
            step: Step::Clear(0),
        })
    }

    /// The places to [`PackOp::Drop`], one by one, to remove a language: none when it is not kept.
    /// The listed one comes last, and the caller **stops at the first drop that fails**: so a cut or
    /// a failure between two never brings an older pack back.
    pub fn removal(&self, code: PackCode) -> Places {
        self.holding(code)
    }

    /// The places whose flash may describe a pack of `code`, the listed one last.
    fn holding(&self, code: PackCode) -> Places {
        let mut places = Places::default();
        for (place, held) in (0..).zip(&self.places) {
            if *held == Place::Stale(code) {
                places.push(place);
            }
        }
        if let Some((at, _)) = self.find(code) {
            places.push(at.place);
        }
        places
    }

    fn listed(&self, place: u8) -> bool {
        matches!(
            self.places.get(usize::from(place)),
            Some(Place::Kept { .. })
        )
    }

    /// Its drop failed [`DROP_FAILURES`] times.
    fn given_up(&self, place: u8) -> bool {
        self.failed
            .get(usize::from(place))
            .is_some_and(|&failed| failed >= DROP_FAILURES)
    }

    /// One flash call at most, and whether it did what was asked. `false` without any call for a
    /// request that leaves its place, changes a listed one, reads a pack that is gone, or drops a place
    /// that is given up.
    pub async fn perform<F: NorFlash>(&mut self, flash: &mut F, op: &mut PackOp) -> bool {
        match op {
            PackOp::Drop { place } => {
                let place = *place;
                let Some(held) = self.places.get_mut(usize::from(place)) else {
                    return false;
                };
                // Before the call: a cut erase may leave nothing readable.
                if let Place::Kept { pack, .. } = held {
                    *held = Place::Stale(pack.code);
                }
                if self.given_up(place) {
                    return false;
                }
                let erased = self.erase(flash, place, LAST_SECTOR).await;
                if erased {
                    self.places[usize::from(place)] = Place::Free;
                } else {
                    self.failed[usize::from(place)] += 1;
                    // A worn sector does not take every later addition.
                    self.last = place;
                }
                erased
            }
            PackOp::Erase { place, sector } => {
                if self.listed(*place) || *sector >= LAST_SECTOR {
                    return false;
                }
                let erased = self.erase(flash, *place, *sector).await;
                self.last = *place;
                erased
            }
            PackOp::Write {
                place,
                at,
                block,
                from,
                len,
            } => {
                let bytes = from.checked_add(*len).and_then(|end| block.get(*from..end));
                let data = *len <= PACK_WRITE
                    && at
                        .checked_add(*len as u32)
                        .is_some_and(|end| end <= DESCRIPTION_AT);
                let Some(bytes) = bytes.filter(|_| data && !self.listed(*place)) else {
                    return false;
                };
                let written = self.write(flash, *place, *at, bytes).await;
                self.last = *place;
                written
            }
            PackOp::ReadBack {
                place,
                at,
                block,
                len,
            } => !self.listed(*place) && self.read(flash, *place, *at, block, *len).await,
            PackOp::Describe { place, pack } => {
                let listed = self.listed(*place);
                let Some(held) = self.places.get_mut(usize::from(*place)) else {
                    return false;
                };
                if listed {
                    return false;
                }
                // The flash may describe it from this call on, whatever the calls say: a removal
                // erases it.
                *held = Place::Stale(pack.code);
                self.write(flash, *place, DESCRIPTION_AT, &pack.encode())
                    .await
            }
            PackOp::List { place, pack } => {
                let mut back = [0; DESCRIPTION];
                let at = self.area.address(*place, DESCRIPTION_AT, DESCRIPTION);
                let Some(at) = at.filter(|_| !self.listed(*place)) else {
                    return false;
                };
                if flash.read(at, &mut back).await.is_err() || back != pack.encode() {
                    return false;
                }
                for held in &mut self.places {
                    if matches!(held, Place::Kept { pack: other, .. } if other.code == pack.code) {
                        *held = Place::Stale(pack.code);
                    }
                }
                self.serial = self.serial.wrapping_add(1);
                self.places[usize::from(*place)] = Place::Kept {
                    pack: *pack,
                    serial: self.serial,
                };
                true
            }
            PackOp::Read {
                pack,
                at,
                block,
                len,
            } => {
                let held = self.places.get(usize::from(pack.place));
                let within = match held {
                    Some(Place::Kept { pack: kept, serial }) if *serial == pack.serial => at
                        .checked_add(*len as u32)
                        .is_some_and(|end| end <= kept.len),
                    _ => false,
                };
                within && self.read(flash, pack.place, *at, block, *len).await
            }
        }
    }

    async fn erase<F: NorFlash>(&self, flash: &mut F, place: u8, sector: u8) -> bool {
        let at = u32::from(sector) * FLASH_SECTOR as u32;
        match self.area.address(place, at, FLASH_SECTOR) {
            Some(at) => flash.erase(at, at + FLASH_SECTOR as u32).await.is_ok(),
            None => false,
        }
    }

    /// `bytes` are whole words: the caller fills the last one with `0xFF`.
    async fn write<F: NorFlash>(&self, flash: &mut F, place: u8, at: u32, bytes: &[u8]) -> bool {
        match self.area.address(place, at, bytes.len()) {
            Some(at) => flash.write(at, bytes).await.is_ok(),
            None => false,
        }
    }

    /// Reads whole words into `block`, which must hold them.
    async fn read<F: ReadNorFlash>(
        &self,
        flash: &mut F,
        place: u8,
        at: u32,
        block: &mut [u8],
        len: usize,
    ) -> bool {
        let words = len.next_multiple_of(FLASH_WORD);
        let bytes = block.get_mut(..words).filter(|_| len <= PACK_READ);
        match (self.area.address(place, at, words), bytes) {
            (Some(at), Some(bytes)) => flash.read(at, bytes).await.is_ok(),
            _ => false,
        }
    }
}

/// A flash call of an addition failed, or the pack did not read back the same: 503 `storage_error`.
/// The place stays free and the former pack listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackFailed;

/// What an [`Addition`] wants next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackNext {
    /// Perform it, and give it back with [`Addition::back`].
    Call(PackOp),
    /// Put this many bytes, the next ones of the pack, at the front of the block.
    Fill(usize),
    /// The new pack is listed.
    Stored,
}

#[derive(Clone, Copy, Debug)]
enum Step {
    /// Drops the places described for other languages, from this one of `others`.
    Clear(u8),
    Drop,
    Erase,
    /// From this offset of the block.
    Write(usize),
    Fill,
    /// From this offset of the pack, the CRC of what was read so far.
    ReadBack(u32, u32),
    Describe,
    List,
    /// Drops the places of the former pack, from this one of `former`.
    Retire(u8),
}

/// A pack on its way into a free place.
///
/// Dropped before it is [`committed`](Self::committed), it leaves that place free and the former
/// pack listed. From then on the description may be on the flash, and the new pack listed now or at
/// the next start: the caller no longer gives it up for a time limit or a charge, and makes the
/// calls to the end. The pack is stored once the listing succeeded; the calls after it retire the
/// former one, and their failure changes nothing of that answer.
#[derive(Debug)]
pub struct Addition {
    place: u8,
    /// Its CRC is that of the bytes taken so far.
    pack: Pack,
    /// The places of the former pack of this language, the listed one last.
    former: Places,
    /// The places described for other languages that are not listed.
    others: Places,
    /// How much of the pack is in the place.
    written: u32,
    step: Step,
}

impl Addition {
    /// Whether the new pack may be listed: true from the [`PackOp::Describe`] that
    /// [`next`](Self::next) gives.
    pub fn committed(&self) -> bool {
        matches!(self.step, Step::Describe | Step::List | Step::Retire(_))
    }

    /// `block` is the request's buffer, allocated by the caller with room for one sector: a smaller
    /// one is refused, and it is never grown. It holds the first range of the pack when this is
    /// first asked. After [`PackNext::Fill`] it is empty: the caller appends what it received, no
    /// more, and a range that is short is refused.
    pub fn next(&mut self, block: &mut Vec<u8>) -> Result<PackNext, PackFailed> {
        if block.capacity() < FLASH_SECTOR {
            return Err(PackFailed);
        }
        let place = self.place;
        let sector = (self.written / FLASH_SECTOR as u32) as u8;
        // What the sector under way holds of the pack.
        let in_sector = |start: u32, len: u32| (len - start).min(FLASH_SECTOR as u32) as usize;
        let call = |op| Ok(PackNext::Call(op));
        loop {
            match self.step {
                Step::Clear(at) => match self.others.get(at) {
                    Some(place) => return call(PackOp::Drop { place }),
                    None => self.step = Step::Drop,
                },
                Step::Drop => return call(PackOp::Drop { place }),
                Step::Fill => {
                    self.step = Step::Erase;
                    block.clear();
                    return Ok(PackNext::Fill(in_sector(self.written, self.pack.len)));
                }
                // The last sector was erased first.
                Step::Erase if sector < LAST_SECTOR => {
                    return call(PackOp::Erase { place, sector })
                }
                Step::Erase => self.step = Step::Write(0),
                Step::Write(from) => {
                    let start = u32::from(sector) * FLASH_SECTOR as u32;
                    let range = in_sector(start, self.pack.len);
                    let data = range.saturating_sub(from).min(PACK_WRITE);
                    let len = data.next_multiple_of(FLASH_WORD);
                    if from == 0 {
                        if block.len() < range {
                            return Err(PackFailed);
                        }
                        block.resize(FLASH_SECTOR, 0xFF);
                        block[range..].fill(0xFF);
                        self.pack.crc = crc32_update(self.pack.crc, &block[..range]);
                    }
                    return call(PackOp::Write {
                        place,
                        at: start + from as u32,
                        block: core::mem::take(block),
                        from,
                        len,
                    });
                }
                Step::ReadBack(at, _) => {
                    block.resize(FLASH_SECTOR, 0xFF);
                    return call(PackOp::ReadBack {
                        place,
                        at,
                        block: core::mem::take(block),
                        len: (self.pack.len - at).min(PACK_READ as u32) as usize,
                    });
                }
                Step::Describe => {
                    return call(PackOp::Describe {
                        place,
                        pack: self.pack,
                    })
                }
                Step::List => {
                    return call(PackOp::List {
                        place,
                        pack: self.pack,
                    })
                }
                Step::Retire(at) => {
                    return match self.former.get(at) {
                        Some(place) => call(PackOp::Drop { place }),
                        None => Ok(PackNext::Stored),
                    }
                }
            }
        }
    }

    /// The call of [`Addition::next`] was made: its block goes back into `block`.
    pub fn back(&mut self, op: PackOp, ok: bool, block: &mut Vec<u8>) -> Result<(), PackFailed> {
        let read = match op {
            PackOp::Write { block: given, .. } => {
                *block = given;
                None
            }
            PackOp::ReadBack {
                block: given, len, ..
            } => {
                *block = given;
                Some(len)
            }
            _ => None,
        };
        match self.step {
            // Another language that stays described does not stop this one: a start lists at most
            // `Packs::capacity`.
            Step::Clear(at) => {
                self.step = if ok { Step::Clear(at + 1) } else { Step::Drop };
                return Ok(());
            }
            // The new pack is listed. Former descriptions that stay, from the first that cannot be
            // dropped, are settled at the next start: so an older one never outlives a newer one.
            Step::Retire(at) => {
                self.step = Step::Retire(if ok { at + 1 } else { self.former.len });
                return Ok(());
            }
            _ => {}
        }
        if !ok {
            return Err(PackFailed);
        }
        self.step = match self.step {
            Step::Drop => Step::Erase,
            Step::Erase => Step::Write(0),
            Step::Write(from) => {
                let start = self.written - self.written % FLASH_SECTOR as u32;
                let range = (self.pack.len - start).min(FLASH_SECTOR as u32);
                let end = (from + PACK_WRITE).min(range as usize);
                self.written = start + end as u32;
                if end < range as usize {
                    Step::Write(end)
                } else if self.written < self.pack.len {
                    Step::Fill
                } else {
                    Step::ReadBack(0, 0)
                }
            }
            Step::ReadBack(at, crc) => {
                let len = read.unwrap_or_default();
                let crc = crc32_update(crc, block.get(..len).unwrap_or_default());
                let at = at + len as u32;
                if at < self.pack.len {
                    Step::ReadBack(at, crc)
                } else if crc == self.pack.crc {
                    Step::Describe
                } else {
                    return Err(PackFailed);
                }
            }
            Step::Describe => Step::List,
            Step::List => Step::Retire(0),
            step @ (Step::Clear(_) | Step::Fill | Step::Retire(_)) => step,
        };
        Ok(())
    }
}

/// The read at the start, one flash call per [`PackScan::step`]: nothing is erased.
#[derive(Debug)]
pub struct PackScan {
    packs: Packs,
    place: u8,
    /// The described pack being checked, how far, and the CRC so far.
    checking: Option<(Pack, u32, u32)>,
}

impl PackScan {
    /// `None` without memory for the list.
    pub fn new(area: PackArea) -> Option<PackScan> {
        Some(PackScan {
            packs: Packs::empty(area)?,
            place: 0,
            checking: None,
        })
    }

    /// One read into `block`, the caller's buffer of one sector, refused when smaller and never
    /// grown. `Ok(false)` once everything was read.
    pub async fn step<F: ReadNorFlash>(
        &mut self,
        flash: &mut F,
        block: &mut Vec<u8>,
    ) -> Result<bool, PackFailed> {
        if block.capacity() < FLASH_SECTOR {
            return Err(PackFailed);
        }
        if self.place >= self.packs.area.places {
            return Ok(false);
        }
        block.resize(FLASH_SECTOR, 0xFF);
        let (at, len) = match self.checking {
            None => (DESCRIPTION_AT, DESCRIPTION),
            Some((pack, at, _)) => (at, (pack.len - at).min(PACK_READ as u32) as usize),
        };
        let read = self
            .packs
            .read(flash, self.place, at, block, len)
            .await
            .then(|| &block[..len]);
        self.checking = match (self.checking, read) {
            (None, Some(bytes)) => Pack::decode(bytes).map(|pack| (pack, 0, 0)),
            (Some((pack, at, crc)), Some(bytes)) => {
                let (at, crc) = (at + len as u32, crc32_update(crc, bytes));
                if at >= pack.len && crc == pack.crc {
                    self.packs.serial += 1;
                    self.packs.places[usize::from(self.place)] = Place::Kept {
                        pack,
                        serial: self.packs.serial,
                    };
                }
                (at < pack.len).then_some((pack, at, crc))
            }
            (_, None) => None,
        };
        if self.checking.is_none() {
            self.place += 1;
        }
        Ok(self.place < self.packs.area.places)
    }

    /// The list, for the image of `version`: of two packs of one language, the one of this version
    /// is kept, else the first; of more languages than [`Packs::capacity`], the first places.
    pub fn finish(self, version: &str) -> Packs {
        let mut packs = self.packs;
        let version = Pack::padded(version);
        for code in PackCode::ALL {
            // The first of the least: one of this version, if there is one.
            let Some(winner) = packs
                .kept()
                .filter(|(_, pack)| pack.code == code)
                .min_by_key(|(_, pack)| pack.version != version)
                .map(|(at, _)| at.place)
            else {
                continue;
            };
            for (place, held) in (0..).zip(&mut packs.places) {
                let other = matches!(held, Place::Kept { pack, .. } if pack.code == code);
                if other && place != winner {
                    *held = Place::Stale(code);
                }
            }
        }
        let (mut kept, capacity) = (0, packs.capacity());
        for held in &mut packs.places {
            if let Place::Kept { pack, .. } = *held {
                if kept == capacity {
                    *held = Place::Stale(pack.code);
                } else {
                    kept += 1;
                }
            }
        }
        packs
    }
}

#[cfg(test)]
mod tests;
