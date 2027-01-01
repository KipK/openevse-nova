//! The check of the whole map (module doc of `map`), read-only: page states from their
//! markers, then every page in use walked the way sequential-storage 8.0.2 walks it
//! (`ItemHeaderIter`, `ItemIter`) with its CRCs, oldest page first, which also gives the
//! records damaged items make unreadable. Corruption is `Err(MapError::Corrupted)`, latched
//! by [`check`].
//!
//! [`check`]: RecordMap::check

use config::{RecordBytes, RecordKey};
use embedded_storage_async::nor_flash::{MultiwriteNorFlash, NorFlash};

use super::{
    map_code, read, unframe, word, MapError, RecordMap, HEADER_LEN, MARKER_ZERO_BITS, MAX_WORD,
    PAD, POISON, TRAILER,
};

/// The kinds the first recovery rule asks for only when the map shows an item of them
/// (m2-mqtt-client D7 "First recovery rule"): the optional MQTT settings, vehicle topics, access
/// settings and input token, which have no item until the first store after the image mark. Every
/// other kind is required.
const NOT_REQUIRED: [RecordKey; 4] = [
    RecordKey::Mqtt,
    RecordKey::Vehicle,
    RecordKey::Rfid,
    RecordKey::InputToken,
];

const fn lists(kinds: &[RecordKey], key: RecordKey) -> bool {
    let mut i = 0;
    while i < kinds.len() {
        if kinds[i] as u8 == key as u8 {
            return true;
        }
        i += 1;
    }
    false
}

/// Whether every kind the rollback target does not know is not required: such a kind has no
/// item until the first store after the mark, so requiring it would latch a cut in that
/// store's collection (design A10).
const fn unknown_kinds_are_not_required() -> bool {
    let mut i = 0;
    while i < RecordKey::ALL.len() {
        let key = RecordKey::ALL[i];
        if !lists(config::ROLLBACK_KINDS, key) && !lists(&NOT_REQUIRED, key) {
            return false;
        }
        i += 1;
    }
    true
}

const _: () = assert!(
    unknown_kinds_are_not_required(),
    "a kind outside config::ROLLBACK_KINDS must be in NOT_REQUIRED (m2-mqtt-client D7)"
);

/// A set of record kinds, by their codes ([`map_code`]): also the codes that no kind of this image
/// has, which a later image may use (module doc of `map`, "Kinds of a later image").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Keys(u32);

impl Keys {
    pub(super) const NONE: Keys = Keys(0);
    /// The 28 codes, two of eight bits set.
    const EVERY_CODE: Keys = Keys((1 << 28) - 1);

    /// The kind of `code`, known or not; none if that byte is no code.
    const fn of_code(code: u8) -> Keys {
        if code.count_ones() != 2 {
            return Keys::NONE;
        }
        let high = code.ilog2();
        Keys(1 << (high * (high - 1) / 2 + code.trailing_zeros()))
    }

    /// The kinds of this image.
    pub(super) const fn all() -> Keys {
        const { Keys::of(&RecordKey::ALL) }
    }

    pub(super) const fn of(keys: &[RecordKey]) -> Keys {
        let (mut of, mut i) = (Keys::NONE, 0);
        while i < keys.len() {
            of = of.union(Keys::of_code(map_code(keys[i])));
            i += 1;
        }
        of
    }

    pub(super) fn with(self, key: RecordKey) -> Keys {
        self.union(Keys::of_code(map_code(key)))
    }

    pub(super) const fn union(self, other: Keys) -> Keys {
        Keys(self.0 | other.0)
    }

    pub(super) fn minus(self, other: Keys) -> Keys {
        Keys(self.0 & !other.0)
    }

    fn common(self, other: Keys) -> Keys {
        Keys(self.0 & other.0)
    }

    pub(super) fn contains(self, key: RecordKey) -> bool {
        self.common(Keys::of_code(map_code(key))) != Keys::NONE
    }

    /// Its kinds of this image.
    pub(super) fn iter(self) -> impl Iterator<Item = RecordKey> {
        RecordKey::ALL
            .into_iter()
            .filter(move |k| self.contains(*k))
    }
}

/// The damaged item at the tail of the partially open page: a store cut short, or damaged
/// after it was written (module doc of `map`).
#[derive(Clone, Copy)]
pub(super) enum Torn {
    /// In the data: the header is intact, its data CRC fails.
    Data { at: u32, length: u16 },
    /// A store whose last write, the trailer's word alone, was cut: the trailer partly
    /// programmed, every other byte whole (the data CRC passes with the trailer 0x00). Its
    /// record reads as the value written; the next store finishes the trailer.
    Unfinished { at: u32, length: u16 },
    /// In the header (a cut): its length CRC fails. `data_end`: where the page's items end.
    Header { at: u32, data_end: u32 },
}

/// What must happen before the crate is used (module doc of `map`, "an interrupted garbage
/// collection").
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Repair {
    None,
    /// The partially open page holds copies of the closed page after it: the crate redoes
    /// the migration at the next store.
    Migrate,
    /// Erase the page that starts here: it holds no record's newest version, or only copies
    /// the crate makes again.
    Erase(u32),
}

/// Each record's newest intact item as the walk found it (its data CRC and length), the
/// collection guard's reference (design D17). CRC 0 for none: the crate's data CRC is never 0.
/// With the item's address when the walk found it (0 when a `put` recorded its own item), so the
/// guard can neutralize a changed one; addresses are not compared.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Newest {
    items: [(u32, u16); RecordKey::ALL.len()],
    at: [u32; RecordKey::ALL.len()],
}

impl PartialEq for Newest {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl Eq for Newest {}

impl Newest {
    fn slot(key: RecordKey) -> usize {
        RecordKey::ALL
            .iter()
            .position(|k| *k == key)
            .unwrap_or_default()
    }

    /// `at`: the item's address, 0 if unknown.
    pub(super) fn set(&mut self, key: RecordKey, crc: u32, length: u16, at: u32) {
        let slot = Self::slot(key);
        if let (Some(item), Some(addr)) = (self.items.get_mut(slot), self.at.get_mut(slot)) {
            (*item, *addr) = ((crc, length), at);
        }
    }

    fn get(&self, key: RecordKey) -> Option<(u32, u16)> {
        self.items.get(Self::slot(key)).copied()
    }

    /// The newest item of `key` as [`Torn::Data`] (its address and length), the guard's
    /// neutralization (design D17); `None` without one, or without its address.
    pub(super) fn item(&self, key: RecordKey) -> Option<Torn> {
        let slot = Self::slot(key);
        match (self.items.get(slot), self.at.get(slot)) {
            (Some(&(crc, length)), Some(&at)) if crc != 0 && at != 0 => {
                Some(Torn::Data { at, length })
            }
            _ => None,
        }
    }

    /// The records but `stored` whose newest item of `self` is not the one in `after`, suspects
    /// of `after` excepted (the guard's test, design D17): a record missing, or with another
    /// newest item (an older version copied forward). A 32-bit CRC collision of the same length
    /// passes (residual).
    pub(super) fn changed_in(&self, after: &Newest, suspects: Keys, stored: RecordKey) -> Keys {
        RecordKey::ALL
            .into_iter()
            .filter(|k| *k != stored && !suspects.contains(*k))
            .filter(|k| self.get(*k) != after.get(*k))
            .fold(Keys::NONE, Keys::with)
    }
}

/// What the walk of one or more pages found.
#[derive(Default)]
struct Found {
    /// What damaged items make unreadable, no poison after them yet.
    suspects: Keys,
    /// The kinds of the intact items.
    present: Keys,
    /// The kinds that damaged or erased items name.
    named: Keys,
    /// The known kinds that the CRC of a damaged item vouches for.
    vouched: Keys,
}

pub(super) struct Survey {
    pub(super) repair: Repair,
    /// On the partially open page.
    pub(super) torn: Option<Torn>,
    /// Keys an item damaged after it was written makes unreadable, no poison after it yet.
    pub(super) suspects: Keys,
    /// Keys with an intact item somewhere (a record, a tombstone or a poison).
    pub(super) present: Keys,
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
    /// The partially open page of an interrupted migration: copies only of the items of the
    /// closed page that starts here, each the next item there with that header, of a key
    /// with no item on the pages between (the crate copies only newest items) and copied
    /// once; the last may be cut short.
    Copies(u32),
}

/// How the walk of a page ended.
enum Walk {
    /// Every item read as its role allows; the torn item of the newest page, if any.
    Items(Option<Torn>),
    /// A page walked as copies holds an item that is no copy: it is the newest page.
    NotCopies,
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
    /// The check: latches on corruption; flash I/O errors are returned, not latched. Fills
    /// `table`, if given, with each record's newest intact item (the collection guard's
    /// reference, design D17; only stores need it, so `load` keeps it off the boot stack).
    pub(super) async fn check(
        &mut self,
        table: Option<&mut Newest>,
    ) -> Result<Survey, MapError<F::Error>> {
        let res = self.survey(table).await;
        if matches!(res, Err(MapError::Corrupted)) {
            self.read_only = true;
        }
        res
    }

    async fn survey(
        &mut self,
        mut table: Option<&mut Newest>,
    ) -> Result<Survey, MapError<F::Error>> {
        if let Some(table) = table.as_deref_mut() {
            *table = Newest::default();
        }
        let range = self.range.clone();
        let page_len = F::ERASE_SIZE as u32;
        let pages = (range.end - range.start) / page_len;
        let start_of = |page: u32| range.start + page * page_len;
        let next = |page: u32| (page + 1) % pages;

        let (mut partials, mut open, mut open_page) = ([None; 2], 0u32, None);
        // The newest page when none is partially open: closed, followed by an open one.
        let mut last_closed = None;
        for page in 0..pages {
            match self.state(start_of(page)).await? {
                PageState::PartialOpen => {
                    let slot = partials.iter_mut().find(|p| p.is_none());
                    *slot.ok_or(MapError::Corrupted)? = Some(page);
                }
                PageState::HalfErased => {}
                PageState::Open => {
                    open += 1;
                    open_page = Some(page);
                }
                PageState::Closed => {
                    if self.state(start_of(next(page))).await? == PageState::Open {
                        last_closed.get_or_insert(page);
                    }
                }
            }
        }
        // Two partially open pages: the newest one, then the page whose erase was cut with
        // its start marker still written.
        let (partial, erasing) = match partials {
            [Some(a), Some(b)] if next(a) == b => (Some(a), true),
            [Some(a), Some(b)] if next(b) == a => (Some(b), true),
            [Some(_), Some(_)] => return Err(MapError::Corrupted),
            [first, _] => (first, false),
        };
        ensure(partial.is_some() || open > 0)?;

        // Module doc, "interrupted garbage collection". `source`: the page after the
        // partially open one when it is not the open buffer page, with its state.
        let mut source = None;
        // Without a partially open page, the crate's repair began erasing the copies page.
        let mut dirty_open = None;
        match (partial, open_page) {
            (Some(page), _) => {
                let after = start_of(next(page));
                let state = self.state(after).await?;
                if erasing || state != PageState::Open || !self.blank_page(after).await? {
                    source = Some((after, state));
                }
            }
            (None, Some(page)) if open == 1 && !self.blank_page(start_of(page)).await? => {
                dirty_open = Some(start_of(page));
            }
            (None, _) => {}
        }

        let mut torn = None;
        self.rfid_named = false;
        // The items outside the source page, then whether that page is intact and closed; whether
        // the copies on the partially open page were cut while erased; whether that page holds
        // more than copies (the newest page).
        let (mut off, mut source_intact, mut copies_cut) = (Found::default(), false, false);
        let mut newest = false;
        // The kinds the source has items of, if it walks intact. What its erased items name then
        // counts in `off` too.
        let mut on_source = Keys::NONE;
        let first = partial.or(last_closed).map_or(0, next);
        for i in 0..pages {
            let start = start_of((first + i) % pages);
            if Some(start) == dirty_open {
                continue;
            }
            if let Some((source_start, state)) = source.filter(|s| s.0 == start) {
                if state == PageState::Closed {
                    // Oldest page: walked first, so `off` holds nothing else, and its items fold
                    // first. Damage on it is judged below.
                    let table = table.as_deref_mut();
                    match self.page(source_start, Role::Closed, &mut off, table).await {
                        Ok(_) => {
                            on_source = core::mem::take(&mut off.present);
                            source_intact = true;
                        }
                        // What a damaged page seems to tell counts for nothing: its erase may have
                        // begun, every newest item being elsewhere.
                        Err(MapError::Corrupted) => {
                            (off, self.rfid_named) = (Found::default(), false);
                        }
                        Err(e) => return Err(e),
                    }
                }
                continue;
            }
            match self.state(start).await? {
                PageState::HalfErased => return Err(MapError::Corrupted),
                PageState::Open => ensure(self.blank_page(start).await?)?,
                PageState::Closed => {
                    self.page(start, Role::Closed, &mut off, table.as_deref_mut())
                        .await?;
                }
                PageState::PartialOpen => {
                    let walk = match source {
                        Some((page, _)) if source_intact => {
                            // What it adds to `off` when it ends early does no harm: the kinds of
                            // intact items, found again by the next walk of this page or dropped
                            // with its erase, which a new check follows.
                            let role = Role::Copies(page);
                            match self.page(start, role, &mut off, table.as_deref_mut()).await {
                                Ok(walk) => walk,
                                // Damage and copies only: the crate's repair began erasing
                                // them, the intact source holds every original (module doc).
                                Err(MapError::Corrupted) if self.has_items(role).await? => {
                                    copies_cut = true;
                                    continue;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                        _ => Walk::NotCopies,
                    };
                    if let Walk::NotCopies = walk {
                        newest = true;
                        let walk = self
                            .page(start, Role::Newest, &mut off, table.as_deref_mut())
                            .await?;
                        let Walk::Items(last) = walk else {
                            return Err(MapError::Corrupted);
                        };
                        torn = last;
                    }
                }
            }
        }

        // The first recovery rule (module doc of `map`; m2-mqtt-client D7): the source holds no
        // newest version of a record when every kind needed has an intact item off it.
        self.vouched = self.vouched.union(off.vouched);
        let required = self.known().minus(const { Keys::of(&NOT_REQUIRED) });
        let missing = required
            .union(off.named)
            .union(self.vouched)
            .union(on_source)
            .minus(off.present);
        let repair = match (source, dirty_open) {
            (_, Some(page)) => Repair::Erase(page),
            (None, None) => Repair::None,
            (Some(_), _) if copies_cut => Repair::Erase(partial.map_or(0, start_of)),
            // Nothing on it is the newest version of a record (the first recovery rule), or its
            // erase began (after the migration, which leaves every record elsewhere).
            (Some((page, state)), _) if missing == Keys::NONE || state != PageState::Closed => {
                Repair::Erase(page)
            }
            (Some(_), _) if source_intact && !newest => Repair::Migrate,
            // A flash fault, and only a kind of a later image has its newest version there: lost,
            // rather than every record of this image.
            (Some((page, _)), _) if missing.common(self.known()) == Keys::NONE => {
                Repair::Erase(page)
            }
            // The source still holds a newest version, or the partially open page does too.
            (Some(_), _) => return Err(MapError::Corrupted),
        };
        self.rfid_named |= self.vouched.contains(RecordKey::Rfid);
        Ok(Survey {
            repair,
            torn,
            suspects: off.suspects.union(self.vouched).common(self.known()),
            present: off.present.union(on_source),
        })
    }

    /// Whether `role` is that of a copies page whose source page holds items: a migration,
    /// not an empty page marked closed.
    async fn has_items(&mut self, role: Role) -> Result<bool, MapError<F::Error>> {
        let Role::Copies(source) = role else {
            return Ok(false);
        };
        let word = word::<F>() as u32;
        let data_end = source + F::ERASE_SIZE as u32 - word;
        Ok(self.header(source + word, data_end).await?.is_some())
    }

    /// Whether the page at `start` holds erased bytes only between its markers (marker words
    /// with fewer than 4 zero bits read as not written).
    async fn blank_page(&mut self, start: u32) -> Result<bool, MapError<F::Error>> {
        let word = word::<F>() as u32;
        self.blank(start + word, start + F::ERASE_SIZE as u32 - word)
            .await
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
        read(&mut self.guard.inner, address, word).await?;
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
            read(&mut self.guard.inner, at, piece).await?;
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
        read(&mut self.guard.inner, at, raw).await?;
        if raw.iter().all(|&b| b == 0xFF) {
            return Ok(None);
        }
        let head = raw.first_chunk::<HEADER_LEN>().ok_or(MapError::Corrupted)?;
        Ok(Some(Header::parse(head)))
    }

    /// Walk the items of the page at `start` (module doc) as `role` says. Folds into `found` what
    /// torn and erased items suspect and poison items cover, oldest first, except on a page of
    /// copies; adds the kinds of its intact items and records each as its key's newest so far. A
    /// walk the caller drops is walked again (a page that is not copies, as the newest page) or
    /// followed by a repair and a new check, so what it recorded never stands alone.
    async fn page(
        &mut self,
        start: u32,
        role: Role,
        found: &mut Found,
        mut table: Option<&mut Newest>,
    ) -> Result<Walk, MapError<F::Error>> {
        let word = word::<F>() as u32;
        let data_end = start + F::ERASE_SIZE as u32 - word;
        let mut source = match role {
            Role::Copies(page) => Some(page + word),
            _ => None,
        };
        let copies = source.is_some();
        // Kinds a copy may still be of, those of a later image included: none with an item on the
        // pages between, none copied yet.
        let mut uncopied = Keys::EVERY_CODE.minus(found.present);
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
                // An erased item: a torn item this adapter neutralized, after any migration
                // (an erase only sets bits). Never a copy.
                if copies {
                    return Ok(Walk::NotCopies);
                }
                self.suspects_of(at, &header, found).await?;
            } else if self.intact(at, &header).await? {
                let code = self.buf.first().copied().unwrap_or_default();
                let kind = Keys::of_code(code);
                if let Some(cursor) = source.as_mut() {
                    if kind.common(uncopied) == Keys::NONE
                        || !self.skip_to_copy(cursor, &header).await?
                    {
                        return Ok(Walk::NotCopies);
                    }
                    uncopied = uncopied.minus(kind);
                } else if self.is_poison(header.length) {
                    found.suspects = found.suspects.minus(kind);
                }
                found.present = found.present.union(kind);
                if let (Some(key), Some(table)) = (self.key_of(code), table.as_deref_mut()) {
                    table.set(key, header.crc, header.length, at);
                }
            } else {
                let (length, unfinished) = (header.length, self.unfinished(&header));
                if let Some(cursor) = source.as_mut() {
                    // Only a copy cut short (its last byte unwritten, or its trailer word
                    // partly written). Other damage fails the walk: an erase of this page cut
                    // short, or damage after a write.
                    let last = usize::from(length).wrapping_sub(1);
                    ensure(unfinished || self.buf.get(last) == Some(&0xFF))?;
                    ensure(self.skip_to_copy(cursor, &header).await?)?;
                } else if !unfinished {
                    self.suspects_of(at, &header, found).await?;
                }
                torn = Some(if unfinished {
                    Torn::Unfinished { at, length }
                } else {
                    Torn::Data { at, length }
                });
            }
            at = next;
        }
        ensure(self.blank(at, data_end).await?)?;
        match (role, torn) {
            (_, None) | (Role::Newest, _) => Ok(Walk::Items(torn)),
            // A copy the migration was writing: the crate's repair erases this page.
            (Role::Copies(_), Some(_)) => Ok(Walk::Items(None)),
            (Role::Closed, Some(_)) => Err(MapError::Corrupted),
        }
    }

    /// Read the data of the item at `at` into `buf`, words whole.
    async fn data(&mut self, at: u32, length: u16) -> Result<&[u8], MapError<F::Error>> {
        let len = usize::from(length).next_multiple_of(word::<F>());
        // Longer than any record: the crate's fetch fails on it too.
        let data = self.buf.get_mut(..len).ok_or(MapError::Corrupted)?;
        read(&mut self.guard.inner, at + header_span::<F>(), data).await?;
        data.get(..usize::from(length)).ok_or(MapError::Corrupted)
    }

    /// Whether the item at `at` passes the crate's data CRC; its data is then in `buf`.
    async fn intact(&mut self, at: u32, header: &Header) -> Result<bool, MapError<F::Error>> {
        let data = self.data(at, header.length).await?;
        Ok(item_crc(&[], data) == header.crc)
    }

    /// Whether the damaged item just read into `buf` is [`Torn::Unfinished`]: its trailer
    /// alone in the last word (data one byte past a word), neither 0x00 nor 0xFF, and the
    /// data CRC passing with it 0x00.
    fn unfinished(&mut self, header: &Header) -> bool {
        let len = usize::from(header.length);
        if len % word::<F>() != 1 {
            return false;
        }
        let Some(data) = self.buf.get_mut(..len) else {
            return false;
        };
        let Some(last) = data.last_mut() else {
            return false;
        };
        let written = *last;
        if written == TRAILER || written == 0xFF {
            return false;
        }
        *last = TRAILER;
        let whole = item_crc(&[], data) == header.crc;
        if let Some(last) = data.last_mut() {
            *last = written;
        }
        whole
    }

    /// The record a [`Torn::Unfinished`] item holds, as the trailer's finish will make the
    /// crate read it: its key, and its record (`None` for a tombstone, empty for a poison).
    pub(super) async fn unfinished_record(
        &mut self,
        at: u32,
        length: u16,
    ) -> Result<Option<(RecordKey, Option<RecordBytes>)>, MapError<F::Error>> {
        let known = self.known();
        self.data(at, length).await?;
        let data = self
            .buf
            .get_mut(..usize::from(length))
            .ok_or(MapError::Corrupted)?;
        if let Some(last) = data.last_mut() {
            *last = TRAILER;
        }
        let Some((code, value)) = data.split_first() else {
            return Ok(None);
        };
        let key = key_of(*code).filter(|k| known.contains(*k));
        Ok(key.map(|key| (key, unframe(*code, value))))
    }

    /// Whether the intact item just read into `buf` is a poison item.
    fn is_poison(&self, length: u16) -> bool {
        matches!(
            self.buf.get(..usize::from(length)),
            Some([c, d, pad @ .., POISON, TRAILER]) if c == d && pad.iter().all(|&b| b == PAD)
        )
    }

    /// Advance `cursor` on the source page of a migration past the item a copy with
    /// `header` was made of (the crate copies in page order); `false` if no item after it
    /// has that header: no copy.
    async fn skip_to_copy(
        &mut self,
        cursor: &mut u32,
        header: &Header,
    ) -> Result<bool, MapError<F::Error>> {
        let page_start = *cursor - word::<F>() as u32;
        let data_end = page_start + (F::ERASE_SIZE - word::<F>()) as u32;
        // The source page passed the check: its headers are intact.
        while let Some(original) = self.header(*cursor, data_end).await? {
            ensure(original.length_intact)?;
            *cursor += item_span::<F>(original.length);
            if (original.crc, original.length) == (header.crc, header.length) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Add to `found` the kinds the damaged or erased item at `at` makes unreadable (module doc of
    /// `map`), the known one for whose code its data CRC passes included. An erased item has no CRC
    /// any more.
    async fn suspects_of(
        &mut self,
        at: u32,
        header: &Header,
        found: &mut Found,
    ) -> Result<(), MapError<F::Error>> {
        let known = self.known();
        let data = self.data(at, header.length).await?;
        let of = suspects(data, known);
        let named = names_exactly(data, map_code(RecordKey::Rfid));
        if header.crc != 0 {
            let rest = data.get(2..).unwrap_or_default();
            let vouched = known
                .iter()
                .find(|key| item_crc(&[map_code(*key); 2], rest) == header.crc);
            found.vouched = vouched.into_iter().fold(found.vouched, Keys::with);
        }
        self.rfid_named |= named && known.contains(RecordKey::Rfid);
        (found.suspects, found.named) = (found.suspects.union(of), found.named.union(of));
        Ok(())
    }

    /// The record kind of `code`, among the kinds the check reads (`RecordMap::known`).
    fn key_of(&self, code: u8) -> Option<RecordKey> {
        key_of(code).filter(|k| self.known().contains(*k))
    }
}

/// Whether a key byte of a damaged item with `data` is `code`; never for a torn one.
fn names_exactly(data: &[u8], code: u8) -> bool {
    matches!(data, [b0, b1, .., last] if *last != 0xFF && (*b0 == code || *b1 == code))
}

/// The kinds an item with `data` makes unreadable (module doc of `map`). None if its last byte
/// is unwritten: its store was cut, never acknowledged, so the previous version is right.
/// Otherwise the kind either key byte names (one damaged byte is no code). With the trailer
/// written whole (damage after the write), also every kind whose code bits both key bytes
/// hold (damage that only set bits), all the `known` ones if none fits. A trailer partly written is
/// a cut in its own write, after the key bytes: the kind they name only.
///
/// The kinds of a later image are named like the others, so that damage to one of its records
/// does not read as damage to all the known ones.
fn suspects(data: &[u8], known: Keys) -> Keys {
    let (b0, b1, whole) = match *data {
        [] | [.., 0xFF] => return Keys::NONE,
        [b0, b1, .., last] => (b0, b1, last == TRAILER),
        // Shorter than any item this adapter writes.
        _ => return known,
    };
    let named = (0..=u8::MAX)
        .filter(|&code| code == b0 || code == b1 || whole && code & b0 & b1 == code)
        .fold(Keys::NONE, |named, code| named.union(Keys::of_code(code)));
    if whole && named == Keys::NONE {
        known
    } else {
        named
    }
}

fn key_of(code: u8) -> Option<RecordKey> {
    RecordKey::ALL.into_iter().find(|k| map_code(*k) == code)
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
/// byte never 0x00 or 0xFF), over an item's data, in two parts.
#[inline(never)]
pub(super) fn item_crc(start: &[u8], rest: &[u8]) -> u32 {
    let mut crc: u32 = 0xEEEE_EEEE;
    for byte in start.iter().chain(rest) {
        crc ^= u32::from(*byte);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RamFlash;
    use core::future::Future;
    use core::pin::pin;
    use core::task::{Context, Poll, Waker};

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        match pin!(f)
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(v) => v,
            Poll::Pending => panic!("RamFlash never pends"),
        }
    }

    /// Design D17: the guard compares data CRC and length, of every record but the stored one,
    /// a suspect excepted, and names the records that changed; addresses are not compared.
    #[test]
    fn the_guard_compares_crc_and_length_of_the_other_records() {
        use RecordKey::{Installer, System, User};
        let mut before = Newest::default();
        before.set(User, 0x1234_5601, 31, 0x100);
        before.set(Installer, 0x2345_6701, 41, 0);
        let none = Keys::NONE;
        assert_eq!(before.changed_in(&before, none, System), none);
        let mut after = before;
        after.set(User, 0x1234_5601, 31, 0x2040);
        assert_eq!(before.changed_in(&after, none, System), none, "moved");
        after.set(User, 0x1234_5602, 31, 0x2040);
        assert_eq!(
            before.changed_in(&after, none, System),
            none.with(User),
            "CRC"
        );
        assert_eq!(
            before.changed_in(&after, none, User),
            none,
            "the stored record"
        );
        assert_eq!(
            before.changed_in(&after, none.with(User), System),
            none,
            "a suspect"
        );
        let mut after = before;
        after.set(Installer, 0x2345_6701, 45, 0x2040);
        assert_eq!(
            before.changed_in(&after, none, System),
            none.with(Installer),
            "length"
        );
        let mut after = before;
        after.set(Installer, 0, 0, 0);
        assert_eq!(
            before.changed_in(&after, none, System),
            none.with(Installer),
            "lost"
        );
        let mut after = before;
        after.set(System, 0x3456_7801, 20, 0x2040);
        assert_eq!(
            before.changed_in(&after, none, User),
            none.with(System),
            "appeared"
        );
    }

    /// Design D17: the item the guard neutralizes is the one the walk found, never one a `put`
    /// recorded without its address, nor a missing one.
    #[test]
    fn only_an_item_found_by_the_walk_can_be_neutralized() {
        let mut table = Newest::default();
        table.set(RecordKey::User, 0x1234_5601, 31, 0x2040);
        table.set(RecordKey::System, 0x2345_6701, 41, 0);
        let at = |t: Option<Torn>| match t {
            Some(Torn::Data { at, length }) => Some((at, length)),
            _ => None,
        };
        assert_eq!(at(table.item(RecordKey::User)), Some((0x2040, 31)));
        assert_eq!(at(table.item(RecordKey::System)), None);
        assert_eq!(at(table.item(RecordKey::Installer)), None);
    }

    const LEN: u32 = 5 * crate::FLASH_SECTOR as u32;

    /// The newest item of a map whose items all sit on page 0: its address.
    fn last_item(bytes: &[u8]) -> usize {
        let (mut at, mut last) = (crate::FLASH_WORD, 0);
        while bytes[at..at + HEADER_LEN].iter().any(|&b| b != 0xFF) {
            let len = usize::from(u16::from_le_bytes([bytes[at + 4], bytes[at + 5]]));
            last = at;
            at += HEADER_LEN + len.next_multiple_of(crate::FLASH_WORD);
        }
        last
    }

    /// Design D17: the reference a write keeps across its `put`s (tombstones for the records
    /// without an item, poisons for the suspects, then the store) is what the check reads after
    /// them.
    #[test]
    fn the_reference_follows_poisons_and_tombstones() {
        let mut map =
            RecordMap::new(RamFlash::new(alloc::vec![0xFF; LEN as usize]), 0..LEN).unwrap();
        // A blank map: four tombstones, then the installer record.
        let newest = block_on(map.write_records(RecordKey::Installer, &[0x22; 40])).unwrap();
        map.clear_cache();
        let mut after = Newest::default();
        block_on(map.check(Some(&mut after))).ok().unwrap();
        assert_eq!(newest, after);
        // The user record damaged after it was written: a poison, then the store.
        block_on(map.store(RecordKey::User, &[0x11; 30])).unwrap();
        let at = last_item(map.flash().bytes());
        map.flash().bytes_mut()[at + HEADER_LEN + 3] ^= 0x10;
        map.clear_cache();
        let newest = block_on(map.write_records(RecordKey::System, &[0x33; 20])).unwrap();
        map.clear_cache();
        let mut after = Newest::default();
        let survey = block_on(map.check(Some(&mut after))).ok().unwrap();
        assert_eq!(survey.suspects, Keys::NONE);
        assert_eq!(newest, after);
        assert_ne!(newest.get(RecordKey::User), Some((0, 0)));
    }

    /// The bytes a program of `target` over erased flash can leave when cut: its 0 bits
    /// partly cleared, its 1 bits still set.
    fn partly(target: u8) -> impl Iterator<Item = u8> {
        (0..=255u8).filter(move |b| b & target == target)
    }

    /// Review of 2.3: a cut in a small item's last word. The trailer is written alone, after
    /// the key bytes, so whatever it holds, a damaged item names at most its own key. With the
    /// old layout (key bytes and trailer in one word), `0b 0b 7f` named User, Credentials and
    /// Provisioning and `0f 0f 01` every key: key bytes partly written name no key now.
    #[test]
    fn a_partly_written_trailer_names_at_most_the_key_bytes_key() {
        for (i, &code) in CODES.iter().enumerate() {
            for b0 in partly(code) {
                for b1 in partly(code) {
                    for t in 0x01..0xFFu8 {
                        let named = named_codes(&[b0, b1, PAD, PAD, t], &CODES);
                        assert!(
                            named == NONE_NAMED || named == only(i),
                            "{b0:02x} {b1:02x} {t:02x}: {named:?}"
                        );
                    }
                }
            }
            assert_eq!(named_codes(&[code, code, PAD, PAD, 0x7F], &CODES), only(i));
        }
        for key in RecordKey::ALL {
            let code = map_code(key);
            assert_eq!(
                suspects(&[code, code, PAD, PAD, 0x7F], Keys::all()),
                Keys::NONE.with(key)
            );
        }
        assert_eq!(suspects(&[0x0B, 0x0B, PAD, 0x7F], Keys::all()), Keys::NONE);
        assert_eq!(suspects(&[0x0F, 0x0F, PAD, 0x01], Keys::all()), Keys::NONE);
    }

    /// Damage after a write (trailer whole) keeps the broad rule; a cut store (trailer
    /// unwritten) names nothing.
    #[test]
    fn a_whole_trailer_keeps_the_broad_rule_and_an_unwritten_one_names_nothing() {
        let user = Keys::NONE.with(RecordKey::User);
        assert_eq!(
            suspects(&[0x03, 0x07, PAD, PAD, TRAILER], Keys::all()),
            user
        );
        assert!(suspects(&[0x0B, 0x0B, PAD, PAD, TRAILER], Keys::all()).contains(RecordKey::User));
        assert_eq!(
            suspects(&[0x80, 0x80, PAD, PAD, TRAILER], Keys::all()),
            Keys::all()
        );
        assert_eq!(
            suspects(&[0x80, 0x80, PAD, PAD, 0xFF], Keys::all()),
            Keys::NONE
        );
    }

    /// The codes in use, the optional kinds last (m2-mqtt-client task 0.4, A8): every damage rule
    /// of the module doc that depends on the codes is proved below over all of them, each beside
    /// every other.
    const CODES: [u8; 10] = [0x03, 0x05, 0x06, 0x09, 0x0A, 0x0C, 0x11, 0x60, 0x90, 0xC0];
    const MQTT: usize = 6;
    const VEHICLE: usize = 7;
    const NONE_NAMED: [bool; CODES.len()] = [false; CODES.len()];

    /// [`suspects`], one flag per code of `codes`.
    fn named_codes<const N: usize>(data: &[u8], codes: &[u8; N]) -> [bool; N] {
        let named = suspects(data, Keys::all());
        codes.map(|code| named.common(Keys::of_code(code)) != Keys::NONE)
    }

    /// The flags [`named_codes`] returns when the item names the code at `i` alone.
    fn only(i: usize) -> [bool; CODES.len()] {
        let mut named = NONE_NAMED;
        named[i] = true;
        named
    }

    #[test]
    fn the_table_is_the_codes_in_use() {
        assert_eq!(CODES, RecordKey::ALL.map(map_code));
    }

    /// The codes that a later image may use: every other one of the scheme.
    fn free_codes() -> impl Iterator<Item = u8> {
        (0..=0xFFu8).filter(|c| c.count_ones() == 2 && !CODES.contains(c))
    }

    /// A set tells the 28 codes of the scheme apart, and holds no other byte.
    #[test]
    fn a_set_holds_each_of_the_28_codes_apart() {
        let codes: alloc::vec::Vec<u8> = CODES.into_iter().chain(free_codes()).collect();
        assert_eq!(codes.len(), 28);
        for &c in &codes {
            assert_ne!(Keys::of_code(c), Keys::NONE, "{c:02x}");
            for &d in &codes {
                assert_eq!(Keys::of_code(c) == Keys::of_code(d), c == d);
            }
        }
        let union = codes
            .iter()
            .fold(Keys::NONE, |k, &c| k.union(Keys::of_code(c)));
        assert_eq!(union, Keys::EVERY_CODE);
        for byte in (0..=0xFFu8).filter(|b| b.count_ones() != 2) {
            assert_eq!(Keys::of_code(byte), Keys::NONE, "{byte:02x}");
        }
    }

    /// m6-github-update 2.8: an image that knows fewer kinds judges damage to those it knows as the
    /// image that knows them all.
    #[test]
    fn an_image_with_fewer_kinds_names_the_same_ones() {
        for known in 1..RecordKey::ALL.len() {
            let known = Keys::of(&RecordKey::ALL[..known]);
            for b0 in 0..=0xFFu8 {
                for b1 in 0..=0xFFu8 {
                    for t in [TRAILER, 0x7F, 0xFF] {
                        let data = [b0, b1, PAD, PAD, t];
                        assert_eq!(
                            suspects(&data, known).common(known),
                            suspects(&data, Keys::all()).common(known),
                            "{b0:02x} {b1:02x} {t:02x}"
                        );
                    }
                }
            }
        }
    }

    /// m6-github-update 2.8: one damaged key byte of a record of a later image names no kind of
    /// this one, unless that byte became its code; nor do bits set in both, but for the codes that
    /// both then hold.
    #[test]
    fn damage_to_a_record_of_a_later_image_names_no_other_kind() {
        let all = Keys::all();
        for c in free_codes() {
            for byte in 0..=0xFFu8 {
                let became = Keys::of_code(byte).common(all);
                for t in 0..=0xFEu8 {
                    for data in [[byte, c, PAD, PAD, t], [c, byte, PAD, PAD, t]] {
                        assert_eq!(suspects(&data, all).common(all), became, "{data:02x?}");
                    }
                }
            }
            for b0 in partly(c) {
                for b1 in partly(c) {
                    for key in suspects(&[b0, b1, PAD, PAD, TRAILER], all).iter() {
                        let code = map_code(key);
                        assert_eq!(code & b0 & b1, code, "{b0:02x} {b1:02x}");
                    }
                }
            }
        }
    }

    /// The scheme (module doc, `map_code`): two of eight bits set, so no code's bits hold
    /// another's, and no code is a pad, trailer, poison or erased byte.
    #[test]
    fn every_code_has_two_of_eight_bits_and_none_holds_another() {
        for (i, &c) in CODES.iter().enumerate() {
            assert_eq!(c.count_ones(), 2, "{c:02x}");
            assert!(![PAD, TRAILER, POISON, 0xFF].contains(&c), "{c:02x}");
            for (j, &d) in CODES.iter().enumerate() {
                assert!(i == j || c & d != c, "{c:02x} holds {d:02x}");
            }
        }
    }

    /// "One damaged byte is no code": a key byte with one bit flipped is no record's code.
    #[test]
    fn one_bit_flipped_in_a_code_is_no_code() {
        for c in CODES {
            for bit in 0..8 {
                let flipped = c ^ 1 << bit;
                assert!(!CODES.contains(&flipped), "{c:02x} -> {flipped:02x}");
            }
        }
    }

    /// One key byte with one bit flipped, the other intact: the item names its own record and
    /// no other, the trailer whole (damage after the write) or partly written (a cut).
    #[test]
    fn one_bit_flipped_in_one_key_byte_names_its_record_only() {
        for (i, &c) in CODES.iter().enumerate() {
            for bit in 0..8 {
                let flipped = c ^ 1 << bit;
                for t in 0x00..0xFFu8 {
                    for data in [[flipped, c, PAD, PAD, t], [c, flipped, PAD, PAD, t]] {
                        assert_eq!(named_codes(&data, &CODES), only(i), "{data:02x?}");
                    }
                }
            }
        }
    }

    /// One bit flipped in each key byte, the trailer whole: the item still names its record.
    /// A cleared bit leaves no code's bits in that byte: every record is named.
    #[test]
    fn one_bit_flipped_in_each_key_byte_still_names_its_record() {
        for (i, &c) in CODES.iter().enumerate() {
            for bit0 in 0..8 {
                for bit1 in 0..8 {
                    let (b0, b1) = (c ^ 1 << bit0, c ^ 1 << bit1);
                    let named = named_codes(&[b0, b1, PAD, PAD, TRAILER], &CODES);
                    assert!(named[i], "{c:02x}: {b0:02x} {b1:02x}");
                    if b0 & c != c || b1 & c != c {
                        assert_eq!(named, [true; CODES.len()], "{c:02x}: {b0:02x} {b1:02x}");
                    }
                }
            }
        }
    }

    /// Bits set in both key bytes (bit rot that only sets bits), the trailer whole: the item
    /// names its record, plus exactly the records whose code bits both bytes hold. The
    /// MQTT code (0x11) is the case task 0.4 asks for; every other code is checked beside it.
    #[test]
    fn bits_set_in_both_key_bytes_name_their_record_and_the_codes_they_hold() {
        for (i, &c) in CODES.iter().enumerate() {
            // The bytes with every bit of the code set: what damage that only sets bits leaves.
            for b0 in partly(c) {
                for b1 in partly(c) {
                    let named = named_codes(&[b0, b1, PAD, PAD, TRAILER], &CODES);
                    assert!(named[i], "{c:02x}: {b0:02x} {b1:02x}");
                    for (j, &d) in CODES.iter().enumerate() {
                        let held = d & b0 & b1 == d;
                        assert_eq!(named[j], held, "{c:02x}: {b0:02x} {b1:02x} {d:02x}");
                    }
                }
            }
        }
        // An MQTT item's key bytes 0x11 damaged to 0x13 and 0x31: MQTT alone (0x03 and 0x30
        // are each held by one byte only).
        let named = named_codes(&[0x13, 0x31, PAD, PAD, TRAILER], &CODES);
        assert_eq!(named, only(MQTT));
        // A user item's 0x03 damaged to 0x13 twice: User and MQTT.
        let named = named_codes(&[0x13, 0x13, PAD, PAD, TRAILER], &CODES);
        assert_eq!(named, core::array::from_fn(|i| i == 0 || i == MQTT));
        // One more bit in both key bytes of a vehicle item: it names no other record, but for the
        // one that completes the code of the input token, which then reads as unreadable.
        for bit in 0..8 {
            let b = CODES[VEHICLE] | 1 << bit;
            let named = named_codes(&[b, b, PAD, PAD, TRAILER], &CODES);
            let token = |i| b == 0xE0 && CODES[i] == 0xC0;
            let expected = core::array::from_fn(|i| i == VEHICLE || token(i));
            assert_eq!(named, expected, "{b:02x}");
        }
    }

    /// The set tells every kind from every other.
    #[test]
    fn a_set_holds_each_kind_apart() {
        for key in RecordKey::ALL {
            let one = Keys::NONE.with(key);
            for other in RecordKey::ALL {
                assert_eq!(one.contains(other), other == key, "{key:?} {other:?}");
            }
            assert!(!Keys::all().minus(one).contains(key));
            assert_eq!(Keys::all().minus(one).with(key), Keys::all());
        }
    }

    /// A store cut before its last byte (0xFF) names no record, whatever its key bytes.
    #[test]
    fn a_torn_item_names_no_record_whatever_its_key_bytes() {
        for b0 in 0..=0xFFu8 {
            for b1 in 0..=0xFFu8 {
                let named = named_codes(&[b0, b1, PAD, PAD, 0xFF], &CODES);
                assert_eq!(named, NONE_NAMED, "{b0:02x} {b1:02x}");
            }
        }
    }
}
