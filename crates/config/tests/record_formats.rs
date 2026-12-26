//! Record formats wait for the image mark (change `m1-ota`, design D7, task 2.7): until the
//! running image is confirmed, an existing record is written in the version it was read in,
//! an absent one only in a rollback-safe format, and other writes wait for the mark. L1.
//!
//! Every kind is version 1 today, so a "fake new kind" is a rollback-safe set that leaves a
//! kind out, and a "fake version 2" is a `current` of 2 given to the [`FormatGate`] (this image
//! has no v2 encoder to write one with).
mod common;

use common::*;
use config::{
    decode_user, Completion, ConfigManager, FormatGate, Op, RecordFormat, RecordKey, Secret,
    StageError, Step, SystemConfig, ROLLBACK_SAFE,
};
use evse_core::charger::{Mode, UserSettings};

const DEVICE_ID: [u8; 3] = [1, 2, 3];
const PSK: &str = "k7Tq-93xZ_mA";

/// The real set without the provisioning record: it stands for a kind the previous image
/// does not know.
const WITHOUT_PROVISIONING: &[RecordFormat] = &[
    (RecordKey::User, 1),
    (RecordKey::Installer, 1),
    (RecordKey::System, 1),
    (RecordKey::Credentials, 1),
];

fn load(records: &[(RecordKey, Vec<u8>)]) -> ConfigManager {
    let stored: Vec<(RecordKey, &[u8])> = records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, DEVICE_ID)
}

fn commissioned() -> Vec<(RecordKey, Vec<u8>)> {
    vec![
        (RecordKey::User, user_bytes(false, 16_000, None)),
        (RecordKey::Installer, installer_bytes(32_000)),
        (RecordKey::Credentials, credentials_bytes(1, 2)),
    ]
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
            None => return (ops, completions),
            Some(Step::Report(c)) => completions.push(c),
            Some(Step::Run(op)) => {
                let key = op.key();
                ops.push(op);
                completions.extend(m.done(now, key, true));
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

fn settings(mode: Mode, permanent_ma: u32) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma,
        temporary: None,
    }
}

#[test]
fn rollback_safe_lists_every_kind_at_its_current_version() {
    // Today the rule costs nothing (D7). A format bump must revisit this set.
    // The energy record is a new kind, installer v2 to v4 new versions: they wait for the mark,
    // except a single-phase installer record, written in v1 (m2-phases-energy-meter D9). The MQTT
    // record is a new kind too (m2-mqtt-client A10).
    for key in RecordKey::ALL.into_iter().filter(|k| {
        !matches!(
            k,
            RecordKey::User | RecordKey::Energy | RecordKey::Installer | RecordKey::Mqtt
        )
    }) {
        assert!(
            ROLLBACK_SAFE.contains(&(key, config::current_version(key))),
            "{key:?}"
        );
    }
    assert!(ROLLBACK_SAFE
        .iter()
        .all(|(k, _)| !matches!(k, RecordKey::Energy | RecordKey::Mqtt)));
    // The user record: v1 without a session limit nor a schedule, v2 and v3 with one, after the
    // mark (m2-session-limits D6, m2-schedule-boost D8).
    assert_eq!(config::current_version(RecordKey::User), 3);
    assert!(ROLLBACK_SAFE.contains(&(RecordKey::User, 1)));
    for version in [2, 3] {
        assert!(!ROLLBACK_SAFE.contains(&(RecordKey::User, version)));
    }
    assert_eq!(config::current_version(RecordKey::Installer), 4);
    assert_eq!(config::current_version(RecordKey::Mqtt), 5);
    assert!(ROLLBACK_SAFE.contains(&(RecordKey::Installer, 1)));
    for version in [2, 3, 4] {
        assert!(!ROLLBACK_SAFE.contains(&(RecordKey::Installer, version)));
    }
    let mut m = load(&[]);
    m.stage_provisioning(Secret::from_bytes(PSK.as_bytes()).expect("fits"))
        .expect("valid");
    assert!(!m.is_image_confirmed());
    assert!(!m.writes_wait_for_mark());
    assert_eq!(drain(&mut m, 0).0.len(), 1, "written before the mark");
}

#[test]
fn scenario_change_during_the_first_30_s() {
    // Even with a set that does not list the user record, the existing record is rewritten
    // in the version it was read in.
    for set in [ROLLBACK_SAFE, &[][..]] {
        let mut m = load(&commissioned()).with_rollback_safe(set);
        m.observe_user(5_000, &settings(Mode::Normal, 20_000), None);
        assert!(drain(&mut m, 5_000).0.is_empty(), "limits wait 30 s");
        let (ops, completions) = drain(&mut m, 35_000);
        let [op] = ops.as_slice() else {
            panic!("one write expected, got {ops:?}");
        };
        let (key, bytes) = written(op);
        assert_eq!(key, RecordKey::User);
        assert_eq!(bytes.get(1), Some(&1), "the version read at boot");
        // The previous image's decoder (v1) reads it after a rollback.
        assert_eq!(decode_user(bytes).expect("readable").permanent_ma, 20_000);
        assert_eq!(completions, [Completion::UserStored]);
    }
    // Fake version 2: this image would write v2, the record was read in v1.
    let mut gate = FormatGate::new(&[(RecordKey::User, 1)]);
    gate.found(RecordKey::User, 1);
    assert_eq!(gate.write_version(RecordKey::User, 2), Some(1));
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
    assert_eq!(
        ops.iter().map(Op::key).collect::<Vec<_>>(),
        [RecordKey::System]
    );
    assert_eq!(completions, [Completion::SystemStored]);

    m.image_confirmed();
    assert!(!m.writes_wait_for_mark());
    assert_eq!(m.next_deadline_ms(), Some(0));
    let (ops, completions) = drain(&mut m, 1_000);
    let [op] = ops.as_slice() else {
        panic!("one write expected, got {ops:?}");
    };
    assert_eq!(
        written(op),
        (RecordKey::Provisioning, &provisioning_bytes(PSK)[..])
    );
    assert_eq!(completions, [Completion::ProvisioningStored]);

    // Fake version 2 outside the set: waits, then this image's version after the mark.
    let mut gate = FormatGate::new(&[(RecordKey::System, 1)]);
    assert_eq!(gate.write_version(RecordKey::System, 2), None);
    assert_eq!(gate.write_version(RecordKey::System, 1), Some(1));
    gate.confirm();
    assert_eq!(gate.write_version(RecordKey::System, 2), Some(2));
}

#[test]
fn older_version_record_is_not_converted_before_the_mark() {
    let mut gate = FormatGate::new(ROLLBACK_SAFE);
    gate.found(RecordKey::Installer, 1);
    assert_eq!(gate.write_version(RecordKey::Installer, 2), Some(1));
    gate.confirm();
    assert_eq!(gate.write_version(RecordKey::Installer, 2), Some(2));
    // An erased record is absent again: only a safe format is created.
    let mut gate = FormatGate::new(ROLLBACK_SAFE);
    gate.found(RecordKey::Installer, 1);
    gate.erased(RecordKey::Installer);
    assert_eq!(gate.write_version(RecordKey::Installer, 2), None);

    // The manager writes existing records in their boot version whatever the set.
    let mut m = load(&commissioned()).with_rollback_safe(&[]);
    m.stage_installer(0, 24_000, 1).expect("claimed");
    let (ops, _) = drain(&mut m, 0);
    let [op] = ops.as_slice() else {
        panic!("one write expected, got {ops:?}");
    };
    assert_eq!(
        written(op),
        (RecordKey::Installer, &installer_bytes(24_000)[..])
    );
}

#[test]
fn unreadable_record_counts_as_absent() {
    let mut records = commissioned();
    let mut system = envelope(3, 1, &system_payload(230_000, "nova", "", "", ""));
    if let Some(b) = system.get_mut(2) {
        *b ^= 0xFF;
    }
    records.push((RecordKey::System, system));
    let mut m = load(&records).with_rollback_safe(&[(RecordKey::User, 1)]);
    m.stage_system(SystemConfig::fail_safe(DEVICE_ID))
        .expect("valid");
    assert!(m.writes_wait_for_mark());
    assert!(drain(&mut m, 0).0.is_empty());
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
    let set: &[RecordFormat] = &[(RecordKey::User, 1), (RecordKey::Credentials, 1)];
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

/// The user record's limit is in version 2: it stays writable over a record read in a later one
/// (m2-session-limits D6).
#[test]
fn an_older_version_than_the_one_read_may_be_written() {
    for (read, limit) in [(1, false), (2, true), (3, true)] {
        let mut gate = FormatGate::new(ROLLBACK_SAFE);
        gate.found(RecordKey::User, read);
        assert_eq!(gate.may_write(RecordKey::User, 2), limit, "read v{read}");
        assert!(gate.may_write(RecordKey::User, 1));
        assert!(!gate.may_write(RecordKey::User, read + 1));
    }
}
