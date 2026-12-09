//! First-boot classifier of the `nvs` partition (change `m1-firmware-integration`, design
//! D8, spec `config-storage` "Foreign data is formatted, Nova data never is").
//!
//! Nova may format the partition only when it is blank or holds the upstream firmware's
//! ESP-IDF NVS pages; anything else is treated as Nova's own (possibly damaged) data: it
//! is never formatted, it is opened as Nova's map, and the storage is read-only only if
//! that fails (design D7). A wrong "upstream" verdict would erase Nova's credentials and
//! reopen the claim, so the test is strict: every non-erased sector must carry a complete,
//! valid ESP-IDF NVS page header.
//!
//! # ESP-IDF NVS page header
//! Source: ESP-IDF programming guide, "Non-Volatile Storage Library", section "Structure of
//! a Page" (<https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/storage/nvs_flash.html>),
//! checked against the values of an image built by ESP-IDF v5.5's `nvs_partition_gen`.
//! One page is one 4096-byte flash sector; its first 32 bytes are, little endian:
//!
//! | offset | size | field |
//! |---|---|---|
//! | 0 | 4 | page state: `0xFFFFFFFF` uninitialized, `0xFFFFFFFE` active, `0xFFFFFFFC` full, `0xFFFFFFF8` freeing, `0xFFFFFFF0` corrupt |
//! | 4 | 4 | sequence number |
//! | 8 | 1 | format version: `0xFF` (version 1), `0xFE` (version 2); decremented per upgrade |
//! | 9 | 19 | unused, `0xFF` |
//! | 28 | 4 | CRC-32 over bytes 4..28 |
//!
//! The CRC is the reflected CRC-32 (polynomial `0xEDB88320`) with a zero register at start
//! and a final complement, i.e. ESP-IDF's `esp_rom_crc32_le(0xFFFFFFFF, ..)`. It is not the
//! zlib CRC the record envelope uses (register `0xFFFFFFFF` at start). Fixture: the header of
//! a page of a generated v2 image is
//! `feffffff 00000000 fe ff*19 842dbab9`.
//!
//! Deliberately stricter than ESP-IDF's own loader in one way: the state word must be one of
//! the four known written states (a non-erased sector reading `0xFFFFFFFF` as its state is
//! not accepted, ESP-IDF marks such a page corrupt), and the version must be `0xFE` or
//! `0xFF` (a smaller one is written by a newer ESP-IDF and unknown to us).

/// Size of an NVS page and of a flash sector.
pub const NVS_SECTOR_SIZE: usize = 4096;
const HEADER_LEN: usize = 32;

/// What the `nvs` partition holds, for the first-boot rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NvsContent {
    /// Every sector is erased (all `0xFF`): format freely.
    Blank,
    /// At least one sector is written and every written sector has a valid ESP-IDF NVS
    /// page header: the upstream firmware's data, safe to format.
    Upstream,
    /// Anything else, an empty partition included: Nova's own map, or damage. Not
    /// formatted: open it as Nova's map, and stay read-only only if that fails (design D7).
    Other,
}

/// Classify the partition from its sectors, in any order, each the full sector (a shorter
/// slice that is not all `0xFF` is `Other`). Pure and total: any bytes give a verdict.
pub fn classify_nvs<'a>(sectors: impl IntoIterator<Item = &'a [u8]>) -> NvsContent {
    let mut written = false;
    let mut seen = false;
    for sector in sectors {
        seen = true;
        if sector.iter().all(|&b| b == 0xFF) {
            continue;
        }
        if !has_upstream_header(sector) {
            return NvsContent::Other;
        }
        written = true;
    }
    match (seen, written) {
        (false, _) => NvsContent::Other,
        (true, false) => NvsContent::Blank,
        (true, true) => NvsContent::Upstream,
    }
}

fn has_upstream_header(sector: &[u8]) -> bool {
    if sector.len() != NVS_SECTOR_SIZE {
        return false;
    }
    let Some(header) = sector.get(..HEADER_LEN) else {
        return false;
    };
    let word = |at: usize| {
        header
            .get(at..at + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map(u32::from_le_bytes)
    };
    let (Some(state), Some(stored_crc), Some(&version), Some(covered)) =
        (word(0), word(28), header.get(8), header.get(4..28))
    else {
        return false;
    };
    let state_ok = matches!(state, 0xFFFF_FFFE | 0xFFFF_FFFC | 0xFFFF_FFF8 | 0xFFFF_FFF0);
    state_ok && matches!(version, 0xFE | 0xFF) && header_crc(covered) == stored_crc
}

/// `esp_rom_crc32_le(0xFFFFFFFF, data, len)`: zero register, reflected, final complement.
fn header_crc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}
