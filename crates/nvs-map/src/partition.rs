//! The ESP-IDF partition table, only as far as finding `nvs` (spec `config-storage`, "Records
//! live in the nvs partition found at boot").
//!
//! Layout (ESP-IDF `esp_partition_info_t`, "Partition Tables" guide): 32-byte entries from
//! 0x8000, each `magic u16 LE = 0x50AA | type u8 | subtype u8 | offset u32 LE | size u32 LE |
//! label [u8; 16] | flags u32 LE`; the list ends at the first entry with another magic (the
//! `0xEBEB` MD5 entry or erased `0xFFFF`). The bootloader checked the MD5 before starting
//! this image, so it is not checked again. Parsed here rather than with
//! `esp-bootloader-esp-idf`, whose reader copies through a 4 KiB stack buffer (design D14).

use core::ops::Range;

use crate::packs::{PACK_PLACES_MAX, PACK_PLACES_MIN};
use crate::{CertificateArea, PackArea, CERTIFICATE_SECTOR, FLASH_SECTOR};

/// Flash offset of the partition table.
pub const PARTITION_TABLE_OFFSET: u32 = 0x8000;
/// Bytes of the table to read (ESP-IDF's maximum).
pub const PARTITION_TABLE_LEN: usize = 0xC00;

pub(crate) const ENTRY_LEN: usize = 32;
pub(crate) const ENTRY_MAGIC: u16 = 0x50AA;
const TYPE_DATA: u8 = 0x01;
const SUBTYPE_NVS: u8 = 0x02;
/// Nothing may be erased below the end of the table's sector.
pub(crate) const FIRST_DATA_OFFSET: u32 = PARTITION_TABLE_OFFSET + FLASH_SECTOR as u32;
/// `sequential-storage` needs two pages at least.
const MIN_SECTORS: u32 = 2;

/// Where the `nvs` partition is, in flash addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvsPartition {
    pub offset: u32,
    pub size: u32,
}

impl NvsPartition {
    /// The flash range, `offset..offset + size` (checked not to overflow by [`find_nvs`]).
    pub fn range(&self) -> Range<u32> {
        self.offset..self.offset + self.size
    }

    /// Number of 4 KiB sectors.
    pub fn sectors(&self) -> u32 {
        self.size / FLASH_SECTOR as u32
    }
}

/// Why no usable `nvs` partition was found. Either way every record is unreadable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NvsLookupError {
    /// The table has no data partition of subtype `nvs` (or no valid entry at all).
    Missing,
    /// The first `nvs` entry cannot hold Nova's map: not sector-aligned, under two sectors,
    /// overlapping the table, or past the 32-bit address space. Never written.
    Unusable { offset: u32, size: u32 },
}

/// The first data partition of subtype `nvs` in `table` (the bytes read at
/// [`PARTITION_TABLE_OFFSET`]). Total: any bytes give a verdict.
pub fn find_nvs(table: &[u8]) -> Result<NvsPartition, NvsLookupError> {
    for entry in table.as_chunks::<ENTRY_LEN>().0 {
        let word = |at: usize| {
            u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
        };
        if u16::from_le_bytes([entry[0], entry[1]]) != ENTRY_MAGIC {
            break;
        }
        if entry[2] != TYPE_DATA || entry[3] != SUBTYPE_NVS {
            continue;
        }
        let (offset, size) = (word(4), word(8));
        let sector = FLASH_SECTOR as u32;
        let usable = offset % sector == 0
            && size % sector == 0
            && size >= MIN_SECTORS * sector
            && offset >= FIRST_DATA_OFFSET
            && offset.checked_add(size).is_some();
        return if usable {
            Ok(NvsPartition { offset, size })
        } else {
            Err(NvsLookupError::Unusable { offset, size })
        };
    }
    Err(NvsLookupError::Missing)
}

const TYPE_APP: u8 = 0x00;
const SUBTYPE_OTA_DATA: u8 = 0x00;

/// Where a flash sector belongs, for the erase counters (change `m1-firmware-integration` task
/// 7.2): the record map, the OTA state, an app slot, or anything else (the FS partition the
/// test images' flash churn erases, or no partition).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionKind {
    Nvs = 0,
    Otadata = 1,
    App = 2,
    Other = 3,
}

/// The flash ranges of [`PartitionKind`], read once from the partition table: `start..end` pairs,
/// `(0, 0)` for none, and `Copy`, so the firmware keeps it in a small static cell. `app` is the
/// span from the first byte of the lowest app partition to the end of the highest one (in both of
/// Nova's tables the app slots are contiguous; a data partition placed between two app slots
/// would count as app). Default: every sector is [`PartitionKind::Other`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlashRegions {
    nvs: (u32, u32),
    otadata: (u32, u32),
    app: (u32, u32),
}

const fn is_empty(span: (u32, u32)) -> bool {
    span.0 >= span.1
}

impl FlashRegions {
    /// Every sector [`PartitionKind::Other`] (no table read yet).
    pub const fn new() -> Self {
        FlashRegions {
            nvs: (0, 0),
            otadata: (0, 0),
            app: (0, 0),
        }
    }

    /// The first `nvs` and the first `otadata` entry, and the span of the app entries, in `table`
    /// (the bytes read at [`PARTITION_TABLE_OFFSET`]). Total: any bytes give regions; an entry
    /// whose end overflows, or of size 0, is left out.
    pub fn from_table(table: &[u8]) -> Self {
        let mut regions = FlashRegions::new();
        for entry in table.as_chunks::<ENTRY_LEN>().0 {
            if u16::from_le_bytes([entry[0], entry[1]]) != ENTRY_MAGIC {
                break;
            }
            let word = |at: usize| {
                u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
            };
            let start = word(4);
            let span = match start.checked_add(word(8)) {
                Some(end) if start < end => (start, end),
                _ => continue,
            };
            match (entry[2], entry[3]) {
                (TYPE_DATA, SUBTYPE_NVS) if is_empty(regions.nvs) => regions.nvs = span,
                (TYPE_DATA, SUBTYPE_OTA_DATA) if is_empty(regions.otadata) => {
                    regions.otadata = span
                }
                (TYPE_APP, _) if is_empty(regions.app) => regions.app = span,
                (TYPE_APP, _) => {
                    regions.app = (regions.app.0.min(span.0), regions.app.1.max(span.1))
                }
                _ => {}
            }
        }
        regions
    }

    /// The kind of the sector at flash offset `at` (`nvs` and `otadata` first).
    pub fn kind(&self, at: u32) -> PartitionKind {
        let within = |(lo, hi): (u32, u32)| lo <= at && at < hi;
        if within(self.nvs) {
            PartitionKind::Nvs
        } else if within(self.otadata) {
            PartitionKind::Otadata
        } else if within(self.app) {
            PartitionKind::App
        } else {
            PartitionKind::Other
        }
    }
}

const SUBTYPE_SPIFFS: u8 = 0x82;

/// The sectors that `ours` picks in the first data partition of subtype `spiffs` (the FS partition,
/// where Nova keeps the history and the certificate), or `None` when erasing them could touch anything else. Every check is a
/// refusal: offset and size sector-aligned, `min_sectors` at least, not below the end of the
/// table's sector, `offset + size` not overflowing and within `flash_size`, and no other table entry
/// overlapping the picked sectors (a foreign or malformed table must never aim an erase at `nvs`, an
/// app slot or the bootloader). Total: any bytes give a verdict. `ours` gets the partition's start
/// and end and stays inside it when it holds `min_sectors`.
fn find_in_spiffs(
    table: &[u8],
    flash_size: u32,
    min_sectors: u32,
    ours: &dyn Fn(u32, u32) -> Range<u32>,
) -> Option<u32> {
    let sector = FLASH_SECTOR as u32;
    let entries = table.as_chunks::<ENTRY_LEN>().0;
    let word = |entry: &[u8; ENTRY_LEN], at: usize| {
        u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
    };
    let valid = |entry: &&[u8; ENTRY_LEN]| u16::from_le_bytes([entry[0], entry[1]]) == ENTRY_MAGIC;
    let (index, entry) = entries
        .iter()
        .take_while(valid)
        .enumerate()
        .find(|(_, e)| e[2] == TYPE_DATA && e[3] == SUBTYPE_SPIFFS)?;
    let (offset, size) = (word(entry, 4), word(entry, 8));
    let end = offset.checked_add(size)?;
    if offset % sector != 0
        || size % sector != 0
        || size / sector < min_sectors
        || offset < FIRST_DATA_OFFSET
        || end > flash_size
    {
        return None;
    }
    let span = ours(offset, end);
    let overlaps_another = entries
        .iter()
        .take_while(valid)
        .enumerate()
        .filter(|(i, _)| *i != index)
        .any(|(_, other)| {
            let start = word(other, 4);
            // An entry whose end overflows is as bad as one that overlaps.
            word(other, 8)
                .checked_add(start)
                .is_none_or(|other_end| start < span.end && span.start < other_end)
        });
    (!overlaps_another).then_some(span.start)
}

/// The two sectors of the session history, from [`find_history_sectors`] only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistoryArea(pub(crate) u32);

impl HistoryArea {
    const LEN: u32 = config::HISTORY_SECTORS as u32 * FLASH_SECTOR as u32;

    /// The flash offset of sector 0 or 1.
    pub fn sector_offset(&self, sector: u8) -> u32 {
        self.0 + u32::from(sector) * FLASH_SECTOR as u32
    }

    pub fn range(&self) -> Range<u32> {
        self.0..self.0 + Self::LEN
    }
}

/// The two sectors of the session history: the first two of the `spiffs` partition, which has three
/// at least, so that its last one (the flash-churn hook's) is never one of them. Checks:
/// `find_in_spiffs`.
pub fn find_history_sectors(table: &[u8], flash_size: u32) -> Option<HistoryArea> {
    find_in_spiffs(table, flash_size, 3, &|start, _| {
        start..start + HistoryArea::LEN
    })
    .map(HistoryArea)
}

/// The sector of the broker certificate: sector 30 of the `spiffs` partition, which has one sector
/// after it at least, so that it is never the flash-churn hook's. Checks: `find_in_spiffs`.
pub fn find_certificate_sector(table: &[u8], flash_size: u32) -> Option<CertificateArea> {
    find_in_spiffs(table, flash_size, CERTIFICATE_SECTOR + 2, &|start, _| {
        let at = start + CERTIFICATE_SECTOR * FLASH_SECTOR as u32;
        at..at + FLASH_SECTOR as u32
    })
    .map(CertificateArea)
}

/// The places of the language packs in the `spiffs` partition, as many as there is room for: four
/// between the history and the certificate, the others after it. One sector at least follows them, or
/// the last place would hold the flash-churn hook's. Checks: `find_in_spiffs`; another entry over the
/// further places leaves those before it.
pub fn find_pack_area(table: &[u8], flash_size: u32) -> Option<PackArea> {
    (PACK_PLACES_MIN..=PACK_PLACES_MAX)
        .rev()
        .find_map(|places| {
            let sectors = PackArea::sectors(places);
            find_in_spiffs(table, flash_size, sectors.end + 1, &|start, _| {
                let at = |sector| start + sector * FLASH_SECTOR as u32;
                at(sectors.start)..at(sectors.end)
            })
            .map(|start| PackArea { start, places })
        })
}

/// Test images only (flash-churn hook, change `m1-firmware-integration` task 5.2): the flash offset
/// of the last sector of the `spiffs` partition. Checks: `find_in_spiffs`.
#[cfg(feature = "test-util")]
pub fn find_scratch_sector(table: &[u8], flash_size: u32) -> Option<u32> {
    find_in_spiffs(table, flash_size, 1, &|_, end| {
        end - FLASH_SECTOR as u32..end
    })
}
