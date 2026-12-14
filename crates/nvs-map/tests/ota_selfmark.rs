//! The self-mark scheme of `otadata` (change `m1-ota`, design D7): a switch leaves the new entry
//! `Undefined`; the booting image writes `Invalid` over it in place, and `Valid` at the healthy
//! mark. The bootloader ignores an `Invalid` entry (ESP-IDF `bootloader_common_ota_select_invalid`:
//! `seq == 0xFFFFFFFF || state == 3 || state == 4`, with or without rollback support), so a crash or
//! power cut before the mark boots the previous image.

use nvs_map::{
    parse_entry, seq_crc, switch_entry, ImageState, OtaLayout, OtaScan, StateWrite, OTA_ENTRY_LEN,
    STATE_OFFSET,
};
use proptest::prelude::*;

const UNDEFINED: u32 = u32::MAX;
const NEW: u32 = 0;
const PENDING: u32 = 1;
const VALID: u32 = 2;
const INVALID: u32 = 3;
const ABORTED: u32 = 4;
type Raw = [[u8; OTA_ENTRY_LEN]; 2];

fn table_entry(kind: u8, subtype: u8, offset: u32, size: u32) -> [u8; 32] {
    let mut e = [0u8; 32];
    e[..2].copy_from_slice(&0x50AAu16.to_le_bytes());
    e[2] = kind;
    e[3] = subtype;
    e[4..8].copy_from_slice(&offset.to_le_bytes());
    e[8..12].copy_from_slice(&size.to_le_bytes());
    e
}

/// `otadata` at 0xe000, `n` slots from 0x10000, optionally a factory app first (the bootloader's
/// default then).
fn layout(n: usize, factory: bool) -> OtaLayout {
    let mut scan = OtaScan::new();
    assert!(scan.add(&table_entry(1, 2, 0x9000, 0x5000)));
    assert!(scan.add(&table_entry(1, 0, 0xe000, 0x2000)));
    if factory {
        assert!(scan.add(&table_entry(0, 0, 0x300000, 0x100000)));
    }
    for i in 0..n {
        assert!(scan.add(&table_entry(
            0,
            0x10 + i as u8,
            0x10000 + 0x1e0000 * i as u32,
            0x1e0000
        )));
    }
    scan.layout().expect("layout")
}

fn two_slots() -> OtaLayout {
    layout(2, false)
}

fn raw_of(seq: u32, state: u32) -> [u8; OTA_ENTRY_LEN] {
    let mut raw = [0xFF; OTA_ENTRY_LEN];
    raw[..4].copy_from_slice(&seq.to_le_bytes());
    raw[24..28].copy_from_slice(&state.to_le_bytes());
    raw[28..].copy_from_slice(&seq_crc(seq).to_le_bytes());
    raw
}

const BLANK: [u8; OTA_ENTRY_LEN] = [0xFF; OTA_ENTRY_LEN];

/// A flash program of `write`: it can only clear bits, so the result must equal the word.
fn program(layout: &OtaLayout, raw: &mut Raw, write: StateWrite) {
    assert_eq!(write.at % 4, 0, "the state word is 4-byte aligned");
    assert_eq!(
        write.at,
        layout.entry_offset(write.sector) + STATE_OFFSET as u32
    );
    let word = u32::from_le_bytes(write.word);
    let cell = &mut raw[write.sector][STATE_OFFSET..STATE_OFFSET + 4];
    let current = u32::from_le_bytes([cell[0], cell[1], cell[2], cell[3]]);
    assert_eq!(
        current & word,
        word,
        "{current:#x} -> {word:#x} needs an erase"
    );
    cell.copy_from_slice(&word.to_le_bytes());
}

// --- the scenarios -------------------------------------------------------------------------------

#[test]
fn scenario_crash_in_the_first_30_s_returns_to_the_previous_image() {
    let l = two_slots();
    // ota_0 ran under seq 1; the switch wrote seq 2 (ota_1), Undefined, in the other sector.
    let mut raw: Raw = [raw_of(1, VALID), raw_of(2, UNDEFINED)];
    assert_eq!(
        l.boot_slot(&raw),
        Some(1),
        "the bootloader boots the new image"
    );
    let standing = l.standing(&raw, 1);
    assert!(!standing.confirmed());
    let write = standing.invalidate(|_| true).expect("a fallback exists");
    assert_eq!(write.sector, 1);
    assert_eq!(write.at, 0xf000 + 24);
    assert_eq!(write.word, INVALID.to_le_bytes());
    program(&l, &mut raw, write);
    // A crash, a watchdog reset or a power cut from here on: the bootloader skips seq 2.
    assert_eq!(l.boot_slot(&raw), Some(0));
    // The new image itself still knows its entry.
    let again = l.standing(&raw, 1);
    assert!(!again.confirmed());
    assert_eq!(again.invalidate(|_| true), None, "already invalid");
}

#[test]
fn scenario_blank_other_sector_falls_back_to_the_default_slot() {
    // A unit flashed over USB (blank otadata, ota_0), first OTA switch: seq 2 in sector 0.
    let l = two_slots();
    let mut raw: Raw = [raw_of(2, UNDEFINED), BLANK];
    let write = l
        .standing(&raw, 1)
        .invalidate(|_| true)
        .expect("ota_0 is the default");
    program(&l, &mut raw, write);
    assert_eq!(
        l.boot_slot(&raw),
        Some(0),
        "no valid entry: ota_0, as the bootloader does"
    );
}

#[test]
fn scenario_no_fallback_no_invalidation() {
    // With a factory partition the default is the factory app, which is not a slot we can name.
    let with_factory = layout(2, true);
    let raw: Raw = [raw_of(2, UNDEFINED), BLANK];
    assert_eq!(with_factory.standing(&raw, 1).invalidate(|_| true), None);
    // The other entry selects the same slot (seq 1 and 3 are both ota_0): nothing to fall back to.
    let l = two_slots();
    let raw: Raw = [raw_of(1, VALID), raw_of(3, UNDEFINED)];
    assert_eq!(l.standing(&raw, 0).invalidate(|_| true), None);
    // Running ota_0 under a blank otadata is not an entry of its own.
    let raw: Raw = [BLANK, BLANK];
    let standing = l.standing(&raw, 0);
    assert_eq!(standing.invalidate(|_| true), None);
    assert_eq!(standing.validate(), None);
    assert!(standing.confirmed());
}

#[test]
fn scenario_healthy_mark_makes_the_entry_valid_in_place() {
    let l = two_slots();
    let mut raw: Raw = [raw_of(1, VALID), raw_of(2, INVALID)];
    assert_eq!(l.boot_slot(&raw), Some(0));
    let standing = l.standing(&raw, 1);
    assert!(
        !standing.confirmed(),
        "an entry this image invalidated is unconfirmed"
    );
    let write = standing.validate().expect("self-invalidated entry");
    assert_eq!(write.word, VALID.to_le_bytes());
    program(&l, &mut raw, write);
    assert_eq!(
        raw[1],
        raw_of(2, VALID),
        "sequence, label and CRC untouched"
    );
    assert_eq!(l.boot_slot(&raw), Some(1));
    let after = l.standing(&raw, 1);
    assert!(after.confirmed());
    assert_eq!((after.invalidate(|_| true), after.validate()), (None, None));
}

#[test]
fn scenario_undefined_entry_is_validated_in_place_when_it_was_not_invalidated() {
    let l = two_slots();
    for raw in [
        [raw_of(2, UNDEFINED), BLANK],
        [raw_of(1, VALID), raw_of(2, UNDEFINED)],
    ] {
        let mut raw = raw;
        let standing = l.standing(&raw, 1);
        // The invalidation was refused (the fallback image header is not there) or failed.
        assert_eq!(standing.invalidate(|_| false), None);
        assert!(!standing.confirmed());
        let write = standing.validate().unwrap();
        program(&l, &mut raw, write);
        assert!(l.standing(&raw, 1).confirmed());
        assert_eq!(l.boot_slot(&raw), Some(1));
    }
}

#[test]
fn scenario_undefined_entry_without_a_fallback_is_left_alone() {
    // seq 1 and seq 3 are both ota_0: nothing to roll back to, as before the self-mark scheme.
    let l = two_slots();
    let raw: Raw = [raw_of(1, VALID), raw_of(3, UNDEFINED)];
    let standing = l.standing(&raw, 0);
    assert!(standing.confirmed());
    assert_eq!(
        (standing.invalidate(|_| true), standing.validate()),
        (None, None)
    );
    // The bundled bootloader's own entry for a blank otadata is Valid; an Undefined one for the default
    // slot with nothing else is the same case.
    let raw: Raw = [raw_of(1, UNDEFINED), BLANK];
    let standing = l.standing(&raw, 0);
    assert!(standing.confirmed());
    assert_eq!(
        (standing.invalidate(|_| true), standing.validate()),
        (None, None)
    );
}

/// Spec scenario "Unconfirmed entry states": the entry that selects the running slot is
/// undefined with a previous image, new, pending verification, or invalidated by this image. The
/// admission refuses on `confirmed: false` (`api`, `scenario_upload_right_after_an_ota_boot`).
#[test]
fn scenario_unconfirmed_entry_states() {
    let l = two_slots();
    for state in [UNDEFINED, NEW, PENDING, INVALID] {
        let raw: Raw = [raw_of(1, VALID), raw_of(2, state)];
        assert!(
            !l.standing(&raw, 1).confirmed() && !l.image_confirmed(&raw, Some(1)),
            "state {state:#x} with a previous image is unconfirmed"
        );
    }
    let raw: Raw = [raw_of(1, VALID), raw_of(2, VALID)];
    assert!(l.image_confirmed(&raw, Some(1)));
}

/// Safety review 4.6 item S3: a unit that cannot roll back never runs the mark's write, so it
/// counts as confirmed for the record formats. Here the image running from no OTA slot (a factory
/// app, `running` None) under any entries; a table with no OTA layout is the glue's case.
#[test]
fn an_image_in_no_ota_slot_counts_as_confirmed() {
    let l = layout(2, true);
    for raw in [
        [BLANK, BLANK],
        [raw_of(1, VALID), raw_of(2, UNDEFINED)],
        [raw_of(1, INVALID), raw_of(2, NEW)],
    ] {
        assert!(l.image_confirmed(&raw, None));
    }
}

#[test]
fn scenario_previous_image_reports_the_failed_update() {
    let l = two_slots();
    // After the fallback: seq 1 (ota_0) is the active entry, seq 2 (ota_1) was invalidated.
    let raw: Raw = [raw_of(1, VALID), raw_of(2, INVALID)];
    let standing = l.standing(&raw, 0);
    assert!(standing.confirmed(), "the previous image is itself Valid");
    assert!(standing.last_update_failed);
    assert_eq!(
        (standing.invalidate(|_| true), standing.validate()),
        (None, None)
    );
    // Blank other sector: the default slot booted, the failed entry is the only one.
    let raw: Raw = [raw_of(2, INVALID), BLANK];
    let standing = l.standing(&raw, 0);
    assert!(standing.confirmed() && standing.last_update_failed);
    // A rollback-capable bootloader's Aborted counts too.
    let raw: Raw = [raw_of(1, VALID), raw_of(2, ABORTED)];
    assert!(l.standing(&raw, 0).last_update_failed);
    // A healthy history does not.
    let raw: Raw = [raw_of(1, VALID), raw_of(2, VALID)];
    assert!(!l.standing(&raw, 1).last_update_failed);
    assert!(!l.standing(&raw, 1).invalidate(|_| true).is_some());
    // The next switch overwrites the dead entry's sector (it is not the active one), with a
    // sequence above the dead one's too.
    let raw: Raw = [raw_of(1, VALID), raw_of(2, INVALID)];
    let w = switch_entry(&raw, 2, 1).unwrap();
    assert_eq!(w.sector, 1);
    assert_eq!(parse_entry(&w.bytes).unwrap().seq, 4);
}

#[test]
fn rollback_bootloader_states_are_left_to_the_bootloader_and_the_erase_path() {
    let l = two_slots();
    for state in [NEW, PENDING] {
        let raw: Raw = [raw_of(1, VALID), raw_of(2, state)];
        let standing = l.standing(&raw, 1);
        assert!(!standing.confirmed());
        assert_eq!(
            standing.invalidate(|_| true),
            None,
            "0 and 1 cannot become 3 without an erase"
        );
        assert_eq!(standing.validate(), None);
        assert_eq!(standing.needs_rewrite(), Some(1));
    }
}

#[test]
fn entries_for_another_slot_are_not_the_running_images_own() {
    let l = two_slots();
    // ota_1 runs but the bootloader's entry selects ota_0: not ours to touch or to call confirmed.
    let raw: Raw = [raw_of(1, VALID), BLANK];
    let standing = l.standing(&raw, 1);
    assert_eq!(standing.own, None);
    assert!(!standing.confirmed());
    assert_eq!(
        (standing.invalidate(|_| true), standing.validate()),
        (None, None)
    );
}

#[test]
fn scenario_normal_boot_writes_nothing_to_otadata() {
    // The entry of the running slot is already Valid (or an unknown value the bootloader boots
    // that no cut of an invalidation leaves: bit 0 or 1 clear): neither the boot path nor the
    // mark has anything to write.
    let l = two_slots();
    for state in [VALID, 6, 0x1234_5678] {
        for (raw, running) in [
            ([raw_of(1, state), BLANK], 0),
            ([raw_of(1, VALID), raw_of(2, state)], 1),
            ([raw_of(3, state), raw_of(2, VALID)], 0),
        ] {
            let standing = l.standing(&raw, running);
            assert_eq!(standing.invalidate(|_| true), None, "{raw:?}");
            assert_eq!(standing.validate(), None, "{raw:?}");
            assert_eq!(standing.needs_rewrite(), None, "{raw:?}");
            assert!(standing.confirmed());
        }
    }
}

#[test]
fn scenario_blank_otadata_nothing_written() {
    // No entry at all, or none for the running slot: nothing to invalidate, validate or rewrite.
    let l = two_slots();
    for (raw, running) in [
        ([BLANK, BLANK], 0),
        ([BLANK, BLANK], 1),
        ([raw_of(2, VALID), BLANK], 0),
    ] {
        let standing = l.standing(&raw, running);
        assert_eq!(standing.invalidate(|_| true), None);
        assert_eq!(standing.validate(), None);
        assert_eq!(standing.needs_rewrite(), None);
    }
    // Garbage that is no entry (bad CRC) is not an entry either.
    let mut torn = raw_of(2, UNDEFINED);
    torn[28] ^= 1;
    let standing = l.standing(&[torn, BLANK], 1);
    assert_eq!(
        (
            standing.invalidate(|_| true),
            standing.validate(),
            standing.needs_rewrite()
        ),
        (None, None, None)
    );
}

#[test]
fn scenario_new_under_a_bootloader_without_rollback_is_rewritten_invalid_then_validated_in_place() {
    // An upstream /update with rollback in its app leaves `New`; a bootloader with rollback would have
    // turned it into `PendingVerify`, so `New` at run time means no rollback below us.
    let l = two_slots();
    let raw: Raw = [raw_of(1, VALID), raw_of(2, NEW)];
    let standing = l.standing(&raw, 1);
    assert_eq!(
        standing.invalidate(|_| true),
        None,
        "0 cannot become 3 in place"
    );
    assert_eq!(standing.invalidate_by_rewrite(&raw, |_| false), None);
    let rewrite = standing
        .invalidate_by_rewrite(&raw, |_| true)
        .expect("a fallback exists");
    assert_eq!((rewrite.sector, rewrite.at), (1, 0xf000));
    assert_eq!(
        rewrite.bytes,
        raw_of(2, INVALID),
        "only the state word differs"
    );
    let mut after = raw;
    after[rewrite.sector] = rewrite.bytes;
    assert_eq!(l.boot_slot(&after), Some(0));
    // Then the mark is a word write: the update costs one erase in all.
    let standing = l.standing(&after, 1);
    assert_eq!(standing.needs_rewrite(), None);
    let write = standing.validate().expect("validate in place");
    program(&l, &mut after, write);
    assert_eq!(l.boot_slot(&after), Some(1));
    // PendingVerify is left to the bootloader that set it (it aborts the entry at the next boot).
    let raw: Raw = [raw_of(1, VALID), raw_of(2, PENDING)];
    let standing = l.standing(&raw, 1);
    assert_eq!(standing.invalidate_by_rewrite(&raw, |_| true), None);
    assert_eq!(standing.needs_rewrite(), Some(1));
    // New with no fallback: nothing to roll back to, nothing written at boot.
    let raw: Raw = [raw_of(1, VALID), raw_of(3, NEW)];
    assert_eq!(
        l.standing(&raw, 0).invalidate_by_rewrite(&raw, |_| true),
        None
    );
}

// --- properties ----------------------------------------------------------------------------------

fn arb_state() -> impl Strategy<Value = u32> {
    prop_oneof![
        Just(UNDEFINED),
        Just(NEW),
        Just(PENDING),
        Just(VALID),
        Just(INVALID),
        Just(ABORTED),
        any::<u32>(),
    ]
}

fn arb_entry() -> impl Strategy<Value = [u8; OTA_ENTRY_LEN]> {
    prop_oneof![
        1 => Just(BLANK),
        6 => (prop_oneof![3 => 1..8u32, 1 => any::<u32>()], arb_state()).prop_map(|(s, st)| raw_of(s, st)),
        1 => proptest::array::uniform32(any::<u8>()),
    ]
}

/// `Undefined`, or what a cut inside its invalidation leaves (a superset of the bits of 3).
fn unmarked(state: ImageState) -> bool {
    match state {
        ImageState::Undefined => true,
        ImageState::Unknown(v) => v & INVALID == INVALID,
        _ => false,
    }
}

/// Intermediate values of a word program from `current` to `target` (only clears bits): every
/// superset of `target`'s bits inside `current`'s.
fn torn_word(current: u32, target: u32, extra: u32) -> u32 {
    target | (extra & current & !target)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(20_000))]

    /// The invalidation is only offered with a fallback, writes a word that only clears bits, and
    /// whatever a cut leaves boots the new image (word not yet 3) or the fallback (word 3): never
    /// "no image", never an aborted-looking word.
    #[test]
    fn invalidation_is_safe_at_every_cut(
        a in arb_entry(), b in arb_entry(), n in 2..=4usize, factory in any::<bool>(),
        running in 0..4usize, extra in any::<u32>(),
    ) {
        let l = layout(n, factory);
        let running = running % n;
        let raw: Raw = [a, b];
        let standing = l.standing(&raw, running);
        let Some(write) = standing.invalidate(|_| true) else { return Ok(()); };
        let own = standing.own.expect("an invalidation is for the entry of the running slot");
        // `Undefined`, or a torn invalidation of it (a superset of the bits of 3).
        prop_assert!(unmarked(own.state), "{:?}", own.state);
        prop_assert_eq!(write.word, INVALID.to_le_bytes());
        prop_assert_eq!(write.sector, own.sector);
        // Before: the bootloader boots us.
        prop_assert_eq!(l.boot_slot(&raw), Some(running));
        let current = u32::from_le_bytes(raw[write.sector][24..28].try_into().unwrap());
        prop_assert_eq!(current & INVALID, INVALID);
        // After the full write: a slot that is not ours, nameable.
        let mut done = raw;
        program(&l, &mut done, write);
        let fallback = l.boot_slot(&done).expect("a fallback exists");
        prop_assert_ne!(fallback, running);
        prop_assert!(l.slot(fallback).is_some());
        // Any torn write: a superset of the bits of 3.
        let v = torn_word(current, INVALID, extra);
        prop_assert_ne!(v, ABORTED);
        let mut torn = raw;
        torn[write.sector][24..28].copy_from_slice(&v.to_le_bytes());
        let slot = l.boot_slot(&torn).expect("bootable");
        if v == INVALID {
            prop_assert_eq!(slot, fallback);
        } else {
            prop_assert_eq!(slot, running, "{:#x} is a state the bootloader boots", v);
        }
        // The other sector is never touched.
        prop_assert!(write.sector < 2);
    }

    /// `Invalid` -> `Valid` moves one bit; `Undefined` -> `Valid` any subset: every cut boots the
    /// running image (word 2 or an unknown value) or, if bit 0 is the only thing missing from a 3
    /// that was an `Invalid` entry, the previous image. After the full write the image is confirmed.
    #[test]
    fn validation_is_safe_at_every_cut(
        a in arb_entry(), b in arb_entry(), n in 2..=4usize, factory in any::<bool>(),
        running in 0..4usize, extra in any::<u32>(),
    ) {
        let l = layout(n, factory);
        let running = running % n;
        let raw: Raw = [a, b];
        let standing = l.standing(&raw, running);
        let Some(write) = standing.validate() else { return Ok(()); };
        let own = standing.own.expect("own entry");
        prop_assert_eq!(write.word, VALID.to_le_bytes());
        prop_assert!(own.state == ImageState::Invalid || unmarked(own.state));
        let current = u32::from_le_bytes(raw[write.sector][24..28].try_into().unwrap());
        let mut done = raw;
        program(&l, &mut done, write);
        prop_assert!(l.standing(&done, running).confirmed());
        prop_assert_eq!(l.boot_slot(&done), Some(running));
        // Torn: only bit 0 is in doubt from 3; from 0xFFFFFFFF several bits are.
        let v = torn_word(current, VALID, extra);
        if current == INVALID {
            prop_assert!(v == INVALID || v == VALID);
        }
        prop_assert_ne!(v, ABORTED);
        let mut torn = raw;
        torn[write.sector][24..28].copy_from_slice(&v.to_le_bytes());
        // Never "no image": the bootloader picks this entry or the other one (or the default).
        prop_assert!(l.boot_slot(&torn).is_some() || factory);
    }

    /// Total on arbitrary bytes, and a write is only ever offered for an entry whose CRC holds.
    #[test]
    fn standing_is_total(
        a in proptest::array::uniform32(any::<u8>()), b in proptest::array::uniform32(any::<u8>()),
        n in 2..=16usize, factory in any::<bool>(), running in 0..16usize,
    ) {
        let l = layout(n, factory);
        let standing = l.standing(&[a, b], running % n);
        for write in [standing.invalidate(|_| true), standing.validate()].into_iter().flatten() {
            let raw = [a, b][write.sector];
            let seq = u32::from_le_bytes(raw[..4].try_into().unwrap());
            prop_assert_eq!(u32::from_le_bytes(raw[28..].try_into().unwrap()), seq_crc(seq));
            prop_assert_eq!(write.at % 4, 0);
        }
        let _ = standing.confirmed();
    }

    /// The failed-update flag needs a dead newer entry for another slot, and a live running image.
    #[test]
    fn a_failed_update_is_never_reported_for_a_live_newer_entry(
        seq in 1..1000u32, newer_state in arb_state(),
    ) {
        let l = two_slots();
        let older = raw_of(seq, VALID);
        let newer = raw_of(seq + 1, newer_state);
        let running = ((seq - 1) % 2) as usize;
        let standing = l.standing(&[older, newer], running);
        let dead = matches!(newer_state, INVALID | ABORTED);
        prop_assert_eq!(standing.last_update_failed, dead);
    }

    /// The whole cycle from a real switch: the entry `switch_entry` writes, invalidated, then
    /// validated, at every state of the previous entries.
    #[test]
    fn a_switch_then_the_self_mark_cycle(
        prev_seq in prop::option::of(1..100_000u32), prev_state in prop_oneof![Just(VALID), Just(UNDEFINED), Just(PENDING)],
        n in 2..=4usize, target_ix in any::<prop::sample::Index>(), active_sector in 0..2usize,
    ) {
        let l = layout(n, false);
        let mut raw: Raw = [BLANK, BLANK];
        if let Some(seq) = prev_seq {
            raw[active_sector] = raw_of(seq, prev_state);
        }
        let target = target_ix.index(n);
        let Some(switch) = switch_entry(&raw, n, target) else { return Ok(()); };
        raw[switch.sector] = switch.bytes;
        let previous_slot = l.boot_slot(&[raw[1 - switch.sector], BLANK]);
        prop_assert_eq!(l.boot_slot(&raw), Some(target));
        let standing = l.standing(&raw, target);
        let fallback_is_another_slot = previous_slot.is_some_and(|p| p != target);
        prop_assert_eq!(standing.confirmed(), !fallback_is_another_slot);
        match standing.invalidate(|_| true) {
            Some(write) => {
                prop_assert!(fallback_is_another_slot);
                program(&l, &mut raw, write);
                prop_assert_eq!(l.boot_slot(&raw), previous_slot);
            }
            None => prop_assert!(!fallback_is_another_slot),
        }
        match l.standing(&raw, target).validate() {
            Some(write) => program(&l, &mut raw, write),
            None => prop_assert!(!fallback_is_another_slot),
        }
        prop_assert_eq!(l.boot_slot(&raw), Some(target));
        prop_assert!(l.standing(&raw, target).confirmed());
    }

    /// The only entries a boot or a mark ever writes are an `Undefined` one (word write), an `Invalid`
    /// one this image made (word write) and a `New` or `PendingVerify` one (the rollback bootloader's
    /// states: erase and rewrite). Any other state, any sectors: no write of any kind.
    #[test]
    fn nothing_is_written_unless_the_entry_awaits_the_first_boot_marks(
        a in arb_entry(), b in arb_entry(), n in 2..=4usize, running in 0..4usize,
    ) {
        let l = layout(n, false);
        let standing = l.standing(&[a, b], running % n);
        let writes = standing.invalidate(|_| true).is_some() || standing.validate().is_some()
            || standing.needs_rewrite().is_some();
        let state = standing.own.map(|o| o.state);
        let pending = matches!(
            state,
            Some(ImageState::Invalid | ImageState::New | ImageState::PendingVerify)
        ) || state.is_some_and(unmarked);
        prop_assert!(!writes || pending, "{state:?}");
        // Never a word write and an erase for the same entry.
        prop_assert!(
            !(standing.needs_rewrite().is_some()
                && (standing.invalidate(|_| true).is_some() || standing.validate().is_some()))
        );
    }

    /// The rewrite is an erase and a 32-byte write: a cut inside either leaves the old entry (the new
    /// image boots) or one the bootloader ignores (the other sector: the previous image).
    #[test]
    fn rewrite_cuts_boot_the_new_image_or_the_previous_one(
        prev in 1..1000u32, erase_keep in 0..=OTA_ENTRY_LEN, cut in 0..=OTA_ENTRY_LEN,
        n in 2..=4usize,
    ) {
        let l = layout(n, false);
        let new = prev + 1;
        let running = ((new - 1) as usize) % n;
        let raw: Raw = [raw_of(prev, VALID), raw_of(new, NEW)];
        let standing = l.standing(&raw, running);
        let Some(rewrite) = standing.invalidate_by_rewrite(&raw, |_| true) else { return Ok(()); };
        let previous = l.boot_slot(&[raw[0], BLANK]);
        let allowed = [Some(running), previous];
        // A cut during the erase: any prefix of the old bytes, then erased ones.
        let mut erased = raw;
        erased[rewrite.sector][erase_keep..].fill(0xFF);
        prop_assert!(allowed.contains(&l.boot_slot(&erased)));
        // A cut during the write: a prefix of the new bytes on the erased sector.
        let mut torn = raw;
        torn[rewrite.sector] = [0xFF; OTA_ENTRY_LEN];
        torn[rewrite.sector][..cut].copy_from_slice(&rewrite.bytes[..cut]);
        prop_assert!(allowed.contains(&l.boot_slot(&torn)));
        // Done: the previous image.
        let mut done = raw;
        done[rewrite.sector] = rewrite.bytes;
        prop_assert_eq!(l.boot_slot(&done), previous);
    }

    /// Safety review 2.8, item 4: every value a cut inside the invalidation (`0xFFFFFFFF` -> `3`)
    /// can leave is handled as the `Undefined` entry it was. The bootloader still boots the new
    /// image, which is not confirmed (an update is refused, record formats wait), writes `3` over
    /// the torn word again (bits cleared only), and marks `2` at 30 s; with no fallback nothing is
    /// written and the image counts as confirmed, as for `Undefined`.
    #[test]
    fn a_torn_invalidation_is_invalidated_again(
        extra in any::<u32>(), new in 3..100_000u32, fallback in any::<bool>(),
    ) {
        let l = two_slots();
        let torn = torn_word(UNDEFINED, INVALID, extra);
        prop_assume!(torn != INVALID);
        let running = ((new - 1) % 2) as usize;
        // The other sector selects the other slot (a fallback), or the same one (none).
        let other = raw_of(if fallback { new - 1 } else { new - 2 }, VALID);
        let mut raw: Raw = [other, raw_of(new, torn)];
        prop_assert_eq!(l.boot_slot(&[other, BLANK]) != Some(running), fallback);
        prop_assert_eq!(l.boot_slot(&raw), Some(running), "{:#x} boots like Undefined", torn);
        let standing = l.standing(&raw, running);
        prop_assert_eq!(standing.confirmed(), !fallback);
        prop_assert!(standing.needs_rewrite().is_none());
        match standing.invalidate(|_| true) {
            Some(write) => {
                prop_assert!(fallback);
                prop_assert_eq!(write.sector, 1);
                program(&l, &mut raw, write);
                prop_assert_eq!(l.boot_slot(&raw), Some(1 - running));
                let marked = l.standing(&raw, running).validate().expect("mark");
                program(&l, &mut raw, marked);
                prop_assert_eq!(l.boot_slot(&raw), Some(running));
                prop_assert!(l.standing(&raw, running).confirmed());
            }
            None => {
                prop_assert!(!fallback);
                prop_assert_eq!(standing.validate(), None);
            }
        }
    }
}
