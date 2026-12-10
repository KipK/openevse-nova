//! Where the `nvs` partition is, from a partition table: the CSV the build uses
//! (`partitions/*.csv`) or the binary table read from flash (`espflash read-flash 0x8000 0xC00`).
use nvs_map::{find_nvs, NvsLookupError};
use std::format;
use std::prelude::v1::*;

/// `(offset, size)` of the `nvs` partition.
pub fn nvs_location(table: &[u8]) -> Result<(u32, u32), String> {
    if table.starts_with(&[0xAA, 0x50]) {
        let p = find_nvs(table).map_err(|e| match e {
            NvsLookupError::Missing => "no usable nvs partition in the table".to_string(),
            NvsLookupError::Unusable { offset, size } => {
                format!("nvs partition at {offset:#x} size {size:#x} cannot hold the map")
            }
        })?;
        return Ok((p.offset, p.size));
    }
    let text =
        std::str::from_utf8(table).map_err(|_| "partition table is neither CSV nor binary")?;
    for line in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let f: Vec<&str> = line.split(',').map(str::trim).collect();
        if f.len() >= 5 && f[0] == "nvs" && f[1] == "data" {
            let num = |s: &str| {
                s.strip_prefix("0x")
                    .map_or_else(|| s.parse(), |h| u32::from_str_radix(h, 16))
                    .map_err(|_| format!("bad number {s:?} in the nvs row"))
            };
            return Ok((num(f[3])?, num(f[4])?));
        }
    }
    Err("no nvs row in the partition table".into())
}
