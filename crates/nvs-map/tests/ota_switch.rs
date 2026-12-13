//! `otadata::switch_entry` (change `m1-ota`, task 2.1, design D7).

use nvs_map::{
    active_entry, parse_entry, switch_entry, ImageState, OtaEntry, OtaLayout, OtaScan,
    OTA_ENTRY_LEN,
};
use proptest::prelude::*;

const BLANK: [u8; OTA_ENTRY_LEN] = [0xFF; OTA_ENTRY_LEN];

/// A valid entry.
fn entry(seq: u32) -> [u8; OTA_ENTRY_LEN] {
    raw_of(seq, 2)
}

fn raw_of(seq: u32, state: u32) -> [u8; OTA_ENTRY_LEN] {
    let mut raw = [0xFF; OTA_ENTRY_LEN];
    raw[..4].copy_from_slice(&seq.to_le_bytes());
    raw[24..28].copy_from_slice(&state.to_le_bytes());
    raw[28..].copy_from_slice(&nvs_map::seq_crc(seq).to_le_bytes());
    raw
}

fn selection(sectors: &[[u8; OTA_ENTRY_LEN]; 2]) -> Option<(usize, OtaEntry)> {
    active_entry(sectors.each_ref().map(parse_entry))
}

fn arb_seq() -> impl Strategy<Value = u32> {
    prop_oneof![
        3 => 1..1000u32,
        1 => any::<u32>(),
        3 => (u32::MAX - 40)..=u32::MAX,
    ]
}

fn arb_sector() -> impl Strategy<Value = Option<OtaEntry>> {
    prop::option::of((arb_seq(), 0..5u32).prop_map(|(seq, state)| OtaEntry {
        seq,
        state: ImageState::from_raw(state),
    }))
    .prop_map(|e| e.filter(|e| e.seq != u32::MAX))
}

/// One `otadata` sector: blank, an entry with a good CRC in any state (dead ones included), or
/// arbitrary bytes.
fn arb_raw() -> impl Strategy<Value = [u8; OTA_ENTRY_LEN]> {
    prop_oneof![
        1 => Just(BLANK),
        4 => (arb_seq(), prop_oneof![0..5u32, Just(u32::MAX), any::<u32>()])
            .prop_map(|(seq, state)| raw_of(seq, state)),
        1 => proptest::array::uniform32(any::<u8>()),
    ]
}

#[test]
fn new_unit_without_entries_writes_sector_zero() {
    let w = switch_entry(&[BLANK, BLANK], 2, 1).unwrap();
    assert_eq!(w.sector, 0);
    assert_eq!(parse_entry(&w.bytes).unwrap().seq, 2);
    let w = switch_entry(&[BLANK, BLANK], 2, 0).unwrap();
    assert_eq!(parse_entry(&w.bytes).unwrap().seq, 1);
}

#[test]
fn sequence_overflow_is_refused_without_a_write() {
    // (s - 1) mod 2 = 1 needs s = 0xFFFF_FFFF, the erased value.
    assert_eq!(switch_entry(&[entry(u32::MAX - 1), BLANK], 2, 1), None);
    assert!(switch_entry(&[entry(u32::MAX - 1), BLANK], 2, 0).is_none());
    assert!(switch_entry(&[BLANK, entry(u32::MAX - 2)], 2, 1).is_some());
    assert!(
        switch_entry(&[entry(5), BLANK], 2, 2).is_none(),
        "target not a slot"
    );
    assert!(switch_entry(&[entry(5), BLANK], 0, 0).is_none());
}

/// The entry is written by an erase then one 32-byte write: a cut leaves any prefix of the new
/// bytes on an erased sector. Every prefix keeps the previous selection, the full write selects
/// the target.
#[test]
fn scenario_power_cut_during_the_otadata_write() {
    for (active, other) in [(7u32, None), (7, Some(6)), (8, Some(9 - 2)), (4, Some(3))] {
        let a = raw_of(active, 2);
        let o = other.map_or([0xFF; OTA_ENTRY_LEN], |s| raw_of(s, 2));
        let w = switch_entry(&[a, o], 2, (active as usize) % 2).unwrap();
        let before = selection(&[a, o]).unwrap();
        for cut in 0..=OTA_ENTRY_LEN {
            let mut sectors = [a, o];
            let mut torn = [0xFF; OTA_ENTRY_LEN];
            torn[..cut].copy_from_slice(&w.bytes[..cut]);
            sectors[w.sector] = torn;
            let now = selection(&sectors).unwrap();
            if cut == OTA_ENTRY_LEN {
                assert_eq!(now.1.seq, parse_entry(&w.bytes).unwrap().seq);
            } else {
                assert_eq!(now, before, "cut at {cut}");
            }
        }
        // A cut during the erase: any mix of the old bytes and erased ones.
        for keep in 0..=OTA_ENTRY_LEN {
            let mut sectors = [a, o];
            let mut mixed = sectors[w.sector];
            mixed[keep..].fill(0xFF);
            sectors[w.sector] = mixed;
            assert_eq!(selection(&sectors).unwrap(), before, "erase cut {keep}");
        }
    }
}

fn table_entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..2].copy_from_slice(&0x50AAu16.to_le_bytes());
    e[2] = kind;
    e[3] = subtype;
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e
}

/// `otadata` at 0xe000, `n` slots from 0x10000.
fn layout(n: usize) -> OtaLayout {
    let mut scan = OtaScan::new();
    assert!(scan.add(&table_entry(1, 0, 0xe000, 0x2000)));
    for i in 0..n {
        let at = 0x10000 + 0x1e0000 * i as u32;
        assert!(scan.add(&table_entry(0, 0x10 + i as u8, at, 0x1e0000)));
    }
    scan.layout().expect("layout")
}

/// Safety review 2.8, item 5: both entries dead (an update rolled back, then the other image
/// invalidated too), so none is active and sector 0 is written. Sector 1 keeps a CRC-good
/// `Aborted` entry for the target with sequence 8: a new entry at sequence 2 would boot, but the
/// new image would take the stale sequence 8 for its own entry and never mark itself.
#[test]
fn the_new_sequence_is_above_a_stale_dead_entry() {
    let raw = [raw_of(7, 3), raw_of(8, 4)];
    assert_eq!(selection(&raw), None);
    let w = switch_entry(&raw, 2, 1).unwrap();
    assert_eq!(w.sector, 0);
    assert_eq!(parse_entry(&w.bytes).unwrap().seq, 10);
    let after = [w.bytes, raw[1]];
    let l = layout(2);
    assert_eq!(l.boot_slot(&after), Some(1));
    let own = l.standing(&after, 1).own.expect("own entry");
    assert_eq!((own.sector, own.seq), (0, 10));
    assert_eq!(own.state, ImageState::Undefined);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    /// Whatever the two sectors hold (blank, valid, dead with a good CRC, or arbitrary bytes),
    /// after the switch the target boots and the image there finds the entry just written as its
    /// own, in the state a switch leaves: the self-mark then works on that entry.
    #[test]
    fn the_new_entry_is_the_running_images_own(
        sectors in [arb_raw(), arb_raw()],
        n in 2..=4usize,
        t in any::<prop::sample::Index>(),
    ) {
        let target = t.index(n);
        let Some(w) = switch_entry(&sectors, n, target) else { return Ok(()); };
        let mut after = sectors;
        after[w.sector] = w.bytes;
        let l = layout(n);
        prop_assert_eq!(l.boot_slot(&after), Some(target));
        let own = l.standing(&after, target).own.expect("own entry");
        prop_assert_eq!(own.sector, w.sector);
        prop_assert_eq!(own.seq, parse_entry(&w.bytes).unwrap().seq);
        prop_assert_eq!(own.state, ImageState::Undefined);
    }

    #[test]
    fn after_the_write_active_entry_selects_the_target(
        sectors in [arb_sector(), arb_sector()],
        n in 1..=16usize,
        t in any::<prop::sample::Index>(),
    ) {
        let target = t.index(n);
        // The valid sequences only: parse the way the bootloader does.
        let raw = sectors.map(|s| s.map_or([0xFF; OTA_ENTRY_LEN], |e| raw_of(e.seq, match e.state {
            ImageState::New => 0, ImageState::PendingVerify => 1, ImageState::Valid => 2,
            ImageState::Invalid => 3, ImageState::Aborted => 4, _ => u32::MAX })));
        let active = active_entry(raw.each_ref().map(parse_entry));
        // Every entry built here has a good CRC, dead ones (`Invalid`, `Aborted`) included.
        let crc_max = sectors.iter().flatten().map(|e| u64::from(e.seq)).max().unwrap_or(0);
        // The first candidate above every CRC-good sequence that selects the target.
        let want = (crc_max + 1..crc_max + 1 + n as u64)
            .find(|s| (s - 1) % n as u64 == target as u64)
            .filter(|&s| s < u64::from(u32::MAX));
        match switch_entry(&raw, n, target) {
            None => prop_assert!(want.is_none()),
            Some(w) => {
                prop_assert_eq!(Some(u64::from(parse_entry(&w.bytes).unwrap().seq)), want);
                prop_assert_eq!(parse_entry(&w.bytes).unwrap().state, ImageState::Undefined);
                // The active sector is never the one written.
                prop_assert_eq!(w.sector, active.map_or(0, |(s, _)| 1 - s));
                let mut after = raw;
                after[w.sector] = w.bytes;
                let (_, sel) = selection(&after).unwrap();
                prop_assert_eq!(((sel.seq - 1) as usize) % n, target);
            }
        }
    }

    #[test]
    fn a_torn_write_leaves_the_previous_selection(
        active in 1..u32::MAX - 2,
        other in prop::option::of(1..1000u32),
        cut in 0..OTA_ENTRY_LEN,
        random_byte in any::<u8>(),
        erase_cut in 0..=OTA_ENTRY_LEN,
    ) {
        let a = raw_of(active, 2);
        let o = other.filter(|&s| s < active).map_or([0xFF; OTA_ENTRY_LEN], |s| raw_of(s, 2));
        let w = switch_entry(&[a, o], 2, (active as usize) % 2).unwrap();
        let before = selection(&[a, o]).unwrap();
        // Torn program: a prefix, one half-written byte, erased bytes after it.
        let mut torn = [0xFF; OTA_ENTRY_LEN];
        torn[..cut].copy_from_slice(&w.bytes[..cut]);
        torn[cut] = random_byte & w.bytes[cut];
        // A tail of erased (0xFF) bytes that the entry has too is the whole entry already.
        prop_assume!(torn != w.bytes);
        let mut sectors = [a, o];
        sectors[w.sector] = torn;
        prop_assert_eq!(selection(&sectors), Some(before));
        // Torn erase.
        let mut sectors = [a, o];
        sectors[w.sector][erase_cut..].fill(0xFF);
        prop_assert_eq!(selection(&sectors), Some(before));
    }
}
