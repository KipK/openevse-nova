//! The access settings and the badges (change `m4-rfid`, task 2.4, spec `config`, design D5). L1.
//!
//! Oracles: records are built by the independent builder of `common`; the manager is driven over a
//! `BTreeMap` flash.
mod common;

use common::rig::{damaged, load, unit, Flash, Rig};
use common::*;
use config::{
    decode, encode, Completion, ConfigManager, DecodeError, Op, OpResult, Record, RecordKey,
    RecordStatus, RfidError, RfidSettings, RfidShare, Step, RESET_ORDER, ROLLBACK_KINDS,
    ROLLBACK_SAFE,
};
use evse_core::charger::{BadgeTap, RfidInput, RfidPolicy};
use proptest::prelude::*;

const RFID: u8 = 9;

fn installed() -> Flash {
    unit(&installer_bytes(32_000))
}

fn with_record(record: Vec<u8>) -> Flash {
    let mut flash = installed();
    flash.insert(RFID, record);
    flash
}

fn settings(record: &[u8]) -> Result<RfidSettings, DecodeError> {
    match decode(RecordKey::Rfid, record)? {
        Record::Rfid(r) => Ok(r),
        other => panic!("{other:?}"),
    }
}

fn names(m: &ConfigManager) -> Vec<(u8, String)> {
    (m.rfid().badges())
        .map(|(slot, name)| (slot, name.to_string()))
        .collect()
}

/// Stages with `stage`, performs the writes, and gives the completion.
fn run(
    r: &mut Rig,
    stage: impl FnOnce(&mut ConfigManager) -> Result<(), RfidError>,
) -> Result<(), RfidError> {
    stage(&mut r.m)?;
    r.completions.clear();
    r.flush();
    assert_eq!(r.completions, [Completion::RfidStored]);
    Ok(())
}

fn add(r: &mut Rig, name: &str, number: &[u8]) -> Result<(), RfidError> {
    run(r, |m| m.stage_rfid_add(name, number))
}

fn remove(r: &mut Rig, name: &str) -> Result<(), RfidError> {
    run(r, |m| m.stage_rfid_remove(name))
}

fn flags(r: &mut Rig, required: bool, remote: bool) -> Result<(), RfidError> {
    run(r, |m| m.stage_rfid_flags(required, remote))
}

/// The number of 10 bytes and the name of 20 of place `i`.
fn entry_of(i: u8) -> ([u8; 10], String) {
    (
        [0, i, i, i, i, i, i, i, i, i],
        format!("badge number {i:07}"),
    )
}

#[test]
fn scenario_older_installation() {
    let r = Rig::marked(installed());
    assert_eq!(r.m.boot_status(RecordKey::Rfid), RecordStatus::Absent);
    assert_eq!(r.m.rfid_policy(), RfidPolicy::FREE);
    assert_eq!(*r.m.rfid(), RfidSettings::default());
}

#[test]
fn the_record_is_read_and_written_as_the_independent_builder_says() {
    let bytes = golden_rfid_bytes();
    assert_eq!(bytes, golden("rfid_80.bin"));
    assert_eq!(bytes.len(), 520);
    let r = settings(&bytes).expect("valid");
    assert!(r.required() && r.remote_start());
    let badges: Vec<_> = r.badges().collect();
    let expected = [(0, "Alice"), (5, "Zo\u{e9}"), (15, "Twenty bytes of name")];
    assert_eq!(badges, expected);
    assert_eq!(encode(&Record::Rfid(r)).expect("fits")[..], bytes[..]);
}

#[test]
fn scenario_full_list() {
    let mut r = Rig::marked(installed());
    for i in 0..16 {
        let (number, name) = entry_of(i);
        assert_eq!(name.len(), 20);
        add(&mut r, &name, &number).expect("room");
    }
    flags(&mut r, true, true).expect("badges exist");
    assert_eq!(r.flash[&RFID].len(), 520);
    let mut r = Rig::marked(r.flash);
    for i in 0..16 {
        let (number, _) = entry_of(i);
        assert_eq!(r.m.rfid().slot_of(&number), Some(i), "place {i}");
    }
    assert_eq!(
        r.m.rfid_add_allowed("one more"),
        Err(RfidError::Full),
        "before the badge is presented"
    );
    assert_eq!(
        r.m.stage_rfid_add("one more", &[1; 7]),
        Err(RfidError::Full)
    );
}

#[test]
fn scenario_exact_match() {
    let mut r = Rig::marked(installed());
    add(&mut r, "seven", &[0, 0, 1, 2, 3, 4, 5]).unwrap();
    add(&mut r, "four", &[0, 0, 0, 1]).unwrap();
    let list = r.m.rfid();
    assert_eq!(list.slot_of(&[0, 0, 1, 2, 3, 4, 5]), Some(0));
    assert_eq!(list.slot_of(&[0, 0, 1, 2]), None);
    assert_eq!(list.slot_of(&[0, 0, 0, 1]), Some(1));
    // Leading zeros are part of the number.
    assert_eq!(list.slot_of(&[1]), None);
    assert_eq!(list.slot_of(&[0, 0, 1]), None);
    assert_eq!(list.slot_of(&[0; 7]), None);
    assert_eq!(list.slot_of(&[]), None);
}

#[test]
fn invalid_numbers_and_names_are_refused() {
    let mut r = Rig::marked(installed());
    add(&mut r, "Alice", &[1, 2, 3, 4]).unwrap();
    for number in [
        &[][..],
        &[1; 3],
        &[1; 5],
        &[1; 8],
        &[1; 11],
        &[8, 2, 3, 4],
        &[0x88, 2, 3, 4],
    ] {
        let refused = r.m.stage_rfid_add("Bob", number);
        assert!(
            matches!(refused, Err(RfidError::Invalid(f)) if f.field == "number"),
            "{number:?} {refused:?}"
        );
    }
    // 0x08 and 0x88 say so only in a number of 4 bytes.
    add(&mut r, "eight", &[8, 2, 3, 4, 5, 6, 7]).unwrap();
    add(&mut r, "cascade", &[0x88, 2, 3, 4, 5, 6, 7]).unwrap();
    let long = "x".repeat(21);
    // 11 characters of 2 bytes.
    let wide = "\u{e9}".repeat(11);
    for name in ["", "   ", "a\nb", "a\u{7f}", &long, &wide] {
        for refused in [
            r.m.rfid_add_allowed(name),
            r.m.stage_rfid_add(name, &[5; 4]),
        ] {
            assert!(
                matches!(refused, Err(RfidError::Invalid(f)) if f.field == "name"),
                "{name:?} {refused:?}"
            );
        }
    }
    assert_eq!(r.m.rfid_add_allowed("Alice"), Err(RfidError::NameTaken));
    assert_eq!(
        r.m.stage_rfid_add("Alice", &[5; 4]),
        Err(RfidError::NameTaken)
    );
    assert_eq!(
        r.m.stage_rfid_add("Bob", &[1, 2, 3, 4]),
        Err(RfidError::Known)
    );
    assert_eq!(r.m.stage_rfid_remove("Bob"), Err(RfidError::UnknownName));
    assert_eq!(r.m.stage_rfid_remove(&long), Err(RfidError::UnknownName));
    assert!(r.m.poll_write(r.now).is_none(), "nothing was queued");
}

/// A record that breaks a rule is unreadable, whatever wrote it.
#[test]
fn a_stored_record_that_breaks_a_rule_is_unreadable() {
    let a: (usize, &[u8], &[u8]) = (0, &[1, 2, 3, 4], b"Alice");
    let broken: [(&str, Vec<u8>); 9] = [
        (
            "same name",
            rfid_bytes(true, false, &[a, (1, &[5; 4], b"Alice")]),
        ),
        (
            "same number",
            rfid_bytes(true, false, &[a, (1, &[1, 2, 3, 4], b"Bob")]),
        ),
        ("blank name", rfid_bytes(true, false, &[(0, &[1; 4], b" ")])),
        ("control", rfid_bytes(true, false, &[(0, &[1; 4], b"a\tb")])),
        (
            "not UTF-8",
            rfid_bytes(true, false, &[(0, &[1; 4], &[0xFF])]),
        ),
        (
            "number length",
            rfid_bytes(true, false, &[(0, &[1; 5], b"Bob")]),
        ),
        (
            "name without number",
            rfid_bytes(false, false, &[(0, &[], b"Bob")]),
        ),
        ("required without badge", rfid_bytes(true, false, &[])),
        ("remote in free access", rfid_bytes(false, true, &[a])),
    ];
    for (what, record) in broken {
        assert!(settings(&record).is_err(), "{what}");
    }
    // A length past its field.
    for (at, len) in [(0, 11), (1, 21)] {
        let mut payload = payload_of(&rfid_bytes(true, false, &[a])).to_vec();
        payload[2 + at] = len;
        assert!(settings(&stored(RFID, &payload)).is_err(), "{at} {len}");
    }
    assert!(settings(&rfid_bytes(true, true, &[a])).is_ok());
}

#[test]
fn a_removal_moves_no_other_badge_and_revokes_its_place() {
    let mut r = Rig::marked(installed());
    for (name, n) in [("a", 1), ("b", 2), ("c", 3)] {
        add(&mut r, name, &[n; 4]).unwrap();
    }
    assert_eq!(r.m.take_rfid_revoked(), 0);
    remove(&mut r, "b").unwrap();
    assert_eq!(names(&r.m), [(0, "a".into()), (2, "c".into())]);
    assert_eq!(
        r.flash[&RFID],
        rfid_bytes(false, false, &[(0, &[1; 4], b"a"), (2, &[3; 4], b"c"),])
    );
    // A new badge takes the free place, still revoked until control takes it.
    add(&mut r, "d", &[4; 7]).unwrap();
    assert_eq!(r.m.rfid().slot_of(&[4; 7]), Some(1));
    assert_eq!(r.m.take_rfid_revoked(), 1 << 1);
    assert_eq!(r.m.take_rfid_revoked(), 0, "given once");
}

#[test]
fn required_needs_a_badge_and_keeps_the_last_one() {
    let mut r = Rig::marked(installed());
    assert_eq!(r.m.stage_rfid_flags(true, false), Err(RfidError::NoBadge));
    add(&mut r, "a", &[1; 4]).unwrap();
    add(&mut r, "b", &[2; 4]).unwrap();
    flags(&mut r, true, true).unwrap();
    remove(&mut r, "a").unwrap();
    assert_eq!(r.m.stage_rfid_remove("b"), Err(RfidError::LastBadge));
    // Free access clears remote start and keeps the list.
    flags(&mut r, false, true).unwrap();
    assert!(!r.m.rfid().required() && !r.m.rfid().remote_start());
    assert_eq!(names(&r.m), [(1, "b".into())]);
    flags(&mut r, false, false).unwrap();
    assert_eq!(names(&r.m), [(1, "b".into())]);
    remove(&mut r, "b").unwrap();
    assert_eq!(names(&r.m), []);
}

#[test]
fn each_flag_has_its_revision() {
    let mut r = Rig::marked(installed());
    let revs = |m: &ConfigManager| {
        let p = m.rfid_policy();
        (p.required_rev, p.remote_start_rev)
    };
    add(&mut r, "a", &[1; 4]).unwrap();
    assert_eq!(revs(&r.m), (0, 0));
    for (required, remote, expected) in [
        (true, false, (1, 0)),
        (true, false, (1, 0)),
        (true, true, (1, 1)),
        (false, false, (2, 2)),
        (true, true, (3, 3)),
        (true, false, (3, 4)),
    ] {
        flags(&mut r, required, remote).unwrap();
        assert_eq!(revs(&r.m), expected, "{required} {remote}");
        let p = r.m.rfid_policy();
        assert_eq!((p.required, p.remote_start), (required, remote));
    }
}

#[test]
fn scenario_failed_removal() {
    let mut r = Rig::marked(with_record(golden_rfid_bytes()));
    let (list, policy) = (r.m.rfid().clone(), r.m.rfid_policy());
    r.m.stage_rfid_remove("Alice").unwrap();
    let op = r.start();
    assert_eq!(*r.m.rfid(), list, "not before the store");
    assert_eq!(
        r.m.done(r.now, op.key(), OpResult::unlatched(false)),
        Some(Completion::RfidRefused)
    );
    assert_eq!((r.m.rfid(), r.m.rfid_policy()), (&list, policy));
    assert_eq!(r.m.take_rfid_revoked(), 0);
    assert!(r.m.poll_write(r.now).is_none(), "not retried");
}

#[test]
fn one_change_at_a_time() {
    let mut r = Rig::marked(installed());
    r.m.stage_rfid_add("a", &[1; 4]).unwrap();
    assert_eq!(r.m.stage_rfid_add("b", &[2; 4]), Err(RfidError::Busy));
    let op = r.start();
    assert_eq!(r.m.stage_rfid_flags(false, false), Err(RfidError::Busy));
    r.complete(&op);
    assert_eq!(r.completions, [Completion::RfidStored]);
    add(&mut r, "b", &[2; 4]).unwrap();
}

#[test]
fn only_a_claimed_unit_changes_access() {
    let mut r = Rig::marked(Flash::new());
    assert_eq!(r.m.stage_rfid_add("a", &[1; 4]), Err(RfidError::NotClaimed));
}

#[test]
fn scenario_corruption() {
    let older = rfid_bytes(false, false, &[(0, &[1; 4], b"a")]);
    let mut r = Rig::marked(with_record(damaged(golden_rfid_bytes())));
    assert!(matches!(
        r.m.boot_status(RecordKey::Rfid),
        RecordStatus::Unreadable(_)
    ));
    let blocked = RfidPolicy {
        record_ok: false,
        required: true,
        ..RfidPolicy::FREE
    };
    assert_eq!(r.m.rfid_policy(), blocked);
    assert_eq!(names(&r.m), []);
    assert_eq!(r.m.rfid_add_allowed("a"), Err(RfidError::Damaged));
    assert_eq!(r.m.stage_rfid_add("a", &[1; 4]), Err(RfidError::Damaged));
    assert_eq!(r.m.stage_rfid_remove("a"), Err(RfidError::Damaged));
    for (required, remote) in [(true, false), (true, true), (false, true)] {
        assert_eq!(
            r.m.stage_rfid_flags(required, remote),
            Err(RfidError::Damaged)
        );
    }
    assert!(r.m.poll_write(r.now).is_none());
    // A failed reset stays blocked.
    r.m.stage_rfid_flags(false, false).unwrap();
    let op = r.start();
    r.m.done(r.now, op.key(), OpResult::unlatched(false));
    assert_eq!(r.m.rfid_policy(), blocked);
    flags(&mut r, false, false).unwrap();
    assert_eq!(
        r.m.rfid_policy(),
        RfidPolicy {
            required_rev: 1,
            ..RfidPolicy::FREE
        }
    );
    assert_eq!(r.flash[&RFID], rfid_bytes(false, false, &[]));
    assert_ne!(r.flash[&RFID], older);
}

/// A damaged record never keeps an image from being confirmed (spec `config`).
#[test]
fn a_damaged_record_does_not_block_the_image_mark() {
    assert!(!RecordKey::Rfid.gates_image_mark());
    assert!(!ROLLBACK_KINDS.contains(&RecordKey::Rfid));
    assert!(ROLLBACK_SAFE.iter().all(|(k, _)| *k != RecordKey::Rfid));
}

#[test]
fn every_change_waits_for_the_image_mark() {
    for flash in [
        installed(),
        with_record(golden_rfid_bytes()),
        with_record(damaged(golden_rfid_bytes())),
    ] {
        let mut r = Rig::boot(flash);
        for refused in [
            r.m.rfid_add_allowed("b"),
            r.m.stage_rfid_add("b", &[1; 4]),
            r.m.stage_rfid_remove("Alice"),
            r.m.stage_rfid_flags(false, false),
        ] {
            assert_eq!(refused, Err(RfidError::ImageNotConfirmed));
        }
        assert!(r.m.poll_write(r.now).is_none());
        r.m.image_confirmed();
        flags(&mut r, false, false).expect("after the mark");
    }
}

#[test]
fn scenario_badges_erased() {
    let at = RESET_ORDER.iter().position(|k| *k == RecordKey::Vehicle);
    assert_eq!(RESET_ORDER[at.unwrap() + 1], RecordKey::Rfid);
    let mut r = Rig::marked(with_record(golden_rfid_bytes()));
    // A queued change is dropped.
    r.m.stage_rfid_remove("Alice").unwrap();
    r.m.factory_reset(r.now);
    assert_eq!(
        r.m.stage_rfid_flags(false, false),
        Err(RfidError::Resetting)
    );
    r.flush();
    assert_eq!(
        r.completions
            .iter()
            .filter(|c| **c == Completion::RfidRefused)
            .count(),
        1
    );
    assert!(r.m.reset_complete());
    assert!(!r.flash.contains_key(&RFID));
    let r = Rig::marked(r.flash);
    assert_eq!(r.m.rfid_policy(), RfidPolicy::FREE);
    assert_eq!(names(&r.m), []);
    assert!(!r.m.is_commissioned());
}

#[test]
fn a_store_that_ends_after_a_reset_began_is_not_applied() {
    let mut r = Rig::marked(with_record(golden_rfid_bytes()));
    r.m.stage_rfid_remove("Alice").unwrap();
    let op = r.start();
    let list = r.m.rfid().clone();
    r.m.factory_reset(r.now);
    assert_eq!(
        r.m.done(r.now, op.key(), OpResult::unlatched(true)),
        Some(Completion::RfidRefused)
    );
    assert_eq!(*r.m.rfid(), list);
    assert_eq!(r.m.take_rfid_revoked(), 0);
}

/// Spec "Badge numbers stay on the charger": nothing printed holds a number or a name.
#[test]
fn diagnostics_show_no_number_and_no_name() {
    let number = [201, 202, 203, 204];
    let record = rfid_bytes(true, false, &[(0, &number, b"Secretname")]);
    let mut m = load(&with_record(record.clone()));
    m.image_confirmed();
    let mut shown = format!("{m:?} {:?}", decode(RecordKey::Rfid, &record));
    m.stage_rfid_add("Othername", &[211, 212, 213, 214])
        .unwrap();
    shown += &format!("{m:?}");
    let step = m.poll_write(0);
    assert!(matches!(
        step,
        Some(Step::Run(Op::Write {
            key: RecordKey::Rfid,
            ..
        }))
    ));
    shown += &format!("{step:?} {m:?}");
    shown += &format!("{:?}", m.stage_rfid_remove("Secretname"));
    for secret in ["Secretname", "Othername", "201", "211", "83, 101"] {
        assert!(!shown.contains(secret), "{secret}: {shown}");
    }
}

#[derive(Clone, Debug)]
enum Change {
    Add(u8, u8),
    Remove(u8),
    Flags(bool, bool),
}

proptest! {
    /// Random changes and failed stores: the list and options never break a rule, a badge never
    /// moves, what is in force is what is stored, and a revision moves with its option only.
    #[test]
    fn random_changes_keep_the_rules(
        steps in prop::collection::vec((
            prop_oneof![
                (0..20u8, 0..20u8).prop_map(|(n, id)| Change::Add(n, id)),
                (0..20u8).prop_map(Change::Remove),
                any::<(bool, bool)>().prop_map(|(a, b)| Change::Flags(a, b)),
            ],
            prop::bool::weighted(0.8),
        ), 0..80)
    ) {
        let mut r = Rig::marked(installed());
        for (change, ok) in steps {
            let before = (r.m.rfid().clone(), r.m.rfid_policy(), names(&r.m));
            let staged = match change {
                Change::Add(n, id) => r.m.stage_rfid_add(&format!("n{n}"), &[id, 1, 2, 3, 4, 5, 6]),
                Change::Remove(n) => r.m.stage_rfid_remove(&format!("n{n}")),
                Change::Flags(a, b) => r.m.stage_rfid_flags(a, b),
            };
            if staged.is_err() {
                prop_assert!(r.m.poll_write(r.now).is_none());
                continue;
            }
            let op = r.start();
            if ok {
                r.complete(&op);
            } else {
                r.m.done(r.now, op.key(), OpResult::unlatched(false));
                prop_assert_eq!(r.m.rfid(), &before.0);
                prop_assert_eq!(r.m.rfid_policy(), before.1);
            }
            let list = r.m.rfid();
            let now = names(&r.m);
            prop_assert!(!list.required() || !now.is_empty());
            prop_assert!(list.required() || !list.remote_start());
            for (slot, name) in &before.2 {
                if let Some((at, _)) = now.iter().find(|(_, n)| n == name) {
                    prop_assert_eq!(at, slot, "moved");
                }
            }
            let (old, new) = (before.1, r.m.rfid_policy());
            prop_assert_eq!(old.required != new.required, old.required_rev != new.required_rev);
            prop_assert_eq!(
                old.remote_start != new.remote_start,
                old.remote_start_rev != new.remote_start_rev
            );
            if let Some(stored) = r.flash.get(&RFID) {
                prop_assert_eq!(&settings(stored).unwrap(), r.m.rfid());
            }
        }
    }

    /// Any content of an intact record: read or refused, never a panic; what is read is written
    /// back as a record that reads the same.
    #[test]
    fn any_intact_record_is_read_or_refused(
        head in any::<(bool, bool)>(),
        slots in prop::collection::vec((
            0..13u8, 0..23u8, prop::array::uniform10(0..3u8), "[a-c \n]{20}",
        ), 16)
    ) {
        let mut payload = vec![u8::from(head.0), u8::from(head.1)];
        for (i, (number_len, name_len, number, name)) in slots.iter().enumerate() {
            // Mostly empty, so that some records pass.
            let used = i < 3;
            payload.push(if used { *number_len } else { 0 });
            payload.push(if used { *name_len } else { 0 });
            payload.extend(number);
            payload.extend(name.as_bytes());
        }
        if let Ok(read) = settings(&stored(RFID, &payload)) {
            let again = encode(&Record::Rfid(read.clone())).expect("valid");
            prop_assert_eq!(settings(&again), Ok(read));
        }
    }
}

/// What the control turn is given: closed until a policy is published, the revoked places and the
/// tap once, the policy and the last poll every time.
#[test]
fn the_shared_cell_gives_the_tap_and_the_revoked_places_once() {
    let mut share = RfidShare::CLOSED;
    let closed = RfidInput {
        policy: RfidPolicy::default(),
        ..RfidInput::default()
    };
    assert_eq!(share.take(), closed);
    share.publish(RfidPolicy::FREE, 0);
    assert_eq!(share.polled_at_ms(), None);
    share.polled(10);
    assert_eq!(share.polled_at_ms(), Some(10));
    share.tap(1, 11);
    share.tap(2, 12);
    let taken = share.take();
    assert_eq!(taken.tap, Some(BadgeTap { slot: 2, at_ms: 12 }), "latest");
    let again = share.take();
    assert_eq!((again.tap, again.polled_at_ms), (None, Some(10)));
    assert_eq!(again.policy, RfidPolicy::FREE);
    share.tap(2, 13);
    share.scan_started();
    let stop = share.take().tap;
    assert_eq!(stop, Some(BadgeTap { slot: 2, at_ms: 0 }), "only a stop");
    share.scan_started();
    assert_eq!(share.take().tap, None);
}

/// An edit racing a tap: only the tap of an emptied place loses its right to start, and a badge
/// stored there since does not bring back the grant of the one before.
#[test]
fn an_edit_ages_a_waiting_tap_of_its_place_only() {
    let mut r = Rig::marked(with_record(golden_rfid_bytes()));
    add(&mut r, "Carol", &[9, 9, 9, 9]).unwrap();
    let mut share = RfidShare::CLOSED;
    let publish = |share: &mut RfidShare, m: &mut ConfigManager| {
        share.publish(m.rfid_policy(), m.take_rfid_revoked())
    };
    publish(&mut share, &mut r.m);
    share.take();
    let alice = r.m.rfid().badges().find(|(_, n)| *n == "Alice").unwrap().0;
    let carol = r.m.rfid().slot_of(&[9, 9, 9, 9]).unwrap();

    share.tap(carol, 1);
    remove(&mut r, "Alice").unwrap();
    publish(&mut share, &mut r.m);
    let kept = share.take().tap;
    assert_eq!(
        kept,
        Some(BadgeTap {
            slot: carol,
            at_ms: 1
        })
    );

    share.tap(carol, 2);
    remove(&mut r, "Carol").unwrap();
    publish(&mut share, &mut r.m);
    // Two more stores before a turn: the places add up, also once reused.
    add(&mut r, "Dave", &[7, 7, 7, 7]).unwrap();
    publish(&mut share, &mut r.m);
    remove(&mut r, "Zo\u{e9}").unwrap();
    publish(&mut share, &mut r.m);
    let taken = share.take();
    assert_eq!(
        taken.tap,
        Some(BadgeTap {
            slot: carol,
            at_ms: 0
        }),
        "only a stop"
    );
    assert_eq!(r.m.rfid().slot_of(&[7, 7, 7, 7]), Some(alice));
    assert_eq!(taken.revoked, 1 << carol | 1 << 5);
    assert_eq!(share.take().revoked, 0);
}
