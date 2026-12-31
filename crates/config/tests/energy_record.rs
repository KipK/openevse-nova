//! The version of every record kind, and the energy record (m2-phases-energy-meter D4).
mod common;

use common::*;
use config::{
    current_version, decode, decode_energy, encode, ConfigManager, DecodeError, EnergyBoot,
    EnergyRecord, Record, RecordKey, RecordStatus,
};
use proptest::prelude::*;

fn energy_payload(e: &EnergyRecord) -> Vec<u8> {
    let mut p = varint(e.total_mwh);
    p.extend(varint(e.session_mwh));
    p.extend(varint(u64::from(e.session_time_s)));
    p.push(u8::from(e.session_open));
    p.push(u8::from(e.importable));
    p
}

fn sample() -> EnergyRecord {
    EnergyRecord {
        total_mwh: 123_456_789_012,
        session_mwh: 7_400_000,
        session_time_s: 3_600,
        session_open: true,
        importable: false,
        session_started_at_s: 0,
    }
}

/// 2027-01-01 10:00:00 UTC.
const TEN: u32 = 1_798_797_600;

/// The bytes of `sample` with these entries.
fn sample_with(entries: &[u8]) -> Vec<u8> {
    with_entries(&stored(6, &energy_payload(&sample())), entries)
}

fn dated(session_started_at_s: u32) -> EnergyRecord {
    EnergyRecord {
        session_started_at_s,
        ..sample()
    }
}

/// m4-session-history D2. The record of an earlier image has no date: the golden bytes of
/// `energy_record_matches_its_golden_bytes`.
#[test]
fn the_date_of_the_session_is_entry_1() {
    let bytes = encode(&Record::Energy(dated(TEN))).expect("encodes");
    let entry_1 = entry(1, &varint(u64::from(TEN)));
    assert_eq!(bytes.as_slice(), sample_with(&entry_1));
    assert_eq!(decode_energy(&bytes), Ok(dated(TEN)));
}

#[test]
fn a_record_of_a_newer_image_keeps_the_date() {
    let entries = [entry(1, &varint(u64::from(TEN))), entry(2, b"new")].concat();
    assert_eq!(decode_energy(&sample_with(&entries)), Ok(dated(TEN)));
}

#[test]
fn a_damaged_date_makes_the_record_unreadable() {
    let too_large = varint(u64::from(u32::MAX) + 1);
    for value in [&[][..], &[1, 1], &[0x80], &too_large] {
        assert_eq!(
            decode_energy(&sample_with(&entry(1, value))),
            Err(DecodeError::Payload),
            "{value:?}"
        );
    }
}

#[test]
fn scenario_newer_version_of_each_kind_reads_as_unreadable() {
    for key in RecordKey::ALL {
        let current = match key {
            // The records with an HTTP input: `http_inputs.rs`, and `overrun_record.rs`.
            RecordKey::Mqtt => 0x82,
            RecordKey::Vehicle => 0x81,
            _ => 0x80,
        };
        assert_eq!(current_version(key), current, "{key:?}");
        let next = current + 1;
        let bytes = envelope(key as u8, next, &[0, 0, 0]);
        assert_eq!(
            decode(key, &bytes).err(),
            Some(DecodeError::NewerVersion(next)),
            "{key:?}"
        );
        assert_eq!(
            decode(key, &envelope(key as u8, 0, &[0])).err(),
            Some(DecodeError::EarlierVersion(0)),
            "{key:?}"
        );
    }
}

#[test]
fn energy_record_matches_its_golden_bytes() {
    let e = sample();
    let bytes = encode(&Record::Energy(e)).expect("encodes");
    assert_eq!(bytes.as_slice(), stored(6, &energy_payload(&e)));
    assert_eq!(decode_energy(&bytes), Ok(e));
    assert!(matches!(decode(RecordKey::Energy, &bytes), Ok(Record::Energy(d)) if d == e));
}

#[test]
fn energy_record_extremes_fit_the_budget() {
    let e = EnergyRecord {
        total_mwh: u64::MAX,
        session_mwh: u64::MAX,
        session_time_s: u32::MAX,
        session_open: true,
        importable: true,
        session_started_at_s: u32::MAX,
    };
    let bytes = encode(&Record::Energy(e)).expect("encodes");
    assert!(bytes.len() <= 41, "{}", bytes.len());
    assert_eq!(decode_energy(&bytes), Ok(e));
}

#[test]
fn energy_record_with_crc_damage_is_unreadable() {
    let good = encode(&Record::Energy(sample())).expect("encodes");
    for i in 0..good.len() {
        for bit in [0x01u8, 0x80] {
            let mut bad = good.to_vec();
            bad[i] ^= bit;
            assert!(decode_energy(&bad).is_err(), "byte {i}");
        }
    }
}

#[test]
fn energy_record_with_trailing_or_missing_payload_is_unreadable() {
    let mut p = energy_payload(&sample());
    p.push(0);
    assert_eq!(decode_energy(&stored(6, &p)), Err(DecodeError::Payload));
    p.truncate(p.len() - 3);
    assert_eq!(decode_energy(&stored(6, &p)), Err(DecodeError::Payload));
}

#[test]
fn energy_record_under_another_key_is_unreadable() {
    let bytes = stored(1, &energy_payload(&sample()));
    assert_eq!(decode_energy(&bytes), Err(DecodeError::WrongKey));
}

#[test]
fn scenario_absent_energy_starts_from_zero_without_a_warning() {
    let boot = EnergyBoot::load(None);
    assert_eq!(boot.record, EnergyRecord::ZERO);
    assert!(boot.record.importable && !boot.record.session_open);
    assert!(!boot.unreadable);
}

#[test]
fn scenario_unreadable_energy_starts_from_zero_with_the_indication() {
    for bytes in [
        &[][..],
        &[6, 0x80, 0][..],
        &envelope(6, 0x81, &energy_payload(&sample()))[..],
    ] {
        let boot = EnergyBoot::load(Some(bytes));
        assert_eq!(boot.record, EnergyRecord::ZERO);
        assert!(boot.unreadable);
    }
}

#[test]
fn a_stored_energy_record_is_loaded_at_boot_and_never_blocks_anything() {
    let bytes = encode(&Record::Energy(sample())).expect("encodes");
    let m = ConfigManager::load(&[(RecordKey::Energy, &bytes)], [1, 2, 3]);
    assert_eq!(m.boot_status(RecordKey::Energy), RecordStatus::Loaded);
    assert_eq!(m.boot_energy().record, sample());
    assert!(!m.boot_energy().unreadable);

    let m = ConfigManager::load(&[(RecordKey::Energy, &[1, 2][..])], [1, 2, 3]);
    assert!(matches!(
        m.boot_status(RecordKey::Energy),
        RecordStatus::Unreadable(_)
    ));
    assert_eq!(m.boot_energy().record, EnergyRecord::ZERO);
    assert!(m.boot_energy().unreadable);
    // The configuration records are unaffected by the meter.
    assert_eq!(m.boot_status(RecordKey::User), RecordStatus::Absent);
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_and_loaded_values_round_trip(
        bytes in proptest::collection::vec(any::<u8>(), 0..64)
    ) {
        if let Ok(e) = decode_energy(&bytes) {
            let again = encode(&Record::Energy(e)).expect("encodes");
            prop_assert_eq!(decode_energy(&again), Ok(e));
        }
        let _ = EnergyBoot::load(Some(&bytes));
    }

    #[test]
    fn any_meter_round_trips(
        total in any::<u64>(), session in any::<u64>(), time in any::<u32>(),
        open in any::<bool>(), importable in any::<bool>(), started in any::<u32>()
    ) {
        let e = EnergyRecord {
            total_mwh: total, session_mwh: session, session_time_s: time,
            session_open: open, importable, session_started_at_s: started,
        };
        let bytes = encode(&Record::Energy(e)).expect("encodes");
        prop_assert_eq!(decode_energy(&bytes), Ok(e));
    }
}
