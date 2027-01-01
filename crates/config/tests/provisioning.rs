//! The `provisioning` record (change `m1-firmware-integration`, task 2.1, design D8): the
//! AP password of Nova's own access point. Stored bytes are compared with the independent
//! builders of `common`. L1.
mod common;

use common::*;
use config::{
    Completion, ConfigManager, Op, OpResult, PinStatus, RecordKey, RecordStatus, Secret,
    StageError, Step, DEFAULT_AP_PSK, RESET_ORDER,
};

const DEVICE_ID: [u8; 3] = [1, 2, 3];
const PSK: &str = "k7Tq-93xZ_mA";

fn secret(s: &str) -> Secret<63> {
    Secret::from_bytes(s.as_bytes()).expect("fits")
}

fn load(records: &[(RecordKey, Vec<u8>)]) -> ConfigManager {
    let stored: Vec<(RecordKey, &[u8])> = records.iter().map(|(k, b)| (*k, b.as_slice())).collect();
    ConfigManager::load(&stored, DEVICE_ID)
}

/// A commissioned, claimed unit.
fn commissioned() -> Vec<(RecordKey, Vec<u8>)> {
    vec![
        (RecordKey::User, user_bytes(false, 16_000, None)),
        (RecordKey::Installer, installer_bytes(32_000)),
        (RecordKey::Credentials, credentials_bytes(1, 2)),
    ]
}

/// Run the flash writer until it is idle; every operation succeeds. Returns the operations.
fn drain(m: &mut ConfigManager, now: u64) -> Vec<Op> {
    let mut ops = Vec::new();
    for _ in 0..20 {
        match m.poll_write(now) {
            Some(Step::History(op)) => panic!("no history here: {op:?}"),
            Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
            None => return ops,
            Some(Step::Report(_)) => {}
            Some(Step::Run(op)) => {
                let key = op.key();
                ops.push(op);
                m.done(now, key, OpResult::unlatched(true));
            }
        }
    }
    panic!("the flash writer never went idle");
}

#[test]
fn scenario_fresh_unit() {
    let m = load(&[]);
    assert!(m.provisioning().is_none());
    assert_eq!(m.boot_status(RecordKey::Provisioning), RecordStatus::Absent);
    // A provisioning record alone changes neither commissioning nor the claim.
    let m = load(&[(RecordKey::Provisioning, provisioning_bytes(PSK))]);
    assert!(!m.is_commissioned());
    assert_eq!(m.pin_status(), PinStatus::Unclaimed);
}

#[test]
fn provisioning_round_trip() {
    let mut m = load(&[]);
    m.stage_provisioning(secret(PSK)).expect("valid");
    assert!(
        m.provisioning().is_none(),
        "visible once stored, not when staged"
    );
    let ops = drain(&mut m, 0);
    let [Op::Write { key, bytes }] = ops.as_slice() else {
        panic!("one write expected, got {ops:?}");
    };
    assert_eq!(*key, RecordKey::Provisioning);
    assert_eq!(bytes.as_slice(), provisioning_bytes(PSK));
    assert_eq!(m.provisioning().map(Secret::expose), Some(PSK.as_bytes()));
    // And the stored bytes read back after a restart.
    let again = load(&[(RecordKey::Provisioning, bytes.to_vec())]);
    assert_eq!(
        again.provisioning().map(Secret::expose),
        Some(PSK.as_bytes())
    );
    assert_eq!(
        again.boot_status(RecordKey::Provisioning),
        RecordStatus::Loaded
    );
}

#[test]
fn a_failed_write_leaves_it_absent() {
    let mut m = load(&[]);
    m.stage_provisioning(secret(PSK)).expect("valid");
    let Some(Step::Run(op)) = m.poll_write(0) else {
        panic!("a write is due");
    };
    assert_eq!(
        m.done(0, op.key(), OpResult::unlatched(false)),
        Some(Completion::ProvisioningRefused)
    );
    assert!(m.provisioning().is_none());
}

#[test]
fn invalid_bytes_read_as_absent_with_a_status() {
    let mut bad_crc = provisioning_bytes(PSK);
    let mid = bad_crc.len() / 2;
    bad_crc[mid] ^= 1;
    let cases = [
        ("bad crc", bad_crc),
        ("7 characters", provisioning_bytes("abcdefg")),
        ("64 characters", provisioning_bytes(&"a".repeat(64))),
        ("control character", provisioning_bytes("abcdefg\u{7}h")),
        ("non-ASCII", provisioning_bytes("abcdefgh\u{e9}")),
        ("empty", provisioning_bytes("")),
        ("wrong key", stored(4, &string(PSK))),
        ("newer version", envelope(5, 0x81, &string(PSK))),
        ("trailing byte", stored(5, &[string(PSK), vec![0]].concat())),
    ];
    for (name, bytes) in cases {
        let m = load(&[(RecordKey::Provisioning, bytes)]);
        assert!(m.provisioning().is_none(), "{name}");
        assert!(
            matches!(
                m.boot_status(RecordKey::Provisioning),
                RecordStatus::Unreadable(_)
            ),
            "{name}"
        );
    }
}

#[test]
fn boundary_lengths_are_accepted() {
    for len in [8, 63] {
        let psk = "p".repeat(len);
        let m = load(&[(RecordKey::Provisioning, provisioning_bytes(&psk))]);
        assert_eq!(m.provisioning().map(Secret::expose), Some(psk.as_bytes()));
    }
}

#[test]
fn staging_refuses_an_invalid_password() {
    let mut m = load(&[]);
    for bad in ["short", "tab\there-ok", "caf\u{e9}-password"] {
        assert!(matches!(
            m.stage_provisioning(secret(bad)),
            Err(StageError::Invalid(_))
        ));
    }
    assert!(drain(&mut m, 0).is_empty(), "nothing was staged");
    m.stage_provisioning(secret(PSK)).expect("valid");
    assert_eq!(
        m.stage_provisioning(secret(PSK)),
        Err(StageError::Busy),
        "one job at a time"
    );
}

#[test]
fn reset_erases_provisioning_and_the_default_applies() {
    let mut records = commissioned();
    records.push((RecordKey::Provisioning, provisioning_bytes(PSK)));
    let mut m = load(&records);
    assert!(!m.ap_password_default_in_force());
    assert!(!m.warnings().ap_password_default);
    m.factory_reset(0);
    let ops = drain(&mut m, 0);
    assert!(m.reset_complete());
    let erased: Vec<RecordKey> = ops
        .iter()
        .filter(|op| matches!(op, Op::Erase { .. }))
        .map(Op::key)
        .collect();
    assert_eq!(
        erased,
        [
            RecordKey::Energy,
            RecordKey::Installer,
            RecordKey::User,
            RecordKey::System,
            RecordKey::Mqtt,
            RecordKey::Vehicle,
            RecordKey::Rfid,
            RecordKey::InputToken,
            RecordKey::Provisioning,
            RecordKey::Credentials
        ]
    );
    assert_eq!(erased, RESET_ORDER);
    assert!(m.provisioning().is_none());
    assert_eq!(
        m.ap_password_for_next_start().expose(),
        DEFAULT_AP_PSK.as_bytes()
    );
    // The running AP keeps the custom password: the warning waits for the restart.
    assert!(!m.ap_password_default_in_force());
    assert!(!m.warnings().ap_password_default);
    let after = load(&[]);
    assert!(after.ap_password_default_in_force());
    assert!(after.warnings().ap_password_default);
}

#[test]
fn the_default_applies_to_an_absent_or_unreadable_record() {
    let absent = load(&[]);
    assert!(absent.ap_password_default_in_force());
    assert_eq!(absent.ap_password_for_next_start().expose(), b"openevse");
    assert!(absent.warnings().ap_password_default);
    let mut bad = provisioning_bytes(PSK);
    let mid = bad.len() / 2;
    bad[mid] ^= 1;
    let unreadable = load(&[(RecordKey::Provisioning, bad)]);
    assert!(unreadable.ap_password_default_in_force());
    assert_eq!(
        unreadable.ap_password_for_next_start().expose(),
        DEFAULT_AP_PSK.as_bytes()
    );
    assert!(unreadable.warnings().ap_password_default);
}

#[test]
fn a_custom_password_round_trips_and_clears_the_warning() {
    let mut m = load(&[]);
    m.stage_provisioning(secret(PSK)).expect("valid");
    drain(&mut m, 0);
    assert_eq!(m.ap_password_for_next_start().expose(), PSK.as_bytes());
    // The running AP still uses the default until the restart.
    assert!(m.ap_password_default_in_force());
    assert!(m.warnings().ap_password_default);
    let again = load(&[(RecordKey::Provisioning, provisioning_bytes(PSK))]);
    assert_eq!(again.ap_password_for_next_start().expose(), PSK.as_bytes());
    assert!(!again.warnings().ap_password_default);
}

#[test]
fn a_reset_cut_before_the_provisioning_erase_keeps_the_password() {
    let mut records = commissioned();
    records.push((RecordKey::Provisioning, provisioning_bytes(PSK)));
    let mut m = load(&records);
    m.factory_reset(0);
    loop {
        let Some(Step::Run(op)) = m.poll_write(0) else {
            panic!("a step is due");
        };
        let key = op.key();
        m.done(0, key, OpResult::unlatched(true));
        if matches!(op, Op::Erase { .. }) && key == RecordKey::System {
            break;
        }
    }
    assert!(!m.reset_complete());
    assert_eq!(m.ap_password_for_next_start().expose(), PSK.as_bytes());
}

#[test]
fn a_reset_refuses_staging_and_drops_a_queued_job() {
    let mut m = load(&commissioned());
    m.stage_provisioning(secret(PSK)).expect("valid");
    m.factory_reset(0);
    assert_eq!(
        m.stage_provisioning(secret(PSK)),
        Err(StageError::Resetting)
    );
    // The queued job ends with exactly one refusal, and nothing writes the record.
    let Some(Step::Report(c)) = m.poll_write(0) else {
        panic!("a report first");
    };
    assert_eq!(c, Completion::ProvisioningRefused);
    let ops = drain(&mut m, 0);
    assert!(ops.iter().all(|op| !matches!(
        op,
        Op::Write {
            key: RecordKey::Provisioning,
            ..
        }
    )));
    assert!(m.provisioning().is_none());
}

#[test]
fn debug_output_hides_the_password() {
    let m = load(&[(RecordKey::Provisioning, provisioning_bytes(PSK))]);
    assert!(!format!("{m:?}").contains(PSK));
}

/// The radio is given the password in force since boot, not the one staged since: the AP and the
/// `ap_password_default` warning cannot disagree (task 4.1 follow-up).
#[test]
fn the_password_in_force_is_the_one_at_boot_whatever_is_staged_later() {
    let mut m = load(&[]);
    assert_eq!(m.ap_password_in_force().expose(), DEFAULT_AP_PSK.as_bytes());
    assert!(m.ap_password_default_in_force());
    m.stage_provisioning(secret(PSK)).expect("valid");
    drain(&mut m, 0);
    assert_eq!(m.ap_password_for_next_start().expose(), PSK.as_bytes());
    assert_eq!(
        m.ap_password_in_force().expose(),
        DEFAULT_AP_PSK.as_bytes(),
        "the running AP keeps the default"
    );
    assert!(m.ap_password_default_in_force());
    assert!(m.warnings().ap_password_default);

    let mut records = commissioned();
    records.push((RecordKey::Provisioning, provisioning_bytes(PSK)));
    let mut custom = load(&records);
    assert_eq!(custom.ap_password_in_force().expose(), PSK.as_bytes());
    assert!(!custom.ap_password_default_in_force());
    custom.factory_reset(0);
    drain(&mut custom, 0);
    assert_eq!(
        custom.ap_password_for_next_start().expose(),
        DEFAULT_AP_PSK.as_bytes()
    );
    assert_eq!(
        custom.ap_password_in_force().expose(),
        PSK.as_bytes(),
        "the reset's erase applies at the next start"
    );
    assert!(!custom.warnings().ap_password_default);
}

#[test]
fn an_unreadable_provisioning_record_runs_the_default_and_says_so() {
    let m = load(&[(RecordKey::Provisioning, vec![0xFF, 0x00, 0x01])]);
    assert_ne!(m.boot_status(RecordKey::Provisioning), RecordStatus::Absent);
    assert_eq!(m.ap_password_in_force().expose(), DEFAULT_AP_PSK.as_bytes());
    assert!(m.ap_password_default_in_force());
    assert!(m.warnings().ap_password_default);
}
