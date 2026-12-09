//! The check of the whole map (module doc of `map`), read-only: page states from their
//! markers, then every page in use walked the way sequential-storage 8.0.2 walks it
//! (`ItemHeaderIter`, `ItemIter`) with its CRCs, oldest page first, which also gives the
//! suspects of torn stores. Corruption is `Err(MapError::Corrupted)`, latched by [`check`].
//!
//! [`check`]: RecordMap::check

use config::RecordKey;
use embedded_storage_async::nor_flash::{MultiwriteNorFlash, NorFlash};

use super::{read, word, MapError, RecordMap, HEADER_LEN, MARKER_ZERO_BITS, MAX_WORD, POISON};

/// A set of record keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Keys(u8);

impl Keys {
    const NONE: Keys = Keys(0);

    fn all() -> Keys {
        RecordKey::ALL.into_iter().fold(Keys::NONE, Keys::with)
    }

    fn with(self, key: RecordKey) -> Keys {
        Keys(self.0 | 1 << key as u8)
    }

    fn without(self, key: RecordKey) -> Keys {
        Keys(self.0 & !(1 << key as u8))
    }

    fn union(self, other: Keys) -> Keys {
        Keys(self.0 | other.0)
    }

    pub(super) fn contains(self, key: RecordKey) -> bool {
        self.0 & 1 << key as u8 != 0
    }

    pub(super) fn iter(self) -> impl Iterator<Item = RecordKey> {
        RecordKey::ALL
            .into_iter()
            .filter(move |k| self.contains(*k))
    }
}

/// The item a power cut during a store leaves at the tail of the partially open page.
#[derive(Clone, Copy)]
pub(super) enum Torn {
    /// The cut was in the data: the header is intact, its data CRC fails.
    Data { at: u32, length: u16 },
    /// The cut was in the header: its length CRC fails. `data_end`: where the page's items end.
    Header { at: u32, data_end: u32 },
}

/// What must happen before the crate is used (module doc of `map`, "interrupted garbage
/// collection").
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Repair {
    None,
    /// The partially open page holds copies of the closed page after it: the crate redoes
    /// the migration at the next store.
    Migrate,
    /// Erase the page that starts here (it holds nothing the crate reads, or only what was
    /// copied already).
    Erase(u32),
}

pub(super) struct Survey {
    pub(super) repair: Repair,
    /// On the partially open page, outside a garbage collection only.
    pub(super) torn: Option<Torn>,
    /// Keys a torn store made unreadable and that no poison covers yet.
    pub(super) suspects: Keys,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageState {
    Open,
    PartialOpen,
    Closed,
    HalfErased,
}

/// How a page's items are judged.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Every item intact or erased.
    Closed,
    /// The partially open page: also one torn item, last.
    Newest,
    /// The partially open page of an interrupted garbage collection: copies only. With the
    /// closed page they come from (its start), each must be the next item there with that
    /// header, and the last may be torn; without (that page is half erased), all intact.
    Copies(Option<u32>),
}

/// Bytes an item header takes on flash.
fn header_span<F: NorFlash>() -> u32 {
    HEADER_LEN.next_multiple_of(word::<F>()) as u32
}

/// Bytes an item of `length` data bytes takes on flash, header included.
fn item_span<F: NorFlash>(length: u16) -> u32 {
    header_span::<F>() + u32::from(length).next_multiple_of(word::<F>() as u32)
}

fn ensure<E>(sound: bool) -> Result<(), MapError<E>> {
    if sound {
        Ok(())
    } else {
        Err(MapError::Corrupted)
    }
}

impl<F: MultiwriteNorFlash> RecordMap<F> {
    /// The check: latches on corruption; flash I/O errors are returned, not latched.
    pub(super) async fn check(&mut self) -> Result<Survey, MapError<F::Error>> {
        let res = self.survey().await;
        if matches!(res, Err(MapError::Corrupted)) {
            self.read_only = true;
        }
        res
    }

    async fn survey(&mut self) -> Result<Survey, MapError<F::Error>> {
        let range = self.map.flash_range();
        let page_len = F::ERASE_SIZE as u32;
        let pages = (range.end - range.start) / page_len;
        let start_of = |page: u32| range.start + page * page_len;
        let next = |page: u32| (page + 1) % pages;

        let (mut partial, mut partials, mut half, mut open) = (None, 0u32, 0u32, 0u32);
        // The newest page when none is partially open: closed, followed by an open one.
        let mut last_closed = None;
        for page in 0..pages {
            match self.state(start_of(page)).await? {
                PageState::PartialOpen => {
                    partials += 1;
                    partial = Some(page);
                }
                PageState::HalfErased => half += 1,
                PageState::Open => open += 1,
                PageState::Closed => {
                    if self.state(start_of(next(page))).await? == PageState::Open {
                        last_closed.get_or_insert(page);
                    }
                }
            }
        }
        ensure(partials <= 1)?;
        let (repair, role) = match partial {
            None => (Repair::None, Role::Newest),
            Some(page) => {
                let after = start_of(next(page));
                match self.state(after).await? {
                    PageState::Open => (Repair::None, Role::Newest),
                    PageState::Closed => (Repair::Migrate, Role::Copies(Some(after))),
                    PageState::HalfErased => (Repair::Erase(after), Role::Copies(None)),
                    PageState::PartialOpen => return Err(MapError::Corrupted),
                }
            }
        };
        // A half-erased page anywhere else is no erase the crate makes after a migration.
        ensure(half == u32::from(matches!(repair, Repair::Erase(_))))?;
        ensure(partial.is_some() || open > 0)?;

        let word = word::<F>() as u32;
        let mut survey = Survey {
            repair,
            torn: None,
            suspects: Keys::NONE,
        };
        let first = partial.or(last_closed).map_or(0, next);
        for i in 0..pages {
            let start = start_of((first + i) % pages);
            match self.state(start).await? {
                // The page `repair` erases.
                PageState::HalfErased => {}
                PageState::Open => {
                    // Marker words with fewer than 4 zero bits read as not written.
                    if !self.blank(start + word, start + page_len - word).await? {
                        // The crate's repair began erasing the copies; with a partially
                        // open page it is no erase the crate makes.
                        ensure(partial.is_none() && open == 1)?;
                        survey.repair = Repair::Erase(start);
                    }
                }
                PageState::Closed => {
                    self.page(start, Role::Closed, &mut survey.suspects).await?;
                }
                PageState::PartialOpen => {
                    survey.torn = self.page(start, role, &mut survey.suspects).await?;
                }
            }
        }
        Ok(survey)
    }

    async fn state(&mut self, start: u32) -> Result<PageState, MapError<F::Error>> {
        let head = self.marked(start).await?;
        let tail = self
            .marked(start + (F::ERASE_SIZE - F::READ_SIZE) as u32)
            .await?;
        Ok(match (head, tail) {
            (false, false) => PageState::Open,
            (true, false) => PageState::PartialOpen,
            (true, true) => PageState::Closed,
            // An erase that did not finish.
            (false, true) => PageState::HalfErased,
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
        let chunk = self.buf.len() / F::READ_SIZE * F::READ_SIZE;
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

    /// The header at `at`, `None` on erased bytes or past `data_end`.
    async fn header(
        &mut self,
        at: u32,
        data_end: u32,
    ) -> Result<Option<Header>, MapError<F::Error>> {
        if at.saturating_add(header_span::<F>()) > data_end {
            return Ok(None);
        }
        let mut raw = [0u8; MAX_WORD];
        let raw = raw
            .get_mut(..header_span::<F>() as usize)
            .ok_or(MapError::Corrupted)?;
        read(&mut self.map.flash().inner, at, raw).await?;
        if raw.iter().all(|&b| b == 0xFF) {
            return Ok(None);
        }
        let head = raw.first_chunk::<HEADER_LEN>().ok_or(MapError::Corrupted)?;
        Ok(Some(Header::parse(head)))
    }

    /// Walk the items of the page at `start` (module doc) as `role` says; returns its torn
    /// item. Folds into `suspects` what torn and erased items suspect and poison items
    /// cover, oldest first, except on a page of copies.
    async fn page(
        &mut self,
        start: u32,
        role: Role,
        suspects: &mut Keys,
    ) -> Result<Option<Torn>, MapError<F::Error>> {
        let word = word::<F>() as u32;
        let data_end = start + F::ERASE_SIZE as u32 - word;
        let mut source = match role {
            Role::Copies(Some(page)) => Some(page + word),
            _ => None,
        };
        let copies = matches!(role, Role::Copies(_));
        let mut torn = None;
        let mut at = start + word;
        while let Some(header) = self.header(at, data_end).await? {
            let next = at.saturating_add(item_span::<F>(header.length));
            if !header.length_intact || next > data_end {
                // The crate skips one word and reads a header there. A cut in a header
                // damages the words of that header only.
                match torn {
                    None => torn = Some(Torn::Header { at, data_end }),
                    Some(Torn::Header { at: first, .. }) if at < first + header_span::<F>() => {}
                    Some(_) => return Err(MapError::Corrupted),
                }
                at += word;
                continue;
            }
            // Anything the crate reads after a torn item: not a power cut.
            ensure(torn.is_none())?;
            if header.crc == 0 {
                // An erased item: a torn item this adapter neutralized. Never a copy.
                ensure(!copies)?;
                *suspects = suspects.union(self.suspects_of(at, header.length).await?);
            } else if self.intact(at, &header).await? {
                if let Some(cursor) = source.as_mut() {
                    self.skip_to_copy(cursor, &header).await?;
                } else if !copies {
                    if let Some(key) = self.poison_key(header.length) {
                        *suspects = suspects.without(key);
                    }
                }
            } else {
                torn = Some(Torn::Data {
                    at,
                    length: header.length,
                });
                if !copies {
                    *suspects = suspects.union(self.suspects_of(at, header.length).await?);
                }
            }
            at = next;
        }
        ensure(self.blank(at, data_end).await?)?;
        match (role, torn) {
            (_, None) | (Role::Newest, _) => Ok(torn),
            // A copy the migration was writing: the repair erases this page.
            (Role::Copies(Some(_)), Some(_)) => Ok(None),
            _ => Err(MapError::Corrupted),
        }
    }

    /// Whether the item at `at` passes the crate's data CRC; its data is then in `buf`.
    async fn intact(&mut self, at: u32, header: &Header) -> Result<bool, MapError<F::Error>> {
        let data_at = at + header_span::<F>();
        let len = usize::from(header.length).next_multiple_of(word::<F>());
        // Longer than any record: the crate's fetch fails on it too.
        let data = self.buf.get_mut(..len).ok_or(MapError::Corrupted)?;
        read(&mut self.map.flash().inner, data_at, data).await?;
        Ok(data
            .get(..usize::from(header.length))
            .is_some_and(|data| item_crc(data) == header.crc))
    }

    /// The key of the intact item just read into `buf` if it is a poison item.
    fn poison_key(&self, length: u16) -> Option<RecordKey> {
        match self.buf.get(..usize::from(length))? {
            [key, rest @ ..] if rest == POISON => RecordKey::from_u8(*key),
            _ => None,
        }
    }

    /// Advance `cursor` on the source page of a migration past the item a copy with
    /// `header` was made of (the crate copies in page order).
    async fn skip_to_copy(
        &mut self,
        cursor: &mut u32,
        header: &Header,
    ) -> Result<(), MapError<F::Error>> {
        let page_start = *cursor - word::<F>() as u32;
        let data_end = page_start + (F::ERASE_SIZE - word::<F>()) as u32;
        loop {
            // Past the last item: not a copy (the source page passed the check).
            let original = self
                .header(*cursor, data_end)
                .await?
                .ok_or(MapError::Corrupted)?;
            ensure(original.length_intact)?;
            *cursor += item_span::<F>(original.length);
            if (original.crc, original.length) == (header.crc, header.length) {
                return Ok(());
            }
        }
    }

    /// The keys the item at `at` may be a store of (module doc of `map`): none if nothing
    /// of its data was written; the key both key bytes name (the map's and the envelope's);
    /// otherwise every key whose 1 bits the first byte holds (a cut leaves bits unprogrammed
    /// and charge loss sets them, so the byte keeps every 1 bit of the intended key), all of
    /// them if none does.
    async fn suspects_of(&mut self, at: u32, length: u16) -> Result<Keys, MapError<F::Error>> {
        let word = word::<F>();
        let data_at = at + header_span::<F>();
        let len = usize::from(length).next_multiple_of(word) as u32;
        if self.blank(data_at, data_at + len).await? {
            return Ok(Keys::NONE);
        }
        let mut first = [0u8; MAX_WORD];
        let first = first.get_mut(..word).ok_or(MapError::Corrupted)?;
        read(&mut self.map.flash().inner, data_at, first).await?;
        Ok(suspects(first, length))
    }
}

fn suspects(first: &[u8], length: u16) -> Keys {
    let Some(&b0) = first.first() else {
        return Keys::all();
    };
    let b1 = first.get(1).filter(|_| length >= 2);
    if let (Some(&b1), Some(key)) = (b1, RecordKey::from_u8(b0)) {
        if b1 == b0 {
            return Keys::NONE.with(key);
        }
    }
    let held = RecordKey::ALL
        .into_iter()
        .filter(|k| *k as u8 & b0 == *k as u8)
        .fold(Keys::NONE, Keys::with);
    if held == Keys::NONE {
        Keys::all()
    } else {
        held
    }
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
pub(super) fn erased_header(length: u16) -> [u8; HEADER_LEN] {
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
