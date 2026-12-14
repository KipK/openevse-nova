//! `OtaLayout` slot sizes and `ota_plan` (change `m1-ota`, task 2.2, design D6, D7).

use nvs_map::{
    active_entry, parse_entry, seq_crc, switch_entry, switch_ops, Op, OpKind, OtaLayout,
    OtaLayoutError, OtaPlan, OtaScan, PlanError, OTA_CHUNK, OTA_ENTRY_LEN,
};
use proptest::prelude::*;

const SECTOR: u32 = 4096;

fn table_entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..2].copy_from_slice(&0x50AAu16.to_le_bytes());
    e[2] = kind;
    e[3] = subtype;
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e
}

/// A table with `nvs` at 0x9000, `otadata` at 0xe000 and `sizes.len()` app slots from 0x10000.
fn layout_of(sizes: &[u32]) -> (OtaLayout, Vec<(u32, u32)>) {
    let mut scan = OtaScan::new();
    assert!(scan.add(&table_entry(1, 2, 0x9000, 0x5000)));
    assert!(scan.add(&table_entry(1, 0, 0xe000, 0x2000)));
    let mut at = 0x10000;
    let mut slots = vec![];
    for (i, &size) in sizes.iter().enumerate() {
        assert!(scan.add(&table_entry(0, 0x10 + i as u8, at, size)));
        slots.push((at, size));
        at += size;
    }
    (scan.layout().expect("ota layout"), slots)
}

#[test]
fn layout_keeps_slot_sizes() {
    let (l4, _) = layout_of(&[0x1e0000, 0x1e0000]);
    assert_eq!(l4.slot(1), Some((0x1f0000, 1_966_080)));
    let (l16, _) = layout_of(&[0x640000, 0x640000]);
    assert_eq!(l16.slot(1), Some((0x650000, 6_553_600)));
    assert_eq!(l16.slot(2), None);
    assert_eq!(l16.slot_count(), 2);
    assert_eq!(l16.slot_index_at(0x650000), Some(1));
    assert_eq!(l16.slot_index_at(0x650001), None);
    assert_eq!(l16.slot_offset(3), Some(0x10000));
}

#[test]
fn a_table_without_otadata_is_not_an_ota_unit() {
    let mut scan = OtaScan::new();
    assert!(scan.add(&table_entry(0, 0x10, 0x10000, 0x1e0000)));
    assert!(scan.add(&table_entry(0, 0x11, 0x1f0000, 0x1e0000)));
    assert_eq!(scan.layout().unwrap_err(), OtaLayoutError::NotOta);
}

#[test]
fn a_switch_over_blank_otadata_selects_ota_0_with_sequence_1() {
    let blank = [0xFF; OTA_ENTRY_LEN];
    let mut torn = blank;
    torn[0] = 3;
    assert_eq!(
        active_entry([parse_entry(&blank), parse_entry(&torn)]),
        None,
        "neither a blank nor a torn entry is live"
    );
    let w = switch_entry(&[blank; 2], 2, 0).unwrap();
    let mut raws = [blank, blank];
    raws[w.sector] = w.bytes;
    assert!(
        matches!(active_entry(raws.each_ref().map(parse_entry)), Some((s, e)) if s == w.sector && e.seq == 1)
    );
}

fn flash_sim(image: &[u8], plan: &OtaPlan, flash: &mut [u8], upto: u32) {
    for op in (0..upto).filter_map(|i| plan.op(i)) {
        let (at, len) = (op.offset as usize, op.len as usize);
        let image_at = op.offset - plan.range().start;
        let want = |buf: &mut Vec<u8>| {
            buf.clear();
            for i in 0..len {
                buf.push(*image.get(image_at as usize + i).unwrap_or(&0xFF));
            }
        };
        let mut data = vec![];
        match op.kind {
            OpKind::Erase => flash[at..at + len].fill(0xFF),
            OpKind::Write => {
                want(&mut data);
                for (f, d) in flash[at..at + len].iter_mut().zip(&data) {
                    *f &= d; // NOR: a write only clears bits
                }
            }
            OpKind::ReadBack => {
                want(&mut data);
                assert_eq!(&flash[at..at + len], &data[..], "read-back at {at:#x}");
            }
        }
    }
}

#[test]
fn scenario_flash_outside_the_image_range() {
    let (layout, slots) = layout_of(&[0x1e0000, 0x1e0000]);
    let n = 935_312u32;
    let running = slots[0].0;
    let plan = OtaPlan::new(&layout, 1, running, n).unwrap();
    assert_eq!(plan.sectors(), 229);
    assert_eq!(plan.ops().filter(|o| o.kind == OpKind::Erase).count(), 229);

    let mut flash = vec![0x5Au8; 0x400000];
    // The running slot holds a different pattern than the rest.
    flash[running as usize..(running + slots[0].1) as usize].fill(0xA5);
    let before = flash.clone();
    let image: Vec<u8> = (0..n).map(|i| (i * 31 % 251) as u8).collect();
    flash_sim(&image, &plan, &mut flash, plan.op_count());

    // The switch: one more erase, in the sector not holding the active entry.
    let entry = switch_entry(&[[0xFF; OTA_ENTRY_LEN]; 2], 2, 1).unwrap();
    let ops = switch_ops(&layout, entry.sector, 32);
    assert_eq!(ops.iter().filter(|o| o.kind == OpKind::Erase).count(), 1);
    let o = ops[0];
    flash[o.offset as usize..(o.offset + o.len) as usize].fill(0xFF);

    let range = plan.range();
    assert_eq!(range, 0x1f0000..0x1f0000 + 229 * SECTOR);
    let erased_otadata = o.offset..o.offset + SECTOR;
    for (at, (&a, &b)) in before.iter().zip(&flash).enumerate() {
        let at = at as u32;
        if !range.contains(&at) && !erased_otadata.contains(&at) {
            assert_eq!(a, b, "byte {at:#x} changed");
        }
    }
    // The tail of the target slot is not erased.
    assert!(
        flash[range.end as usize..(slots[1].0 + slots[1].1) as usize]
            .iter()
            .all(|&b| b == 0x5A)
    );
    // The image is in place.
    assert_eq!(
        &flash[range.start as usize..(range.start + n) as usize],
        &image[..]
    );
}

/// A cut anywhere in the slot ops leaves `otadata` as it was: the switch is a later list.
#[test]
fn scenario_power_cut_during_the_slot_write() {
    let (layout, slots) = layout_of(&[0x10000, 0x10000]);
    let plan = OtaPlan::new(&layout, 1, slots[0].0, 3 * SECTOR + 100).unwrap();
    let image = vec![0x11u8; (3 * SECTOR + 100) as usize];
    let entry_at = |l: &OtaLayout, s: usize| l.entry_offset(s) as usize;
    let mut base = vec![0xFFu8; 0x60000];
    let a = switch_entry(&[[0xFF; OTA_ENTRY_LEN]; 2], 2, 0).unwrap();
    base[entry_at(&layout, a.sector)..][..32].copy_from_slice(&a.bytes);
    let raws =
        |f: &[u8]| [0, 1].map(|s| <[u8; 32]>::try_from(&f[entry_at(&layout, s)..][..32]).unwrap());
    let before = active_entry(raws(&base).each_ref().map(parse_entry));
    assert_eq!(before.map(|(s, e)| (s, e.seq)), Some((0, 1)));
    for cut in 0..=plan.op_count() {
        let mut flash = base.clone();
        flash_sim(&image, &plan, &mut flash, cut);
        assert_eq!(&flash[0xe000..0x10000], &base[0xe000..0x10000], "cut {cut}");
        assert_eq!(
            active_entry(raws(&flash).each_ref().map(parse_entry)),
            before
        );
    }
}

#[test]
fn plan_refuses_bad_targets() {
    let (layout, slots) = layout_of(&[0x1e0000, 0x1e0000]);
    assert_eq!(
        OtaPlan::new(&layout, 2, slots[0].0, 10),
        Err(PlanError::NoSuchSlot)
    );
    assert_eq!(
        OtaPlan::new(&layout, 0, slots[0].0, 10),
        Err(PlanError::RunningSlot)
    );
    assert_eq!(
        OtaPlan::new(&layout, 1, slots[0].0, 0),
        Err(PlanError::BadLength)
    );
    assert_eq!(
        OtaPlan::new(&layout, 1, slots[0].0, slots[1].1 + 1),
        Err(PlanError::BadLength)
    );
    assert!(OtaPlan::new(&layout, 1, slots[0].0, slots[1].1).is_ok());
}

#[test]
fn ops_of_a_short_last_sector() {
    let (layout, slots) = layout_of(&[0x1e0000, 0x1e0000]);
    // One full sector plus 1,030 bytes: the last sector has two chunks (1,024 + 8 rounded).
    let plan = OtaPlan::new(&layout, 1, slots[0].0, SECTOR + 1030).unwrap();
    let ops: Vec<Op> = plan.ops().collect();
    assert_eq!(ops.len() as u32, plan.op_count());
    assert_eq!(ops.len(), 9 + 1 + 4);
    assert_eq!(ops[9].kind, OpKind::Erase);
    assert_eq!(
        ops[10],
        Op {
            kind: OpKind::Write,
            offset: 0x1f0000 + SECTOR,
            len: OTA_CHUNK
        }
    );
    assert_eq!(
        ops[11],
        Op {
            kind: OpKind::Write,
            offset: 0x1f0000 + SECTOR + 1024,
            len: 8
        }
    );
    assert_eq!(ops[12].kind, OpKind::ReadBack);
    assert_eq!(plan.op(plan.op_count()), None);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2_000))]

    /// Every op lies in the target range or the inactive `otadata` sector, one erase per covered
    /// sector, and none touches the running slot, `nvs`, the table or the bootloader.
    #[test]
    fn ops_stay_in_the_image_range(
        sizes in prop::collection::vec(1..=0x40u32, 2..5),
        running in any::<prop::sample::Index>(),
        target in any::<prop::sample::Index>(),
        len_frac in any::<prop::sample::Index>(),
        active in prop::option::of((1..1000u32, 0..2usize)),
    ) {
        let sizes: Vec<u32> = sizes.iter().map(|s| s * SECTOR).collect();
        let (layout, slots) = layout_of(&sizes);
        let run = running.index(slots.len());
        let tgt = (run + 1 + target.index(slots.len() - 1)) % slots.len();
        let n = 1 + len_frac.index(slots[tgt].1 as usize) as u32;
        let plan = OtaPlan::new(&layout, tgt, slots[run].0, n).unwrap();
        let range = plan.range();
        prop_assert_eq!(range.start, slots[tgt].0);
        prop_assert!(range.end - range.start >= n && range.end - range.start < n + SECTOR);

        let mut entries = [[0xFF; OTA_ENTRY_LEN]; 2];
        if let Some((seq, sector)) = active {
            entries[sector][..4].copy_from_slice(&seq.to_le_bytes());
            entries[sector][24..28].copy_from_slice(&2u32.to_le_bytes());
            entries[sector][28..].copy_from_slice(&seq_crc(seq).to_le_bytes());
        }
        let sw = switch_entry(&entries, slots.len(), tgt).unwrap();
        let inactive = layout.entry_offset(sw.sector)..layout.entry_offset(sw.sector) + SECTOR;
        // The bootloader, the table, `nvs`, and the `otadata` sector that may hold the entry.
        let held = layout.entry_offset(1 - sw.sector);
        let mut forbidden = vec![0..0x9000, 0x9000..0xe000, held..held + SECTOR];
        // The running slot, and the other slots too.
        for (i, &(at, size)) in slots.iter().enumerate() {
            if i != tgt { forbidden.push(at..at + size); }
        }
        let mut erased = vec![];
        let mut count = 0u32;
        let all = plan.ops().chain(switch_ops(&layout, sw.sector, 32));
        for op in all {
            count += 1;
            let r = op.offset..op.offset + op.len;
            let in_target = r.start >= range.start && r.end <= range.end;
            let in_otadata = r.start >= inactive.start && r.end <= inactive.end;
            prop_assert!(in_target || in_otadata, "{op:?} outside");
            for f in &forbidden {
                prop_assert!(r.end <= f.start || f.end <= r.start, "{op:?} hits {f:?}");
            }
            if op.kind == OpKind::Erase { erased.push(op.offset); }
        }
        prop_assert_eq!(count, plan.op_count() + 3);
        // One erase per covered sector, the otadata one aside, none twice.
        let mut want: Vec<u32> = (range.start..range.end).step_by(SECTOR as usize).collect();
        want.push(inactive.start);
        want.sort_unstable();
        erased.sort_unstable();
        prop_assert_eq!(erased, want);
        // The inactive sector never holds the active entry.
        if let Some((_, sector)) = active {
            prop_assert_ne!(sw.sector, sector);
        }
    }
}
