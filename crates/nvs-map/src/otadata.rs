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
}

impl OtaScan {
    pub const fn new() -> Self {
        OtaScan {
            otadata: None,
            slots: [None; MAX_OTA_SLOTS],
            count: 0,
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
            slots: self.slots.map(|slot| slot.map(|(at, _)| at)),
            count: self.count,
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
    slots: [Option<u32>; MAX_OTA_SLOTS],
    count: usize,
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
        self.slots.get(index as usize).copied().flatten()
    }
}
