//! `nvs` lookup in the partition table (change `m1-firmware-integration`, task 2.3, spec
//! `config-storage` "Records live in the nvs partition found at boot"). L1.
//!
//! Oracle: tables converted from the repository's CSV files by `espflash partition-table
//! --to-binary` (espflash 4.7.0), stored in `tests/golden/`.
use nvs_map::{find_nvs, NvsLookupError, NvsPartition, PARTITION_TABLE_LEN};
use proptest::prelude::*;

const MIN_SPIFFS: &[u8] = include_bytes!("golden/min_spiffs.bin");
const OPENEVSE_16MB: &[u8] = include_bytes!("golden/openevse_16mb.bin");

fn entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..2].copy_from_slice(&0x50AAu16.to_le_bytes());
    e[2] = kind;
    e[3] = subtype;
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e[12..15].copy_from_slice(b"nvs");
    e
}

fn table(entries: &[[u8; 32]]) -> Vec<u8> {
    let mut t = vec![0xFF; PARTITION_TABLE_LEN];
    for (i, e) in entries.iter().enumerate() {
        t[i * 32..i * 32 + 32].copy_from_slice(e);
    }
    t
}

#[test]
fn the_shipped_tables_put_nvs_at_0x9000() {
    let expected = NvsPartition {
        offset: 0x9000,
        size: 0x5000,
    };
    assert_eq!(find_nvs(MIN_SPIFFS), Ok(expected));
    assert_eq!(find_nvs(OPENEVSE_16MB), Ok(expected));
    assert_eq!(expected.range(), 0x9000..0xE000);
    assert_eq!(expected.sectors(), 5);
}

#[test]
fn scenario_repartitioned_unit() {
    let t = table(&[
        entry(0x01, 0x00, 0xE000, 0x2000),  // otadata
        entry(0x00, 0x10, 0x10000, 0x1000), // app
        entry(0x01, 0x02, 0x3C0000, 0x6000),
    ]);
    assert_eq!(
        find_nvs(&t),
        Ok(NvsPartition {
            offset: 0x3C0000,
            size: 0x6000
        })
    );
}

#[test]
fn scenario_no_nvs_partition() {
    let without = table(&[
        entry(0x01, 0x00, 0xE000, 0x2000),
        entry(0x01, 0x82, 0x3D0000, 0x20000),
    ]);
    assert_eq!(find_nvs(&without), Err(NvsLookupError::Missing));
    assert_eq!(
        find_nvs(&[0xFF; PARTITION_TABLE_LEN]),
        Err(NvsLookupError::Missing)
    );
    assert_eq!(find_nvs(&[]), Err(NvsLookupError::Missing));
}

#[test]
fn entries_after_the_end_of_the_table_are_ignored() {
    let mut t = table(&[entry(0x01, 0x00, 0xE000, 0x2000)]);
    // The MD5 entry ends the list; an nvs entry after it is not part of the table.
    t[32..34].copy_from_slice(&[0xEB, 0xEB]);
    t[64..96].copy_from_slice(&entry(0x01, 0x02, 0x9000, 0x5000));
    assert_eq!(find_nvs(&t), Err(NvsLookupError::Missing));
}

#[test]
fn the_first_nvs_entry_wins_and_must_be_usable() {
    let bad = |offset, size| {
        let t = table(&[
            entry(0x01, 0x02, offset, size),
            entry(0x01, 0x02, 0x9000, 0x5000),
        ]);
        find_nvs(&t)
    };
    for (offset, size) in [
        (0x9100, 0x5000),      // not sector-aligned
        (0x9000, 0x5100),      // size not whole sectors
        (0x9000, 0x1000),      // one sector: the map needs two
        (0x8000, 0x5000),      // over the partition table
        (0x0, 0x5000),         // over the bootloader
        (0xFFFF_F000, 0x2000), // past the address space
    ] {
        assert_eq!(
            bad(offset, size),
            Err(NvsLookupError::Unusable { offset, size })
        );
    }
}

proptest! {
    #[test]
    fn any_bytes_give_a_verdict(bytes in prop::collection::vec(any::<u8>(), 0..4000)) {
        if let Ok(p) = find_nvs(&bytes) {
            prop_assert!(p.offset >= 0x9000 && p.size >= 0x2000);
            prop_assert!(p.offset.checked_add(p.size).is_some());
        }
    }
}
