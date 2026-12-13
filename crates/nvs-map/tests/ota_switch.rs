//! `otadata::switch_entry` (change `m1-ota`, task 2.1, design D7).

use nvs_map::{active_entry, parse_entry, switch_entry, ImageState, OtaEntry, OTA_ENTRY_LEN};
use proptest::prelude::*;

fn entry(seq: u32) -> OtaEntry {
    OtaEntry {
        seq,
        state: ImageState::Valid,
    }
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

#[test]
fn new_unit_without_entries_writes_sector_zero() {
    let w = switch_entry([None, None], 2, 1).unwrap();
    assert_eq!(w.sector, 0);
    assert_eq!(parse_entry(&w.bytes).unwrap().seq, 2);
    let w = switch_entry([None, None], 2, 0).unwrap();
    assert_eq!(parse_entry(&w.bytes).unwrap().seq, 1);
}

#[test]
fn sequence_overflow_is_refused_without_a_write() {
    // (s - 1) mod 2 = 1 needs s = 0xFFFF_FFFF, the erased value.
    assert_eq!(switch_entry([Some(entry(u32::MAX - 1)), None], 2, 1), None);
    assert!(switch_entry([Some(entry(u32::MAX - 1)), None], 2, 0).is_none());
    assert!(switch_entry([None, Some(entry(u32::MAX - 2))], 2, 1).is_some());
    assert!(
        switch_entry([Some(entry(5)), None], 2, 2).is_none(),
        "target not a slot"
    );
    assert!(switch_entry([Some(entry(5)), None], 0, 0).is_none());
}

/// The entry is written by an erase then one 32-byte write: a cut leaves any prefix of the new
/// bytes on an erased sector. Every prefix keeps the previous selection, the full write selects
/// the target.
#[test]
fn scenario_power_cut_during_the_otadata_write() {
    for (active, other) in [(7u32, None), (7, Some(6)), (8, Some(9 - 2)), (4, Some(3))] {
        let a = raw_of(active, 2);
        let o = other.map_or([0xFF; OTA_ENTRY_LEN], |s| raw_of(s, 2));
        let parsed = [parse_entry(&a), parse_entry(&o)];
        let w = switch_entry(parsed, 2, (active as usize) % 2).unwrap();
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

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
        let valid = raw.each_ref().map(parse_entry);
        let active = active_entry(valid);
        let valid_max = valid.iter().flatten().map(|e| u64::from(e.seq)).max().unwrap_or(0);
        // The first candidate above every valid sequence that selects the target.
        let want = (valid_max + 1..valid_max + 1 + n as u64)
            .find(|s| (s - 1) % n as u64 == target as u64)
            .filter(|&s| s < u64::from(u32::MAX));
        match switch_entry(valid, n, target) {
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
        let w = switch_entry([parse_entry(&a), parse_entry(&o)], 2, (active as usize) % 2).unwrap();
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
