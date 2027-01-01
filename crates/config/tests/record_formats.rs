//! Which records are written before the image mark (`m1-ota` D7, evolve-nvs-config D4), and storage
//! that an earlier format left (D5). L1.
//!
//! Every kind of the previous image is in [`ROLLBACK_SAFE`] at its current version, so a "fake new
//! kind" is a set that leaves a kind out.
mod common;

use common::*;
use config::{
    current_version, decode_installer, decode_user, storage_not_converted, Completion,
    ConfigManager, DecodeError, Op, OpResult, PinStatus, RecordFormat, RecordKey, RecordStatus,
    Secret, StageError, Step, SystemConfig, ROLLBACK_SAFE,
};
use evse_core::charger::{LimitValue, Mode, SessionLimit, UserSettings};

const DEVICE_ID: [u8; 3] = [1, 2, 3];
const PSK: &str = "k7Tq-93xZ_mA";

/// The real set without the provisioning record: it stands for a kind the previous image
/// does not know.
const WITHOUT_PROVISIONING: &[RecordFormat] = &[
    (RecordKey::User, 0x80),
    (RecordKey::Installer, 0x80),
    (RecordKey::System, 0x80),
    (RecordKey::Credentials, 0x80),
];

type Records = Vec<(RecordKey, Vec<u8>)>;

fn load(records: &[(RecordKey, Vec<u8>)]) -> ConfigManager {
    let stored: Vec<(RecordKey, &[u8])> = records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, DEVICE_ID)
}

fn commissioned() -> Records {
    vec![
        (RecordKey::User, user_bytes(false, 16_000, None)),
        (RecordKey::Installer, installer_bytes(32_000)),
        (RecordKey::Credentials, credentials_bytes(1, 2)),
    ]
}

fn commissioned_with_installer(installer: Vec<u8>) -> Records {
    let mut records = commissioned();
    records[1].1 = installer;
    records
}

fn leak(set: Vec<RecordFormat>) -> &'static [RecordFormat] {
    Vec::leak(set)
}

/// Every subset of the real set, the empty one included.
fn every_subset() -> Vec<&'static [RecordFormat]> {
    (0u32..1 << ROLLBACK_SAFE.len())
        .map(|mask| {
            leak(
                ROLLBACK_SAFE
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| mask & (1 << i) != 0)
                    .map(|(_, f)| *f)
                    .collect(),
            )
        })
        .collect()
}

/// Run the flash writer until it is idle; every operation succeeds.
fn drain(m: &mut ConfigManager, now: u64) -> (Vec<Op>, Vec<Completion>) {
    let (mut ops, mut completions) = (Vec::new(), Vec::new());
    for _ in 0..20 {
        match m.poll_write(now) {
            Some(Step::History(op)) => panic!("no history here: {op:?}"),
            Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
            None => return (ops, completions),
            Some(Step::Report(c)) => completions.push(c),
            Some(Step::Run(op)) => {
                let key = op.key();
                ops.push(op);
                completions.extend(m.done(now, key, OpResult::unlatched(true)));
            }
        }
    }
    panic!("the flash writer never went idle");
}

fn written(op: &Op) -> (RecordKey, &[u8]) {
    match op {
        Op::Write { key, bytes } => (*key, bytes.as_slice()),
        Op::Erase { key } => panic!("unexpected erase of {key:?}"),
    }
}

/// The one record written.
fn only(ops: &[Op]) -> (RecordKey, &[u8]) {
    let [op] = ops else {
        panic!("one write expected, got {ops:?}");
    };
    written(op)
}

fn settings(mode: Mode, permanent_ma: u32) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma,
        temporary: None,
    }
}

// ---- before the mark ----

/// A version above 0x80 never enters this list by itself: the previous image cannot read it.
#[test]
fn rollback_safe_lists_the_kinds_of_the_first_images_at_their_first_version() {
    let kinds = RecordKey::ALL.into_iter().filter(|key| {
        !matches!(
            key,
            RecordKey::Energy
                | RecordKey::Mqtt
                | RecordKey::Vehicle
                | RecordKey::Rfid
                | RecordKey::InputToken
        )
    });
    let expected: Vec<RecordFormat> = kinds.map(|key| (key, 0x80)).collect();
    assert_eq!(ROLLBACK_SAFE, expected);
    for key in [RecordKey::User, RecordKey::Installer] {
        assert_eq!(current_version(key), 0x80, "{key:?}");
    }
}

#[test]
fn scenario_change_during_the_first_30_s() {
    // Even with a set that does not list the user record: it carries the Off.
    for set in [ROLLBACK_SAFE, &[][..]] {
        let mut m = load(&commissioned()).with_rollback_safe(set);
        m.observe_user(5_000, &settings(Mode::Normal, 20_000), None, false);
        assert!(drain(&mut m, 5_000).0.is_empty(), "limits wait 30 s");
        let (ops, completions) = drain(&mut m, 35_000);
        assert_eq!(
            only(&ops),
            (RecordKey::User, &user_bytes(false, 20_000, None)[..])
        );
        assert_eq!(completions, [Completion::UserStored]);
    }
}

/// evolve-nvs-config D4: everything a user or an installer can choose is in the one version, so
/// nothing of it waits for the mark or is lost by a rollback.
#[test]
fn a_schedule_a_session_limit_and_three_phases_are_stored_before_the_mark() {
    let mut m = load(&commissioned());
    let schedule = ScheduleFields::nights();
    m.set_schedule(0, &schedule.value().expect("fits"))
        .expect("valid");
    let limit = SessionLimit {
        value: LimitValue::EnergyWh(10_000),
        from: 0,
        reached: false,
    };
    m.observe_user(0, &settings(Mode::Scheduled, 16_000), Some(limit), false);
    let (ops, _) = drain(&mut m, 0);
    assert_eq!(
        only(&ops),
        (
            RecordKey::User,
            &user_schedule_bytes(3, 16_000, Some((1, 10_000, 0, false)), &schedule)[..]
        )
    );

    m.stage_installer(0, 32_000, 3).expect("claimed");
    assert!(!m.writes_wait_for_mark());
    let (ops, completions) = drain(&mut m, 0);
    assert_eq!(
        only(&ops),
        (RecordKey::Installer, &installer_phases_bytes(32_000, 3)[..])
    );
    assert!(matches!(
        completions[..],
        [Completion::InstallerStored { phases: 3, .. }]
    ));
    assert!(!m.is_image_confirmed());
}

/// evolve-nvs-config I6: neither a start nor the mark rewrites a record.
#[test]
fn a_start_and_the_mark_write_nothing() {
    let mut records: Records = [
        (RecordKey::User, "user_80.bin"),
        (RecordKey::Installer, "installer_80.bin"),
        (RecordKey::System, "system_80.bin"),
        (RecordKey::Credentials, "credentials_80.bin"),
        (RecordKey::Provisioning, "provisioning_80.bin"),
        (RecordKey::Energy, "energy_80.bin"),
        (RecordKey::Mqtt, "mqtt_80.bin"),
        (RecordKey::Vehicle, "vehicle_80.bin"),
        (RecordKey::Rfid, "rfid_80.bin"),
        (RecordKey::InputToken, "input_token_80.bin"),
    ]
    .map(|(k, name)| (k, golden(name)))
    .to_vec();
    // With an entry that this image does not know: it stays until its record is written.
    let user = &mut records[0].1;
    *user = stored(1, &[payload_of(user), &entry(9, &[1])].concat());
    let mut m = load(&records);
    for key in RecordKey::ALL {
        assert_eq!(m.boot_status(key), RecordStatus::Loaded, "{key:?}");
    }
    let (boot, limit) = (m.boot_settings(), m.boot_session_limit());
    m.observe_user(0, &boot, limit, false);
    assert!(drain(&mut m, 1_000_000).0.is_empty(), "the start");
    m.image_confirmed();
    m.observe_user(2_000_000, &boot, limit, false);
    assert!(drain(&mut m, 3_000_000).0.is_empty(), "the mark");
}

#[test]
fn scenario_absent_record_of_a_new_kind_before_the_mark() {
    let mut m = load(&commissioned()).with_rollback_safe(WITHOUT_PROVISIONING);
    let psk = || Secret::from_bytes(PSK.as_bytes()).expect("fits");
    m.stage_provisioning(psk()).expect("valid");
    assert!(m.writes_wait_for_mark());
    assert_eq!(m.next_deadline_ms(), None, "not due: no busy loop");
    assert!(
        drain(&mut m, 0).0.is_empty(),
        "a rollback finds no such record"
    );
    assert_eq!(
        m.stage_provisioning(psk()),
        Err(StageError::Busy),
        "kept queued"
    );
    // Other records are not held behind it.
    m.stage_system(SystemConfig::fail_safe(DEVICE_ID))
        .expect("valid");
    let (ops, completions) = drain(&mut m, 0);
    assert_eq!(only(&ops).0, RecordKey::System);
    assert_eq!(completions, [Completion::SystemStored]);

    m.image_confirmed();
    assert!(!m.writes_wait_for_mark());
    assert_eq!(m.next_deadline_ms(), Some(0));
    let (ops, completions) = drain(&mut m, 1_000);
    assert_eq!(
        only(&ops),
        (RecordKey::Provisioning, &provisioning_bytes(PSK)[..])
    );
    assert_eq!(completions, [Completion::ProvisioningStored]);
}

#[test]
fn off_store_is_never_deferred() {
    let fresh_claimed = vec![(RecordKey::Credentials, credentials_bytes(1, 2))];
    for set in every_subset() {
        for (records, boot) in [
            (commissioned(), settings(Mode::Normal, 16_000)),
            (fresh_claimed.clone(), settings(Mode::Normal, 6_000)),
        ] {
            let mut m = load(&records).with_rollback_safe(set);
            assert_eq!(m.boot_settings(), boot);
            // Jobs that may wait for the mark are queued ahead of it.
            m.stage_system(SystemConfig::fail_safe(DEVICE_ID))
                .expect("valid");
            m.stage_provisioning(Secret::from_bytes(PSK.as_bytes()).expect("fits"))
                .expect("valid");
            m.observe_user(
                100,
                &UserSettings {
                    mode: Mode::Off,
                    ..boot
                },
                None,
                false,
            );
            assert!(m.user_write_due(100));
            assert!(m.next_deadline_ms().is_some_and(|t| t <= 100));
            let Some(Step::Run(op)) = m.poll_write(100) else {
                panic!("the Off is not written at once ({set:?})");
            };
            let (key, bytes) = written(&op);
            assert_eq!(key, RecordKey::User, "{set:?}");
            assert_eq!(decode_user(bytes).expect("readable").mode, Mode::Off);
        }
        // The factory reset's Off too.
        let mut m = load(&commissioned()).with_rollback_safe(set);
        m.factory_reset(0);
        let Some(Step::Run(op)) = m.poll_write(0) else {
            panic!("the reset's Off is not written at once ({set:?})");
        };
        let (key, bytes) = written(&op);
        assert_eq!(key, RecordKey::User);
        assert_eq!(decode_user(bytes).expect("readable").mode, Mode::Off);
    }
}

#[test]
fn commissioning_waits_whole_for_the_mark() {
    let set: &[RecordFormat] = &[(RecordKey::User, 0x80), (RecordKey::Credentials, 0x80)];
    let mut m = load(&[(RecordKey::Credentials, credentials_bytes(1, 2))]).with_rollback_safe(set);
    let ticket = m.stage_installer(0, 32_000, 1).expect("claimed");
    assert!(m.writes_wait_for_mark());
    assert_eq!(m.next_deadline_ms(), None);
    assert!(
        drain(&mut m, 0).0.is_empty(),
        "neither half before the mark"
    );
    m.image_confirmed();
    let (ops, completions) = drain(&mut m, 0);
    assert_eq!(
        ops.iter().map(Op::key).collect::<Vec<_>>(),
        [RecordKey::User, RecordKey::Installer]
    );
    assert_eq!(
        completions,
        [Completion::InstallerStored {
            ticket: Some(ticket),
            max_ma: 32_000,
            phases: 1,
            commissioning: true,
        }]
    );
}

#[test]
fn factory_reset_refuses_a_deferred_job() {
    let mut m = load(&commissioned()).with_rollback_safe(WITHOUT_PROVISIONING);
    m.stage_provisioning(Secret::from_bytes(PSK.as_bytes()).expect("fits"))
        .expect("valid");
    m.factory_reset(0);
    assert!(matches!(
        m.poll_write(0),
        Some(Step::Report(Completion::ProvisioningRefused))
    ));
}

// ---- limits over an unreadable installer record (evolve-nvs-config D4) ----

/// Damaged, of an earlier format, of a newer one, and with malformed entries.
fn unreadable_installer_records() -> [Vec<u8>; 4] {
    let good = installer_bytes(32_000);
    let mut damaged = good.clone();
    damaged[3] ^= 1;
    [
        damaged,
        golden("installer_v4_largest.bin"),
        envelope(2, 0x81, payload_of(&good)),
        stored(2, &[payload_of(&good), &[7]].concat()),
    ]
}

/// The gate is closed, and the previous image, which may read the record, must find it unchanged.
#[test]
fn scenario_limits_over_an_unreadable_installer_record_before_the_mark() {
    for bytes in unreadable_installer_records() {
        let mut m = load(&commissioned_with_installer(bytes));
        assert!(matches!(
            m.boot_status(RecordKey::Installer),
            RecordStatus::Unreadable(_)
        ));
        assert_eq!(m.charger_config().installer_max_ma, 0, "the gate is closed");
        assert!(m.installer_phases_defaulted() && m.warnings().installer_unreadable);
        for phases in [1, 3] {
            assert_eq!(
                m.stage_installer(0, 32_000, phases),
                Err(StageError::ImageNotConfirmed),
                "{phases} phases"
            );
        }
        assert!(!m.writes_wait_for_mark(), "nothing is queued");
        m.image_confirmed();
        assert!(drain(&mut m, 0).0.is_empty(), "nothing was queued");

        // After the mark: a commissioning again.
        m.stage_installer(0, 32_000, 3).expect("claimed");
        let (ops, _) = drain(&mut m, 0);
        let last = ops.last().map(written);
        let (key, bytes) = last.expect("written");
        assert_eq!(key, RecordKey::Installer);
        assert_eq!(
            decode_installer(bytes).map(|i| (i.max_current_ma(), i.phases())),
            Ok((32_000, 3))
        );
        assert!(!m.installer_phases_defaulted());
        assert!(!m.warnings().installer_unreadable);
    }
}

/// The refusal is for an unreadable record only.
#[test]
fn a_readable_or_absent_installer_record_takes_limits_before_the_mark() {
    let absent = vec![(RecordKey::Credentials, credentials_bytes(1, 2))];
    for records in [commissioned(), absent] {
        let mut m = load(&records);
        assert!(!m.installer_phases_defaulted());
        m.stage_installer(0, 24_000, 3).expect("claimed");
        let (ops, _) = drain(&mut m, 0);
        assert_eq!(ops.last().map(Op::key), Some(RecordKey::Installer));
    }
}

/// A malformed entry never reopens the claim: the credentials record is unreadable, so recovery.
#[test]
fn malformed_credentials_entries_give_recovery() {
    for entries in [vec![0, 0, 0], entry(0, &[1]), vec![1, 9, 0]] {
        let good = credentials_bytes(1, 2);
        let bytes = stored(4, &[payload_of(&good), &entries].concat());
        for commissioned in [true, false] {
            let mut records = vec![(RecordKey::Credentials, bytes.clone())];
            if commissioned {
                records.push((RecordKey::Installer, installer_bytes(32_000)));
            }
            let m = load(&records);
            assert_eq!(m.pin_status(), PinStatus::RecoveryRequired);
            assert!(m.credentials().is_none());
        }
    }
}

// ---- storage not converted (evolve-nvs-config D5) ----

fn not_converted(records: &[(RecordKey, Vec<u8>)]) -> bool {
    storage_not_converted(records.iter().map(|(k, b)| (*k, b.as_slice())))
}

/// The records of a commissioned unit as an earlier image left them.
fn earlier_storage() -> Records {
    [
        (RecordKey::User, "user_v3_schedule.bin"),
        (RecordKey::Installer, "installer_v4_largest.bin"),
        (RecordKey::System, "system_v1.bin"),
        (RecordKey::Credentials, "credentials_v1.bin"),
        (RecordKey::Provisioning, "provisioning_v1.bin"),
        (RecordKey::Energy, "energy_v1.bin"),
        (RecordKey::Mqtt, "mqtt_v5_largest.bin"),
    ]
    .map(|(k, name)| (k, golden(name)))
    .to_vec()
}

#[test]
fn storage_with_only_earlier_records_is_not_converted() {
    assert!(not_converted(&earlier_storage()));
    // One is enough, whatever it holds.
    for version in [0x01, 0x7F] {
        for key in RecordKey::ALL {
            let bytes = envelope(key as u8, version, &[]);
            assert!(not_converted(&[(key, bytes)]), "{key:?} {version}");
        }
    }
}

#[test]
fn storage_with_a_record_of_this_format_or_a_later_one_is_converted() {
    for version in [0x80, 0x81, 0xFF] {
        let mut records = earlier_storage();
        records[5].1 = envelope(6, version, &[1]);
        assert!(!not_converted(&records), "{version}");
        assert!(!not_converted(&records[5..6]), "{version} alone");
    }
}

#[test]
fn blank_damaged_or_misplaced_records_do_not_make_storage_not_converted() {
    assert!(!not_converted(&[]), "a blank map");
    let mut damaged = golden("user_v3_schedule.bin");
    damaged[5] ^= 1;
    let records = [
        (RecordKey::User, damaged),
        (RecordKey::System, golden("credentials_v1.bin")),
        (RecordKey::Energy, vec![6, 1]),
        (RecordKey::Mqtt, envelope(7, 0, &[1])),
    ];
    assert!(!not_converted(&records));
    // Nor do they hide a sound one, or count as one of this format.
    let mut with_earlier = records.to_vec();
    with_earlier.push((RecordKey::Installer, golden("installer_v4_largest.bin")));
    let mut current = golden("system_80.bin");
    current[5] ^= 1;
    with_earlier[1].1 = current;
    assert!(not_converted(&with_earlier));
}

/// Mixed storage follows the rule of each record: only the earlier one is unreadable.
#[test]
fn in_mixed_storage_only_the_earlier_record_is_unreadable() {
    let records = commissioned_with_installer(golden("installer_v4_largest.bin"));
    assert!(!not_converted(&records));
    let m = load(&records);
    assert_eq!(
        m.boot_status(RecordKey::Installer),
        RecordStatus::Unreadable(DecodeError::EarlierVersion(4))
    );
    assert_eq!(m.charger_config().installer_max_ma, 0);
    assert_eq!(m.boot_settings(), settings(Mode::Normal, 16_000));
    assert_eq!(m.pin_status(), PinStatus::Claimed);
}

/// Storage not converted: no charge, no login, no claim.
#[test]
fn scenario_start_on_storage_not_converted() {
    let records = earlier_storage();
    let m = load(&records);
    for (key, _) in records {
        assert!(
            matches!(
                m.boot_status(key),
                RecordStatus::Unreadable(DecodeError::EarlierVersion(_))
            ),
            "{key:?}"
        );
    }
    assert_eq!(m.boot_settings().mode, Mode::Off);
    assert_eq!(m.charger_config().installer_max_ma, 0);
    assert_eq!(m.pin_status(), PinStatus::RecoveryRequired);
    assert!(m.warnings().user_settings_lost);
}
