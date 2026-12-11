//! The `otadata` entries, the app slots and the flash outside the map (change
//! `m1-firmware-integration`, task 6.3, design D9 "Image validity"). L1.
//!
//! Oracles: the CRC vectors come from Python's `zlib.crc32(struct.pack("<I", seq), 0xFFFFFFFF)`
//! (the ROM's `crc32_le(UINT32_MAX, ..)` is zlib's with that start value) and from the entries of
//! esp-bootloader-esp-idf's own tests (sequence 1 and 2); the tables are the shipped ones
//! converted by espflash (`tests/golden/`).
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use embedded_storage_async::nor_flash::{NorFlash, ReadNorFlash};
use nvs_map::{
    active_entry, confirmed, parse_entry, seq_crc, ImageState, OtaEntry, OtaLayoutError, OtaScan,
    OutsideFlashError, RamFlash, RecordMap, FLASH_SECTOR, OTA_ENTRY_LEN, PARTITION_TABLE_LEN,
};
use proptest::prelude::*;

const MIN_SPIFFS: &[u8] = include_bytes!("golden/min_spiffs.bin");
const OPENEVSE_16MB: &[u8] = include_bytes!("golden/openevse_16mb.bin");

fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn entry(seq: u32, state: u32) -> [u8; OTA_ENTRY_LEN] {
    let mut e = [0xFF; OTA_ENTRY_LEN];
    e[0..4].copy_from_slice(&seq.to_le_bytes());
    e[24..28].copy_from_slice(&state.to_le_bytes());
    e[28..32].copy_from_slice(&seq_crc(seq).to_le_bytes());
    e
}

fn scan(table: &[u8]) -> OtaScan {
    let mut scan = OtaScan::new();
    for raw in table.as_chunks::<32>().0 {
        if !scan.add(raw) {
            break;
        }
    }
    scan
}

// --- CRC ------------------------------------------------------------------------------------------

#[test]
fn the_sequence_crc_matches_the_known_values() {
    for (seq, crc) in [
        (0u32, 0xFFFF_FFFFu32),
        (1, 0x4743_989A),
        (2, 0x55F6_3774),
        (3, 0xED4A_5011),
        (0xFF, 0x21FA_F90E),
        (0x0102_0304, 0x37EA_84E5),
        (0x7FFF_FFFF, 0xCCFC_5C3C),
        (0xFFFF_FFFE, 0x99F8_B879),
    ] {
        assert_eq!(seq_crc(seq), crc, "seq {seq:#x}");
    }
}

#[test]
fn the_entries_of_the_bootloader_crate_tests_parse() {
    // `SLOT_COUNT_1_UNDEFINED`, `SLOT_COUNT_1_VALID` and `SLOT_COUNT_2_NEW` of esp-bootloader-esp-idf 0.6.0.
    let mut undefined = [0xFF; 32];
    undefined[0..4].copy_from_slice(&[1, 0, 0, 0]);
    undefined[28..32].copy_from_slice(&[154, 152, 67, 71]);
    assert_eq!(
        parse_entry(&undefined),
        Some(OtaEntry {
            seq: 1,
            state: ImageState::Undefined
        })
    );
    let mut valid = undefined;
    valid[24] = 2;
    valid[25..28].fill(0);
    assert_eq!(
        parse_entry(&valid).map(|e| e.state),
        Some(ImageState::Valid)
    );
    let new = [
        2u8, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 0, 0, 0, 0, 116, 55, 246, 85,
    ];
    assert_eq!(
        parse_entry(&new),
        Some(OtaEntry {
            seq: 2,
            state: ImageState::New
        })
    );
}

// --- the table ---------------------------------------------------------------------------------------

#[test]
fn the_shipped_tables_have_two_slots_and_otadata_at_0xe000() {
    for (table, slot0, slot1) in [
        (MIN_SPIFFS, 0x10000, 0x1F0000),
        (OPENEVSE_16MB, 0x10000, 0x650000),
    ] {
        let layout = scan(table).layout().unwrap();
        assert_eq!(layout.entry_offset(0), 0xE000);
        assert_eq!(layout.entry_offset(1), 0xF000);
        // `ota_((seq - 1) mod 2)`.
        assert_eq!(layout.slot_offset(1), Some(slot0));
        assert_eq!(layout.slot_offset(2), Some(slot1));
        assert_eq!(layout.slot_offset(3), Some(slot0));
        assert_eq!(layout.slot_offset(0), Some(slot1), "seq 0 wraps as in C");
    }
}

fn table_entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[0..2].copy_from_slice(&0x50AAu16.to_le_bytes());
    e[2] = kind;
    e[3] = subtype;
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e
}

fn scan_entries(entries: &[[u8; 32]]) -> OtaScan {
    let mut scan = OtaScan::new();
    for e in entries {
        assert!(scan.add(e));
    }
    scan
}

#[test]
fn a_table_without_ota_has_no_layout() {
    let nvs = table_entry(1, 2, 0x9000, 0x5000);
    let otadata = table_entry(1, 0, 0xE000, 0x2000);
    let app0 = table_entry(0, 0x10, 0x10000, 0x1E0000);
    let factory = table_entry(0, 0, 0x10000, 0x1E0000);
    for entries in [
        vec![nvs],
        vec![nvs, otadata],
        vec![nvs, otadata, app0],
        vec![nvs, otadata, app0, factory],
    ] {
        assert_eq!(
            scan_entries(&entries).layout(),
            Err(OtaLayoutError::NotOta),
            "{entries:?}"
        );
    }
}

#[test]
fn an_otadata_that_is_not_two_aligned_sectors_is_unusable() {
    let apps = [
        table_entry(0, 0x10, 0x10000, 0x1E0000),
        table_entry(0, 0x11, 0x1F0000, 0x1E0000),
    ];
    for (offset, size) in [
        (0xE000, 0x1000),
        (0xE000, 0x3000),
        (0xE800, 0x2000),
        (0x8000, 0x2000),
        (0xFFFF_F000, 0x2000),
    ] {
        let mut entries = vec![table_entry(1, 0, offset, size)];
        entries.extend(apps);
        assert_eq!(
            scan_entries(&entries).layout(),
            Err(OtaLayoutError::Unusable { offset, size })
        );
    }
}

#[test]
fn an_otadata_overlapping_an_app_slot_is_unusable() {
    // An app slot whose range holds the otadata sectors (or reaches the end of the address space).
    for (slot_at, slot_size) in [
        (0xC000, 0x3000),
        (0xE000, 0x2000),
        (0xF000, 0x1000),
        (0xD000, 0x2000),
        (0x1000, u32::MAX),
        (0xFFFF_0000, 0x2_0000),
    ] {
        let entries = [
            table_entry(1, 0, 0x10000 - 0x2000, 0x2000),
            table_entry(0, 0x10, slot_at, slot_size),
            table_entry(0, 0x11, 0x1F0000, 0x1E0000),
        ];
        assert_eq!(
            scan_entries(&entries).layout(),
            Err(OtaLayoutError::Unusable {
                offset: 0xE000,
                size: 0x2000
            }),
            "slot {slot_at:#x}+{slot_size:#x}"
        );
    }
    // Next to a slot, either side, is fine.
    let entries = [
        table_entry(1, 0, 0xE000, 0x2000),
        table_entry(0, 0x10, 0x10000, 0x1E0000),
        table_entry(0, 0x11, 0xC000, 0x2000),
    ];
    assert!(scan_entries(&entries).layout().is_ok());
}

#[test]
fn a_gap_in_the_slot_numbers_selects_nothing() {
    // ota_0 and ota_2: seq 2 selects ota_1, which has no partition.
    let entries = [
        table_entry(1, 0, 0xE000, 0x2000),
        table_entry(0, 0x10, 0x10000, 0x1E0000),
        table_entry(0, 0x12, 0x1F0000, 0x1E0000),
    ];
    let layout = scan_entries(&entries).layout().unwrap();
    assert_eq!(layout.slot_offset(1), Some(0x10000));
    assert_eq!(layout.slot_offset(2), None);
    assert_eq!(layout.slot_offset(3), Some(0x10000));
}

#[test]
fn the_scan_stops_at_the_md5_entry_and_at_erased_flash() {
    let mut scan = OtaScan::new();
    assert!(!scan.add(&[0xEB; 32]));
    assert!(!scan.add(&[0xFF; 32]));
    assert!(!scan.add(&[0; 32]));
}

proptest! {
    #[test]
    fn any_table_bytes_give_a_verdict(table in proptest::collection::vec(any::<u8>(), 0..PARTITION_TABLE_LEN)) {
        let _ = scan(&table).layout().map(|l| (l.entry_offset(0), l.slot_offset(7)));
    }
}

// --- the entries ---------------------------------------------------------------------------------------

#[test]
fn a_blank_torn_or_wrongly_summed_entry_is_not_valid() {
    assert_eq!(parse_entry(&[0xFF; 32]), None);
    let mut torn = entry(5, 1);
    torn[28] ^= 1;
    assert_eq!(parse_entry(&torn), None);
    let mut other_seq = entry(5, 1);
    other_seq[0] = 6;
    assert_eq!(parse_entry(&other_seq), None);
    // The sequence of an erased entry with a CRC that happens to match is still "blank".
    let mut blank_seq = [0xFF; 32];
    blank_seq[28..32].copy_from_slice(&seq_crc(u32::MAX).to_le_bytes());
    assert_eq!(parse_entry(&blank_seq), None);
}

#[test]
fn an_unknown_state_does_not_make_an_entry_invalid() {
    assert_eq!(
        parse_entry(&entry(3, 77)).map(|e| e.state),
        Some(ImageState::Unknown(77))
    );
}

fn some(seq: u32) -> Option<OtaEntry> {
    parse_entry(&entry(seq, 1))
}

#[test]
fn an_invalid_or_aborted_entry_is_not_valid_for_the_bootloader() {
    // ESP-IDF v4.4 `bootloader_common_ota_select_invalid`: state 3 and 4 reject the entry.
    for state in [3, 4] {
        assert_eq!(parse_entry(&entry(5, state)), None, "state {state}");
    }
    for state in [0, 1, 2, 0xFFFF_FFFF, 5, 77] {
        assert!(parse_entry(&entry(5, state)).is_some(), "state {state}");
    }
}

#[test]
fn an_aborted_or_invalid_higher_entry_leaves_the_other_sector_active() {
    for state in [3, 4] {
        let higher = parse_entry(&entry(2, state));
        assert_eq!(higher, None);
        let lower = parse_entry(&entry(1, 1));
        let (sector, active) = active_entry([higher, lower]).unwrap();
        assert_eq!((sector, active.seq), (1, 1), "state {state}");
        // And the other way round.
        let (sector, active) = active_entry([lower, higher]).unwrap();
        assert_eq!((sector, active.seq), (0, 1), "state {state}");
    }
    assert_eq!(active_entry([parse_entry(&entry(2, 4)), None]), None);
}

#[test]
fn the_active_entry_is_the_higher_valid_sequence() {
    assert_eq!(active_entry([None, None]), None);
    assert_eq!(active_entry([some(1), None]).map(|a| a.0), Some(0));
    assert_eq!(active_entry([None, some(1)]).map(|a| a.0), Some(1));
    assert_eq!(active_entry([some(1), some(2)]).map(|a| a.0), Some(1));
    assert_eq!(active_entry([some(3), some(2)]).map(|a| a.0), Some(0));
    assert_eq!(active_entry([some(2), some(2)]).map(|a| a.0), Some(0));
}

/// Every named image state, an unknown value, and the erased one.
fn state_domain() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(2),
        Just(3),
        Just(4),
        Just(u32::MAX),
        any::<u32>()
    ]
}

proptest! {
    #[test]
    fn the_active_entry_follows_the_selection_rule(
        a in proptest::option::of((0u32..u32::MAX, state_domain())),
        b in proptest::option::of((0u32..u32::MAX, state_domain())),
    ) {
        let (ea, eb) = (
            a.and_then(|(seq, state)| parse_entry(&entry(seq, state))),
            b.and_then(|(seq, state)| parse_entry(&entry(seq, state))),
        );
        let picked = active_entry([ea, eb]);
        // An entry with state Invalid or Aborted is as good as absent.
        let usable = |x: Option<(u32, u32)>| x.filter(|&(_, state)| state != 3 && state != 4).map(|(seq, _)| seq);
        match (usable(a), usable(b)) {
            (None, None) => prop_assert_eq!(picked, None),
            (Some(x), None) => prop_assert_eq!(picked.map(|p| (p.0, p.1.seq)), Some((0, x))),
            (None, Some(y)) => prop_assert_eq!(picked.map(|p| (p.0, p.1.seq)), Some((1, y))),
            (Some(x), Some(y)) => {
                let (sector, seq) = if y > x { (1, y) } else { (0, x) };
                prop_assert_eq!(picked.map(|p| (p.0, p.1.seq)), Some((sector, seq)));
            }
        }
    }

    #[test]
    fn an_entry_with_a_good_crc_parses_unless_invalid_or_aborted(seq in 0u32..u32::MAX, state in any::<u32>()) {
        prop_assume!(state != 3 && state != 4);
        let e = parse_entry(&entry(seq, state)).unwrap();
        prop_assert_eq!(e.seq, seq);
        prop_assert_eq!(e.state, ImageState::from_raw(state));
    }

    #[test]
    fn arbitrary_bytes_parse_only_with_a_matching_crc(raw in proptest::array::uniform32(any::<u8>())) {
        if let Some(e) = parse_entry(&raw) {
            prop_assert_eq!(&raw[28..32], &seq_crc(e.seq).to_le_bytes());
            prop_assert_ne!(e.seq, u32::MAX);
        }
    }

    #[test]
    fn a_confirmed_entry_changes_only_its_state(seq in 1u32..u32::MAX, state in any::<u32>(), label in proptest::array::uniform20(any::<u8>())) {
        let mut raw = entry(seq, state);
        raw[4..24].copy_from_slice(&label);
        let awaits = ImageState::from_raw(state).awaits_confirmation();
        match confirmed(&raw) {
            Some(out) => {
                prop_assert!(awaits);
                prop_assert_eq!(&out[..24], &raw[..24]);
                prop_assert_eq!(&out[28..], &raw[28..]);
                prop_assert_eq!(&out[24..28], &2u32.to_le_bytes());
                prop_assert_eq!(parse_entry(&out).map(|e| (e.seq, e.state)), Some((seq, ImageState::Valid)));
            }
            None => prop_assert!(!awaits),
        }
    }
}

#[test]
fn only_an_entry_awaiting_confirmation_is_confirmed() {
    assert!(confirmed(&entry(1, 0)).is_some(), "new");
    assert!(confirmed(&entry(1, 1)).is_some(), "pending verify");
    for state in [2, 3, 4, 0xFFFF_FFFF, 5, 0x1_0000] {
        assert_eq!(confirmed(&entry(1, state)), None, "state {state:#x}");
    }
    assert_eq!(confirmed(&[0xFF; 32]), None, "blank");
    let mut torn = entry(1, 1);
    torn[29] ^= 0x10;
    assert_eq!(confirmed(&torn), None, "bad CRC");
}

// --- the flash outside the map ---------------------------------------------------------------------------

const FLASH_LEN: usize = 8 * FLASH_SECTOR;
const MAP: core::ops::Range<u32> = 0x3000..0x6000;

fn map_in_flash() -> RecordMap<RamFlash<Vec<u8>>> {
    RecordMap::new(RamFlash::new(vec![0xFF; FLASH_LEN]), MAP).unwrap()
}

#[test]
fn outside_the_map_the_flash_is_read_written_and_erased() {
    let mut map = map_in_flash();
    let mut outside = map.outside();
    let sector = FLASH_SECTOR as u32;
    block_on(outside.write(0, &[0x12; 8])).unwrap();
    let mut back = [0u8; 8];
    block_on(outside.read(0, &mut back)).unwrap();
    assert_eq!(back, [0x12; 8]);
    block_on(outside.erase(0, sector)).unwrap();
    block_on(outside.write(MAP.end, &[0x34; 4])).unwrap();
    block_on(outside.erase(MAP.end, MAP.end + sector)).unwrap();
    // Reads go anywhere, the map's range included.
    block_on(outside.read(MAP.start, &mut back)).unwrap();
}

#[test]
fn nothing_that_touches_the_map_reaches_the_flash() {
    let mut map = map_in_flash();
    let sector = FLASH_SECTOR as u32;
    let before = map.flash().stats();
    {
        let mut outside = map.outside();
        for (from, to) in [
            (MAP.start, MAP.start + sector),
            (MAP.start - sector, MAP.start + sector),
            (MAP.end - sector, MAP.end + sector),
            (0, 8 * sector),
            (sector, 0),
        ] {
            assert!(
                matches!(
                    block_on(outside.erase(from, to)),
                    Err(OutsideFlashError::InsideTheMap)
                ),
                "erase {from:#x}..{to:#x}"
            );
        }
        for offset in [
            MAP.start,
            MAP.end - 4,
            MAP.start - 4,
            u32::MAX - 3,
            u32::MAX,
        ] {
            assert!(
                matches!(
                    block_on(outside.write(offset, &[0; 8])),
                    Err(OutsideFlashError::InsideTheMap)
                ),
                "write {offset:#x}"
            );
        }
    }
    assert_eq!(
        map.flash().stats(),
        before,
        "a refused call reached the flash"
    );
}
