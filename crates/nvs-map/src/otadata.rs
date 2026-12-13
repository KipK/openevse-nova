//! The OTA data partition (`otadata`) and the app slots, only as far as confirming the running
//! image (change `m1-firmware-integration`, design D9 "Image validity", task 6.3).
//!
//! Layout (ESP-IDF `esp_ota_select_entry_t`, "Over The Air Updates" guide): two 32-byte entries,
//! one at the start of each of the two 4 KiB sectors of `otadata`: `ota_seq u32 LE | seq_label
//! [u8; 20] | ota_state u32 LE | crc u32 LE`, the CRC over the four bytes of `ota_seq` alone.
//! The boot slot is `ota_(seq - 1) mod n` for the entry with the highest valid sequence, `n`
//! the number of `ota_N` app partitions. Parsed here, with the bytes read through the firmware's
//! parked flash, rather than with `esp-bootloader-esp-idf`, whose reader copies through a 4 KiB
//! stack buffer and a 3 KB table (design D14).
//!
//! Self-mark (change `m1-ota`, design D7): a switch writes the new entry with state `Undefined`;
//! the booting image writes `Invalid` over that word in place and `Valid` at the healthy mark,
//! both by clearing bits (no erase), so the bootloader, which skips `Invalid` entries whether or
//! not it supports rollback, boots the previous image after any crash in between. See
//! [`OtaLayout::standing`] and [`Standing`].
//!
//! Everything is total: any bytes give a verdict, never a panic.

use crate::partition::{ENTRY_LEN, ENTRY_MAGIC, FIRST_DATA_OFFSET};
use crate::FLASH_SECTOR;

/// Bytes of one `otadata` entry.
pub const OTA_ENTRY_LEN: usize = 32;
/// `otadata` is two sectors, one entry in each.
pub const OTADATA_SIZE: u32 = 2 * FLASH_SECTOR as u32;
/// ESP-IDF allows `ota_0` to `ota_15`.
pub const MAX_OTA_SLOTS: usize = 16;

const TYPE_APP: u8 = 0x00;
const TYPE_DATA: u8 = 0x01;
const SUBTYPE_OTA_DATA: u8 = 0x00;
const SUBTYPE_OTA_FIRST: u8 = 0x10;
const SUBTYPE_FACTORY: u8 = 0x00;
const SUBTYPE_TEST: u8 = 0x20;
const SEQ_BLANK: u32 = u32::MAX;
const STATE_AT: usize = 24;

/// What the bootloader and the application say about an image (`esp_ota_img_states_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageState {
    New,
    PendingVerify,
    Valid,
    Invalid,
    Aborted,
    /// `0xFFFFFFFF`: a bootloader without rollback support leaves it, nothing to confirm.
    Undefined,
    Unknown(u32),
}

impl ImageState {
    pub fn from_raw(raw: u32) -> Self {
        match raw {
            0 => ImageState::New,
            1 => ImageState::PendingVerify,
            2 => ImageState::Valid,
            3 => ImageState::Invalid,
            4 => ImageState::Aborted,
            u32::MAX => ImageState::Undefined,
            other => ImageState::Unknown(other),
        }
    }

    /// The states in which the image awaits the application's confirmation.
    pub fn awaits_confirmation(self) -> bool {
        matches!(self, ImageState::New | ImageState::PendingVerify)
    }
}

const STATE_VALID: u32 = 2;
const STATE_INVALID: u32 = 3;
const STATE_UNDEFINED: u32 = u32::MAX;
/// Offset of the state word in an entry (and from the start of its sector).
pub const STATE_OFFSET: usize = STATE_AT;

/// CRC-32 of `seq`'s four little-endian bytes as ESP-IDF computes it
/// (`esp_rom_crc32_le(UINT32_MAX, &seq, 4)`: reflected polynomial 0xEDB88320, register started
/// at 0, result complemented; the ROM function complements the start value `UINT32_MAX`).
pub fn seq_crc(seq: u32) -> u32 {
    let mut reg = 0u32;
    for byte in seq.to_le_bytes() {
        reg ^= u32::from(byte);
        for _ in 0..8 {
            reg = (reg >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(reg & 1));
        }
    }
    !reg
}

fn word(raw: &[u8; OTA_ENTRY_LEN], at: usize) -> u32 {
    u32::from_le_bytes([raw[at], raw[at + 1], raw[at + 2], raw[at + 3]])
}

/// The sequence of an entry whose CRC holds, whatever its state (an `Invalid` or `Aborted` entry
/// included, which the bootloader skips); `None` when blank or torn.
fn crc_good_seq(raw: &[u8; OTA_ENTRY_LEN]) -> Option<u32> {
    let seq = word(raw, 0);
    (seq != SEQ_BLANK && word(raw, 28) == seq_crc(seq)).then_some(seq)
}

/// A bootloader-valid entry. ESP-IDF v4.4 (`bootloader_common_ota_select_invalid`, then the CRC
/// check of `select_valid`) rejects a sequence of `0xFFFFFFFF`, a state `Invalid` (3) or
/// `Aborted` (4), and a CRC that does not match the sequence; `get_active_otadata` picks among
/// the valid ones only. `Undefined` (`0xFFFFFFFF`) and unknown state values stay valid. The
/// v5.x bootloader of the 16 MB units is to be confirmed in task 9.6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OtaEntry {
    pub seq: u32,
    pub state: ImageState,
}

pub fn parse_entry(raw: &[u8; OTA_ENTRY_LEN]) -> Option<OtaEntry> {
    let seq = word(raw, 0);
    let state = ImageState::from_raw(word(raw, STATE_AT));
    let rejected = matches!(state, ImageState::Invalid | ImageState::Aborted);
    (seq != SEQ_BLANK && !rejected && word(raw, 28) == seq_crc(seq))
        .then_some(OtaEntry { seq, state })
}

/// The entry the bootloader boots by: the higher valid sequence. An entry that is not valid
/// (blank, torn, bad CRC, state `Invalid` or `Aborted`) is ignored, never fatal. On equal sequences sector 0 wins, as in
/// ESP-IDF. Returns the sector (0 or 1) and the entry.
pub fn active_entry(sectors: [Option<OtaEntry>; 2]) -> Option<(usize, OtaEntry)> {
    match sectors {
        [None, None] => None,
        [Some(entry), None] => Some((0, entry)),
        [None, Some(entry)] => Some((1, entry)),
        [Some(first), Some(second)] => Some(if second.seq > first.seq {
            (1, second)
        } else {
            (0, first)
        }),
    }
}

/// `raw` with its state set to valid, everything else (sequence, label, CRC) as it was; `None`
/// when the entry is not valid or its state does not await confirmation.
pub fn confirmed(raw: &[u8; OTA_ENTRY_LEN]) -> Option<[u8; OTA_ENTRY_LEN]> {
    parse_entry(raw).filter(|e| e.state.awaits_confirmation())?;
    let mut out = *raw;
    out[STATE_AT..STATE_AT + 4].copy_from_slice(&STATE_VALID.to_le_bytes());
    Some(out)
}

/// Why the table has no usable OTA layout. Nothing is then confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtaLayoutError {
    /// No `otadata` partition, or fewer than two `ota_N` app partitions: not an OTA unit.
    NotOta,
    /// The `otadata` entry is not two sector-aligned sectors clear of the table.
    Unusable { offset: u32, size: u32 },
}

/// Reads the partition table one 32-byte entry at a time (no table buffer): feed every entry
/// from [`crate::PARTITION_TABLE_OFFSET`] to [`OtaScan::add`] until it returns `false`.
#[derive(Clone, Copy, Debug, Default)]
pub struct OtaScan {
    otadata: Option<(u32, u32)>,
    /// Offset and size of each `ota_N` partition.
    slots: [Option<(u32, u32)>; MAX_OTA_SLOTS],
    count: usize,
    /// A `factory` or `test` app partition: the bootloader's default when no entry is valid.
    factory: bool,
}

impl OtaScan {
    pub const fn new() -> Self {
        OtaScan {
            otadata: None,
            slots: [None; MAX_OTA_SLOTS],
            count: 0,
            factory: false,
        }
    }

    /// One table entry; `false` at the end of the table (the first entry with another magic).
    pub fn add(&mut self, entry: &[u8; ENTRY_LEN]) -> bool {
        if u16::from_le_bytes([entry[0], entry[1]]) != ENTRY_MAGIC {
            return false;
        }
        let at =
            |i: usize| u32::from_le_bytes([entry[i], entry[i + 1], entry[i + 2], entry[i + 3]]);
        let (kind, subtype) = (entry[2], entry[3]);
        if kind == TYPE_DATA && subtype == SUBTYPE_OTA_DATA {
            // The first one counts, as for `find_nvs`.
            self.otadata.get_or_insert((at(4), at(8)));
        } else if kind == TYPE_APP && matches!(subtype, SUBTYPE_FACTORY | SUBTYPE_TEST) {
            self.factory = true;
        } else if kind == TYPE_APP && (SUBTYPE_OTA_FIRST..SUBTYPE_OTA_FIRST + 16).contains(&subtype)
        {
            let slot = &mut self.slots[usize::from(subtype - SUBTYPE_OTA_FIRST)];
            if slot.is_none() {
                *slot = Some((at(4), at(8)));
                self.count += 1;
            }
        }
        true
    }

    pub fn layout(&self) -> Result<OtaLayout, OtaLayoutError> {
        let Some((offset, size)) = self.otadata.filter(|_| self.count >= 2) else {
            return Err(OtaLayoutError::NotOta);
        };
        let clear_of_slots = |end: u32| {
            self.slots
                .iter()
                .flatten()
                .all(|&slot| !overlaps(slot, (offset, end)))
        };
        let usable = offset % FLASH_SECTOR as u32 == 0
            && size == OTADATA_SIZE
            && offset >= FIRST_DATA_OFFSET
            && offset.checked_add(size).is_some_and(clear_of_slots);
        if !usable {
            return Err(OtaLayoutError::Unusable { offset, size });
        }
        Ok(OtaLayout {
            otadata: offset,
            slots: self.slots,
            count: self.count,
            factory: self.factory,
        })
    }
}

/// Whether the partition `(offset, size)` shares a byte with `[start, end)`. A partition whose
/// range does not fit in 32 bits counts as overlapping (an unusable table). The running image's
/// offset needs no check of its own: the firmware only marks when it equals a slot's offset.
fn overlaps((offset, size): (u32, u32), (start, end): (u32, u32)) -> bool {
    offset
        .checked_add(size)
        .is_none_or(|slot_end| offset < end && start < slot_end)
}

/// Where `otadata` and the app slots are, in flash addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OtaLayout {
    otadata: u32,
    /// Offset and size of each `ota_N` partition.
    slots: [Option<(u32, u32)>; MAX_OTA_SLOTS],
    count: usize,
    factory: bool,
}

impl OtaLayout {
    /// Flash address of the entry in `sector` (0 or 1).
    pub fn entry_offset(&self, sector: usize) -> u32 {
        self.otadata + (sector as u32 % 2) * FLASH_SECTOR as u32
    }

    /// Flash address of the app partition a sequence selects: `ota_((seq - 1) mod n)`. `None`
    /// when that slot has no partition (a table with a gap in its `ota_N` numbers).
    pub fn slot_offset(&self, seq: u32) -> Option<u32> {
        let index = seq.wrapping_sub(1) % self.count as u32;
        self.slot(index as usize).map(|(at, _)| at)
    }

    /// Number of `ota_N` partitions: the `n` of `ota_((seq - 1) mod n)`.
    pub fn slot_count(&self) -> usize {
        self.count
    }

    /// Offset and size of `ota_index`, if the table has it.
    pub fn slot(&self, index: usize) -> Option<(u32, u32)> {
        self.slots.get(index).copied().flatten()
    }

    /// The `ota_N` index whose partition starts at `offset` (the running image's slot).
    pub fn slot_index_at(&self, offset: u32) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.is_some_and(|(at, _)| at == offset))
    }
}

/// What the two `otadata` sectors say as a whole. A blank `otadata` is a unit flashed without an
/// entry yet (the bootloader then runs `ota_0`): an OTA layout all the same, unlike
/// [`OtaLayoutError::NotOta`], which is a table without one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtaBoot {
    /// Both entries are erased (all 0xFF).
    Blank,
    /// The entry the bootloader boots by, and its sector.
    Active(usize, OtaEntry),
    /// Written, but no entry is valid (torn or corrupt): never treated as blank.
    Unusable,
}

/// Reads the two raw entries, as found at the start of each `otadata` sector.
pub fn boot_state(raw: &[[u8; OTA_ENTRY_LEN]; 2]) -> OtaBoot {
    match active_entry(raw.each_ref().map(parse_entry)) {
        Some((sector, entry)) => OtaBoot::Active(sector, entry),
        None if raw.iter().all(|e| e.iter().all(|&b| b == 0xFF)) => OtaBoot::Blank,
        None => OtaBoot::Unusable,
    }
}

impl OtaLayout {
    /// The slot index a sequence selects: `(seq - 1) mod n`; `None` when the table has no such slot.
    fn selected_slot(&self, seq: u32) -> Option<usize> {
        let index = (seq.wrapping_sub(1) % self.count as u32) as usize;
        self.slot(index).map(|_| index)
    }

    /// The slot the bootloader runs when no entry is valid: `ota_0`, or none we can name when the
    /// table has a `factory` or `test` partition (ESP-IDF boots that one then).
    fn default_slot(&self) -> Option<usize> {
        (!self.factory && self.slot(0).is_some()).then_some(0)
    }

    /// The slot the bootloader boots for these two entries: the active valid entry's slot
    /// (`bootloader_common_get_active_otadata`), else the default. `None`: no slot we can name.
    pub fn boot_slot(&self, raw: &[[u8; OTA_ENTRY_LEN]; 2]) -> Option<usize> {
        match active_entry(raw.each_ref().map(parse_entry)) {
            Some((_, entry)) => self.selected_slot(entry.seq),
            None => self.default_slot(),
        }
    }

    /// What the running image finds in `otadata` (the self-mark scheme of design D7).
    /// `running` is the `ota_N` index of the image executing now.
    pub fn standing(&self, raw: &[[u8; OTA_ENTRY_LEN]; 2], running: usize) -> Standing {
        // The newest entry whose CRC holds, whatever its state: an entry the image invalidated
        // itself is still its own, though the bootloader ignores it.
        let top = match (crc_good_seq(&raw[0]), crc_good_seq(&raw[1])) {
            (Some(a), Some(b)) if b > a => Some((1, b)),
            (Some(a), _) => Some((0, a)),
            (None, Some(b)) => Some((1, b)),
            (None, None) => None,
        };
        let state_of = |sector: usize| ImageState::from_raw(word(&raw[sector], STATE_AT));
        let active = active_entry(raw.each_ref().map(parse_entry));
        let top_runs = top.filter(|&(_, seq)| self.selected_slot(seq) == Some(running));
        let own = match (top_runs, active) {
            (Some((sector, seq)), _) => Some((sector, seq)),
            (None, Some((sector, entry))) if self.selected_slot(entry.seq) == Some(running) => {
                Some((sector, entry.seq))
            }
            _ => None,
        };
        // An entry newer than the one that booted, for another slot, that is dead: the update
        // that was rolled back (by this scheme or by a rollback-capable bootloader).
        // With no entry for it to follow, the running image is the default one (`no_entry`).
        let no_entry = own.is_none() && active.is_none();
        let last_update_failed = (own.is_some() || no_entry)
            && top.is_some_and(|(sector, seq)| {
                self.selected_slot(seq) != Some(running)
                    && matches!(state_of(sector), ImageState::Invalid | ImageState::Aborted)
            });
        let own = own.map(|(sector, seq)| {
            // What the bootloader would boot if this entry were invalid: the other sector's valid
            // entry, else the default.
            let other = 1 - sector;
            let fallback = match parse_entry(&raw[other]) {
                Some(e) => self.selected_slot(e.seq),
                None => self.default_slot(),
            };
            OwnEntry {
                sector,
                seq,
                state: state_of(sector),
                fallback: fallback.filter(|&slot| slot != running),
            }
        });
        Standing {
            own,
            last_update_failed,
            no_entry,
            entry_at: [self.entry_offset(0), self.entry_offset(1)],
        }
    }
}

/// The entry that selects the running slot (see [`OtaLayout::standing`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OwnEntry {
    pub sector: usize,
    pub seq: u32,
    pub state: ImageState,
    /// If this entry were invalid, the bootloader would boot this other slot (the previous image).
    pub fallback: Option<usize>,
}

/// An in-place write of one entry's 4-byte state word: a flash program that only clears bits
/// (no erase), at a 4-byte aligned address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateWrite {
    pub sector: usize,
    /// Flash address of the state word.
    pub at: u32,
    pub word: [u8; 4],
}

/// A whole entry rewritten after an erase of its sector (see [`Standing::invalidate_by_rewrite`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryRewrite {
    pub sector: usize,
    /// Flash address of the sector (and of the entry).
    pub at: u32,
    pub bytes: [u8; OTA_ENTRY_LEN],
}

/// The state a switch leaves, or that a cut inside the invalidating write left: `Undefined`, or
/// an unknown value whose bits include those of `Invalid` (a torn `0xFFFFFFFF` -> `3`; no ESP-IDF
/// state is such a value). The bootloader boots both, and `3` can be written over both by
/// clearing bits only, so both still await the invalidation and the mark (safety review 2.8,
/// item 4: treating the torn value as confirmed would have disabled the rollback).
fn unmarked(state: ImageState) -> bool {
    match state {
        ImageState::Undefined => true,
        ImageState::Unknown(raw) => raw & STATE_INVALID == STATE_INVALID,
        _ => false,
    }
}

/// What the running image does about `otadata` (design D7 "self-mark"), from [`OtaLayout::standing`].
///
/// Why the writes are in place: the state word goes `0xFFFFFFFF` -> `3` (invalid) -> `2` (valid),
/// and each step only clears bits, so no erase is needed and the CRC (over the sequence alone) is
/// unchanged. A cut inside a word write leaves some superset of the target bits: from
/// `0xFFFFFFFF` to `3` bits 0 and 1 stay set, so the word is `Undefined`, an unknown value (both
/// booted like `Undefined`) or `3`, never `4` (aborted); from `3` to `2` only bit 0 moves, so it is
/// `3` or `2`. ESP-IDF `bootloader_common_ota_select_invalid` is `seq == 0xFFFFFFFF || state == 3 ||
/// state == 4` whatever `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE` is, and `..._valid` adds the CRC.
#[derive(Clone, Copy, Debug)]
pub struct Standing {
    /// `None`: no entry selects the running slot (blank or torn `otadata`, a USB flash, or the
    /// bootloader fell back to another slot).
    pub own: Option<OwnEntry>,
    /// The running image booted by an older entry, and a newer one for the other slot is dead:
    /// the last update failed. Sticky until the next switch overwrites that entry.
    pub last_update_failed: bool,
    /// No entry the bootloader accepts and none for the running slot: blank or torn `otadata`, the
    /// default slot booted (a USB flash, or every entry dead). Nothing to mark, nothing to roll
    /// back to.
    pub no_entry: bool,
    entry_at: [u32; 2],
}

impl Standing {
    fn write(&self, own: &OwnEntry, state: u32) -> StateWrite {
        StateWrite {
            sector: own.sector,
            at: self.entry_at[own.sector] + STATE_OFFSET as u32,
            word: state.to_le_bytes(),
        }
    }

    /// Early at boot: the entry is `Undefined`, the unconfirmed state a switch leaves (or a torn
    /// invalidation of it, see [`unmarked`]), and a previous image would boot if it were invalid.
    /// Write `Invalid` over it, so a crash or a power cut before the healthy mark boots the
    /// previous image. `fallback_bootable` is asked about the
    /// slot that would boot (the firmware checks its image header); a `false` answer means no write.
    /// `New` and `PendingVerify` (a rollback-capable bootloader's own states) cannot be changed in
    /// place: they are left to that bootloader.
    pub fn invalidate(&self, fallback_bootable: impl FnOnce(usize) -> bool) -> Option<StateWrite> {
        let own = self.own.as_ref()?;
        let slot = own.fallback.filter(|_| unmarked(own.state))?;
        fallback_bootable(slot).then(|| self.write(own, STATE_INVALID))
    }

    /// Early at boot, the entry is `New`: a bootloader with no rollback left it so (one with rollback
    /// turns `New` into `PendingVerify` before the image runs), typically after an upstream
    /// `/update` built with `CONFIG_APP_ROLLBACK_ENABLE`. `0` cannot become `3` in place, so the
    /// entry is rewritten with state `Invalid`: one sector erase and one 32-byte write, which the
    /// healthy mark later makes `Valid` in place, so the update still costs one erase in all. A cut
    /// inside the erase or the write leaves the old entry (the new image boots) or an entry that
    /// fails its CRC (the bootloader uses the other sector: the previous image), never nothing.
    pub fn invalidate_by_rewrite(
        &self,
        raw: &[[u8; OTA_ENTRY_LEN]; 2],
        fallback_bootable: impl FnOnce(usize) -> bool,
    ) -> Option<EntryRewrite> {
        let own = self.own.as_ref()?;
        let slot = own.fallback.filter(|_| own.state == ImageState::New)?;
        if !fallback_bootable(slot) {
            return None;
        }
        let mut bytes = raw[own.sector];
        bytes[STATE_AT..STATE_AT + 4].copy_from_slice(&STATE_INVALID.to_le_bytes());
        Some(EntryRewrite {
            sector: own.sector,
            at: self.entry_at[own.sector],
            bytes,
        })
    }

    /// At the healthy mark: `Valid` over `Invalid` (the entry invalidated at boot; one bit moves)
    /// or over an `Undefined` (or torn, [`unmarked`]) one that has a fallback (the invalidation
    /// was refused or failed). Such an entry with no fallback cannot be rolled back and is left as
    /// it is.
    pub fn validate(&self) -> Option<StateWrite> {
        let own = self.own.as_ref()?;
        match own.state {
            ImageState::Invalid => true,
            state if unmarked(state) => own.fallback.is_some(),
            _ => false,
        }
        .then(|| self.write(own, STATE_VALID))
    }

    /// The entry awaits a rewrite with an erase: `New` or `PendingVerify` (`confirmed`).
    pub fn needs_rewrite(&self) -> Option<usize> {
        let own = self.own.as_ref()?;
        own.state.awaits_confirmation().then_some(own.sector)
    }

    /// The running image is confirmed, or cannot be rolled back: `Valid`, an unknown state value
    /// that is not a torn invalidation (as the bootloader boots it), no live entry at all, or an
    /// `Undefined` (or torn, [`unmarked`]) entry with no previous image to fall back to. Those with
    /// a fallback, `Invalid` (self), `New`, `PendingVerify` and an entry for another slot are not.
    pub fn confirmed(&self) -> bool {
        match &self.own {
            Some(own) => match own.state {
                state if unmarked(state) => own.fallback.is_none(),
                ImageState::Valid | ImageState::Unknown(_) => true,
                _ => false,
            },
            None => self.no_entry,
        }
    }
}

/// The entry that switches the boot to an app slot, and the `otadata` sector to write it in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchEntry {
    /// The sector to erase and write: never the one holding the active entry.
    pub sector: usize,
    pub bytes: [u8; OTA_ENTRY_LEN],
}

/// The entry that makes `ota_target` boot next (design D7): state `Undefined` (`0xFFFFFFFF`, which
/// every bootloader boots, with or without rollback support; the image invalidates and then
/// validates it in place, see [`Standing`]), the smallest sequence `s` above every entry whose CRC
/// holds, whatever its state, with `(s - 1) mod slot_count == target`, written to the sector that
/// does not hold the active entry (sector 0 when none is valid). `None`, and nothing to write,
/// when the target is not a slot or no `s` below `0xFFFF_FFFF` (the erased value) exists.
///
/// Above the CRC-good entries, not only the valid ones: [`OtaLayout::standing`] finds the running
/// image's own entry as the newest CRC-good one, so a dead entry left with a higher sequence for
/// the same slot would otherwise be taken for it (safety review 2.8, item 5).
pub fn switch_entry(
    raw: &[[u8; OTA_ENTRY_LEN]; 2],
    slot_count: usize,
    target: usize,
) -> Option<SwitchEntry> {
    let n = u64::try_from(slot_count).ok().filter(|&n| n > 0)?;
    let target = u64::try_from(target).ok().filter(|&t| t < n)?;
    let active = active_entry(raw.each_ref().map(parse_entry));
    let above = raw
        .iter()
        .filter_map(crc_good_seq)
        .map(u64::from)
        .max()
        .unwrap_or(0);
    let mut seq = above + 1;
    seq += (target + n - (seq - 1) % n) % n;
    let seq = u32::try_from(seq).ok().filter(|&s| s != SEQ_BLANK)?;
    let mut bytes = [0xFF; OTA_ENTRY_LEN];
    bytes[..4].copy_from_slice(&seq.to_le_bytes());
    bytes[STATE_AT..STATE_AT + 4].copy_from_slice(&STATE_UNDEFINED.to_le_bytes());
    bytes[28..].copy_from_slice(&seq_crc(seq).to_le_bytes());
    Some(SwitchEntry {
        sector: active.map_or(0, |(sector, _)| 1 - sector),
        bytes,
    })
}
