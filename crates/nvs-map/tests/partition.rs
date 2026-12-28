//! `nvs` lookup in the partition table (change `m1-firmware-integration`, task 2.3, spec
//! `config-storage` "Records live in the nvs partition found at boot"). L1.
//!
//! Oracle: tables converted from the repository's CSV files by `espflash partition-table
//! --to-binary` (espflash 4.7.0), stored in `tests/golden/`.
use nvs_map::{
    find_nvs, FlashRegions, NvsLookupError, NvsPartition, PartitionKind, PARTITION_TABLE_LEN,
};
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

// --- the flash-churn scratch sector (task 5.2, safety review F1) ---------------------------------------

use nvs_map::find_scratch_sector;

const FLASH_4MB: u32 = 0x40_0000;

#[test]
fn the_shipped_tables_put_the_scratch_sector_at_the_end_of_spiffs() {
    // min_spiffs.csv: spiffs 0x3D0000 + 0x20000, so its last sector is 0x3EF000.
    assert_eq!(find_scratch_sector(MIN_SPIFFS, FLASH_4MB), Some(0x3E_F000));
    let found = find_scratch_sector(OPENEVSE_16MB, 0x100_0000).expect("spiffs in the 16 MB table");
    assert_eq!(found % 4096, 0);
    assert!(found >= 0x40_0000);
}

#[test]
fn scratch_sector_needs_the_partition_inside_the_flash() {
    let t = table(&[entry(0x01, 0x82, 0x3D0000, 0x20000)]);
    assert_eq!(find_scratch_sector(&t, FLASH_4MB), Some(0x3E_F000));
    assert_eq!(find_scratch_sector(&t, 0x3F_0000), Some(0x3E_F000));
    assert_eq!(
        find_scratch_sector(&t, 0x3E_F000),
        None,
        "ends past the flash"
    );
    assert_eq!(find_scratch_sector(&t, 0), None);
}

#[test]
fn scratch_sector_refuses_a_malformed_entry() {
    for (offset, size) in [
        (0xFFFF_F000, 0x2000), // offset + size wraps
        (0xFFFF_F000, 0xFFFF_F000),
        (0x3D0800, 0x20000), // offset not sector-aligned
        (0x3D0000, 0x20800), // size not sector-aligned
        (0x3D0000, 0),       // empty
        (0x3D0000, 0x800),   // under a sector
        (0x8000, 0x1000),    // the partition table itself
        (0x0, 0x20000),      // the bootloader
    ] {
        let t = table(&[entry(0x01, 0x82, offset, size)]);
        assert_eq!(
            find_scratch_sector(&t, FLASH_4MB),
            None,
            "{offset:#x} + {size:#x}"
        );
    }
}

#[test]
fn scratch_sector_refuses_a_sector_that_overlaps_another_entry() {
    let mut entries = vec![
        entry(0x01, 0x02, 0x9000, 0x5000),    // nvs
        entry(0x00, 0x10, 0x10000, 0x1E0000), // app0
        entry(0x01, 0x82, 0x3D0000, 0x20000),
    ];
    assert_eq!(
        find_scratch_sector(&table(&entries), FLASH_4MB),
        Some(0x3E_F000)
    );
    // Another entry covering the last sector of spiffs.
    entries.push(entry(0x00, 0x11, 0x3E_F000, 0x1000));
    assert_eq!(find_scratch_sector(&table(&entries), FLASH_4MB), None);
    // The spiffs entry itself overlapping nvs.
    let overlapping = [
        entry(0x01, 0x02, 0x9000, 0x5000),
        entry(0x01, 0x82, 0x9000, 0x5000),
    ];
    assert_eq!(find_scratch_sector(&table(&overlapping), FLASH_4MB), None);
    // Another entry whose end wraps is refused too.
    let wrapping = [
        entry(0x01, 0x82, 0x3D0000, 0x20000),
        entry(0x00, 0x10, 0xFFFF_0000, 0x2_0000),
    ];
    assert_eq!(find_scratch_sector(&table(&wrapping), FLASH_4MB), None);
}

#[test]
fn scratch_sector_has_no_partition_without_a_spiffs_entry() {
    let t = table(&[entry(0x01, 0x02, 0x9000, 0x5000)]);
    assert_eq!(find_scratch_sector(&t, FLASH_4MB), None);
    assert_eq!(find_scratch_sector(&[], FLASH_4MB), None);
    assert_eq!(
        find_scratch_sector(&[0xFF; PARTITION_TABLE_LEN], FLASH_4MB),
        None
    );
}

proptest! {
    // Any table bytes and flash size: a verdict, and an answer is always a sector-aligned sector
    // inside the flash and clear of the table's own sector.
    #[test]
    fn scratch_sector_is_total_and_in_bounds(
        bytes in proptest::collection::vec(any::<u8>(), 0..PARTITION_TABLE_LEN),
        flash_size in any::<u32>(),
    ) {
        if let Some(at) = find_scratch_sector(&bytes, flash_size) {
            prop_assert_eq!(at % 4096, 0);
            prop_assert!(at >= 0x9000);
            prop_assert!(at.checked_add(4096).is_some_and(|end| end <= flash_size));
        }
    }
}

// --- erase counters by partition (task 7.2) ---------------------------------------------------

#[test]
fn the_shipped_tables_classify_every_partition() {
    use PartitionKind::*;
    for (table, app_end, spiffs) in [
        (MIN_SPIFFS, 0x3D_0000, 0x3E_F000),
        (OPENEVSE_16MB, 0xC9_0000, 0xFE_F000),
    ] {
        let r = FlashRegions::from_table(table);
        for (at, kind) in [
            (0x0000, Other), // bootloader
            (0x8000, Other), // the table itself
            (0x9000, Nvs),
            (0xD000, Nvs),
            (0xE000, Otadata),
            (0xF000, Otadata),
            (0x1_0000, App),         // ota_0
            (app_end - 0x1000, App), // last sector of ota_1
            (app_end, Other),
            (spiffs, Other), // the flash churn's scratch sector
        ] {
            assert_eq!(r.kind(at), kind, "{at:#x}");
        }
    }
}

#[test]
fn app_regions_span_every_app_entry_in_any_order() {
    let t = table(&[
        entry(0x00, 0x11, 0x20_0000, 0x10_0000), // ota_1 first
        entry(0x01, 0x02, 0x9000, 0x5000),
        entry(0x00, 0x00, 0x1_0000, 0x10_0000), // factory
        entry(0x00, 0x10, 0x11_0000, 0xF_0000), // ota_0
    ]);
    let r = FlashRegions::from_table(&t);
    assert_eq!(r.kind(0x1_0000), PartitionKind::App);
    assert_eq!(r.kind(0x2F_F000), PartitionKind::App);
    assert_eq!(r.kind(0x30_0000), PartitionKind::Other);
    assert_eq!(r.kind(0xE000), PartitionKind::Other, "no otadata entry");
}

#[test]
fn no_table_counts_everything_as_other() {
    for t in [&[][..], &[0xFF; PARTITION_TABLE_LEN][..]] {
        let r = FlashRegions::from_table(t);
        assert_eq!(r, FlashRegions::default());
        assert_eq!(r.kind(0x9000), PartitionKind::Other);
    }
}

#[test]
fn the_first_nvs_and_otadata_entries_win_and_overflowing_entries_are_left_out() {
    let t = table(&[
        entry(0x01, 0x02, 0xFFFF_F000, 0x2000), // wraps: left out
        entry(0x01, 0x02, 0x9000, 0x5000),
        entry(0x01, 0x02, 0x40_0000, 0x5000), // a second nvs
        entry(0x01, 0x00, 0xE000, 0x2000),
        entry(0x01, 0x00, 0x50_0000, 0x2000), // a second otadata
    ]);
    let r = FlashRegions::from_table(&t);
    assert_eq!(r.kind(0x9000), PartitionKind::Nvs);
    assert_eq!(r.kind(0x40_0000), PartitionKind::Other);
    assert_eq!(r.kind(0xE000), PartitionKind::Otadata);
    assert_eq!(r.kind(0x50_0000), PartitionKind::Other);
}

proptest! {
    // Any table bytes: regions, and the first byte of a usable `nvs` (as `find_nvs` finds it)
    // counts as `nvs`.
    #[test]
    fn regions_are_total_and_agree_with_find_nvs(
        bytes in proptest::collection::vec(any::<u8>(), 0..PARTITION_TABLE_LEN),
        at in any::<u32>(),
    ) {
        let r = FlashRegions::from_table(&bytes);
        let _ = r.kind(at);
        if let Ok(nvs) = find_nvs(&bytes) {
            prop_assert_eq!(r.kind(nvs.offset), PartitionKind::Nvs);
        }
    }
}

/// One well-formed entry: data or app, a subtype `FlashRegions` reads (or another), a
/// sector-aligned offset and size inside 4 MiB.
fn any_entry() -> impl Strategy<Value = [u8; 32]> {
    (
        prop_oneof![Just(0x00u8), Just(0x01), any::<u8>()],
        prop_oneof![Just(0x00u8), Just(0x02), Just(0x10), any::<u8>()],
        0u32..0x400,
        1u32..0x40,
    )
        .prop_map(|(kind, subtype, sector, sectors)| {
            entry(kind, subtype, sector * 0x1000, sectors * 0x1000)
        })
}

proptest! {
    // Structured tables (random bytes almost never form an entry): random entries around one
    // usable `nvs` entry. Whenever `find_nvs` finds the partition, its first and last bytes count
    // as `nvs`; the start of every app entry is inside the app span (or a data partition), never
    // `other`.
    #[test]
    fn structured_tables_agree_with_find_nvs(
        before in proptest::collection::vec(any_entry(), 0..4),
        after in proptest::collection::vec(any_entry(), 0..4),
        nvs_sector in 0u32..0x400,
        nvs_sectors in 3u32..0x10,
    ) {
        let nvs = entry(0x01, 0x02, nvs_sector * 0x1000, nvs_sectors * 0x1000);
        let entries: Vec<[u8; 32]> = before.iter().chain([&nvs]).chain(&after).copied().collect();
        let t = table(&entries);
        let r = FlashRegions::from_table(&t);
        if let Ok(found) = find_nvs(&t) {
            prop_assert_eq!(r.kind(found.offset), PartitionKind::Nvs);
            prop_assert_eq!(r.kind(found.offset + found.size - 1), PartitionKind::Nvs);
        }
        for e in &entries {
            let offset = u32::from_le_bytes([e[4], e[5], e[6], e[7]]);
            if e[2] == 0x00 {
                prop_assert_ne!(r.kind(offset), PartitionKind::Other);
            }
        }
    }
}

// --- the two sectors of the session history (m4-session-history D3) -------------------------------

use nvs_map::find_history_sectors;

fn history(table: &[u8], flash_size: u32) -> Option<std::ops::Range<u32>> {
    find_history_sectors(table, flash_size).map(|a| a.range())
}

#[test]
fn the_shipped_tables_put_the_history_at_the_start_of_spiffs() {
    assert_eq!(history(MIN_SPIFFS, FLASH_4MB), Some(0x3D_0000..0x3D_2000));
    assert_eq!(
        history(OPENEVSE_16MB, 0x100_0000),
        Some(0xC9_0000..0xC9_2000)
    );
    let area = find_history_sectors(MIN_SPIFFS, FLASH_4MB).expect("spiffs in the 4 MB table");
    assert_eq!(area.sector_offset(0), 0x3D_0000);
    assert_eq!(area.sector_offset(1), 0x3D_1000);
}

#[test]
fn history_needs_a_spiffs_partition_of_three_sectors() {
    let sized = |size| history(&table(&[entry(0x01, 0x82, 0x3D0000, size)]), FLASH_4MB);
    for size in [0, 0x800, 0x1000, 0x2000, 0x2800] {
        assert_eq!(sized(size), None, "{size:#x}");
    }
    assert_eq!(sized(0x3000), Some(0x3D_0000..0x3D_2000));
    assert_eq!(
        history(&table(&[entry(0x01, 0x02, 0x9000, 0x5000)]), FLASH_4MB),
        None,
        "no spiffs partition"
    );
    assert_eq!(history(&[], FLASH_4MB), None);
}

#[test]
fn history_refuses_a_malformed_or_out_of_flash_partition() {
    for (offset, size) in [
        (0xFFFF_F000, 0x3000), // offset + size wraps
        (0x3D0800, 0x20000),   // offset not sector-aligned
        (0x3D0000, 0x20800),   // size not sector-aligned
        (0x8000, 0x20000),     // the partition table itself
        (0x0, 0x20000),        // the bootloader
    ] {
        let t = table(&[entry(0x01, 0x82, offset, size)]);
        assert_eq!(history(&t, FLASH_4MB), None, "{offset:#x} + {size:#x}");
    }
    let t = table(&[entry(0x01, 0x82, 0x3D0000, 0x20000)]);
    assert_eq!(history(&t, 0x3F_0000), Some(0x3D_0000..0x3D_2000));
    assert_eq!(history(&t, 0x3E_F000), None, "ends past the flash");
    assert_eq!(history(&t, 0), None);
}

#[test]
fn history_refuses_either_sector_overlapped_by_another_entry() {
    let with = |offset, size| {
        let t = table(&[
            entry(0x01, 0x82, 0x3D0000, 0x20000),
            entry(0x00, 0x11, offset, size),
        ]);
        history(&t, FLASH_4MB)
    };
    let ours = Some(0x3D_0000..0x3D_2000);
    assert_eq!(with(0x3D_0000, 0x1000), None, "the first sector");
    assert_eq!(with(0x3D_1000, 0x1000), None, "the second sector");
    assert_eq!(with(0x3C_F000, 0x1001), None, "runs into the first");
    assert_eq!(with(0x3D_1FFF, 0x1000), None, "starts in the second");
    assert_eq!(with(0xFFFF_0000, 0x2_0000), None, "its end wraps");
    assert_eq!(with(0x3C_0000, 0x1_0000), ours, "just before");
    assert_eq!(with(0x3D_2000, 0x1000), ours, "just after");
}

proptest! {
    // Any table bytes: the history lies inside the flash, clear of the table, and never holds the
    // sector that the flash-churn hook erases.
    #[test]
    fn history_is_total_in_bounds_and_never_the_scratch_sector(
        bytes in proptest::collection::vec(any::<u8>(), 0..PARTITION_TABLE_LEN),
        offset in (0u32..0x500).prop_map(|s| s * 4096),
        sectors in 0u32..8,
        flash_size in any::<u32>(),
    ) {
        let shaped = table(&[entry(0x01, 0x82, offset, sectors * 4096)]);
        for t in [bytes.as_slice(), shaped.as_slice()] {
            if let Some(ours) = history(t, flash_size) {
                prop_assert_eq!(ours.start % 4096, 0);
                prop_assert_eq!(ours.end - ours.start, 0x2000);
                prop_assert!(ours.start >= 0x9000 && ours.end <= flash_size);
                if let Some(scratch) = find_scratch_sector(t, flash_size) {
                    prop_assert!(!ours.contains(&scratch));
                }
            }
        }
    }
}
