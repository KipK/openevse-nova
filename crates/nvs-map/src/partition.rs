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

use crate::FLASH_SECTOR;

/// Flash offset of the partition table.
pub const PARTITION_TABLE_OFFSET: u32 = 0x8000;
/// Bytes of the table to read (ESP-IDF's maximum).
pub const PARTITION_TABLE_LEN: usize = 0xC00;

const ENTRY_LEN: usize = 32;
const ENTRY_MAGIC: u16 = 0x50AA;
const TYPE_DATA: u8 = 0x01;
const SUBTYPE_NVS: u8 = 0x02;
/// Nothing may be erased below the end of the table's sector.
const FIRST_DATA_OFFSET: u32 = PARTITION_TABLE_OFFSET + FLASH_SECTOR as u32;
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
