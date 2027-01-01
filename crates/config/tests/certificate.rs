//! The job of the broker certificate (change `m6-mqtt-tls`, design D3; specs `config` and
//! `local-api`): it takes the slot of the MQTT settings, its steps come after every record, and a
//! factory reset erases the sector. L1; the flash side is `nvs-map/tests/certificate.rs`.
use config::{
    CertificateOp, Completion, ConfigManager, HistoryResult, HistoryStorage, MqttSettings,
    OpResult, RecordKey, StageError, Step, CERTIFICATE_MAX,
};
use evse_core::charger::{Mode, UserSettings};

const DER: &[u8] = &[0x30, 1, 2, 3, 4];

fn manager(stored: Option<bool>) -> ConfigManager {
    let mut c = ConfigManager::load(&[], [1, 2, 3]);
    c.image_confirmed();
    c.restore_certificate(stored);
    c
}

fn settings() -> MqttSettings {
    MqttSettings {
        host: "broker.lan".try_into().unwrap(),
        tls: true,
        ..MqttSettings::fail_safe([1, 2, 3])
    }
}

fn observe(c: &mut ConfigManager, now_ms: u64, mode: Mode) {
    let settings = UserSettings {
        mode,
        ..c.boot_settings()
    };
    c.observe_user(now_ms, &settings, None, false);
}

fn certificate_step(c: &mut ConfigManager, now_ms: u64) -> CertificateOp {
    match c.poll_write(now_ms) {
        Some(Step::Certificate(op)) => op,
        other => panic!("{other:?}"),
    }
}

fn name(op: &CertificateOp) -> &'static str {
    match op {
        CertificateOp::Erase { .. } => "erase",
        CertificateOp::Write(_) => "write",
        CertificateOp::Verify(_) => "verify",
        CertificateOp::Mark => "mark",
        CertificateOp::Check => "check",
    }
}

/// The steps from here to the completion, each succeeding but the one named `failing`; `Check`
/// answers `marked`.
fn run(c: &mut ConfigManager, failing: &str, marked: bool) -> (Vec<&'static str>, Completion) {
    let mut steps = Vec::new();
    loop {
        assert!(c.certificate_busy());
        assert_eq!(c.next_deadline_ms(), Some(0));
        let op = certificate_step(c, 0);
        steps.push(name(&op));
        let ok = match op {
            CertificateOp::Check => marked,
            _ => name(&op) != failing,
        };
        if let Some(completion) = c.done_certificate(0, op, ok) {
            assert!(!c.certificate_busy());
            return (steps, completion);
        }
    }
}

/// Spec "Store and removal at once", and with another MQTT change.
#[test]
fn scenario_store_and_removal_at_once() {
    let mut c = manager(Some(false));
    c.stage_certificate(Some(DER)).unwrap();
    let busy = |c: &mut ConfigManager| {
        assert_eq!(c.stage_certificate(None), Err(StageError::Busy));
        assert_eq!(c.stage_certificate(Some(DER)), Err(StageError::Busy));
        assert_eq!(c.stage_mqtt_connection(settings()), Err(StageError::Busy));
    };
    busy(&mut c);
    // Between two steps and during one.
    let op = certificate_step(&mut c, 0);
    busy(&mut c);
    assert_eq!(c.done_certificate(0, op, true), None);
    busy(&mut c);
    assert_eq!(run(&mut c, "", true).1, Completion::CertificateStored);
    assert!(c.certificate_set());
    // The other way round.
    c.stage_mqtt_connection(settings()).unwrap();
    assert_eq!(c.stage_certificate(None), Err(StageError::Busy));
    let Some(Step::Run(op)) = c.poll_write(0) else {
        panic!("the record");
    };
    assert_eq!(c.stage_certificate(None), Err(StageError::Busy));
    c.done(0, op.key(), OpResult::unlatched(true));
    c.stage_certificate(None).unwrap();
    let (steps, completion) = run(&mut c, "", false);
    assert_eq!(
        (steps, completion),
        (vec!["erase"], Completion::CertificateStored)
    );
    assert!(!c.certificate_set());
}

#[test]
fn a_store_goes_erase_write_read_back_mark() {
    let mut c = manager(Some(true));
    c.stage_certificate(Some(DER)).unwrap();
    let (steps, completion) = run(&mut c, "", true);
    assert_eq!(steps, ["erase", "write", "verify", "mark"]);
    assert_eq!(completion, Completion::CertificateStored);
}

/// Spec "Failed write": the job ends refused, with what the sector holds.
#[test]
fn a_failed_step_checks_the_mark_and_refuses() {
    for (failing, marked) in [
        ("erase", true),
        ("write", false),
        ("verify", false),
        ("mark", false),
    ] {
        let mut c = manager(Some(true));
        c.stage_certificate(Some(DER)).unwrap();
        let (steps, completion) = run(&mut c, failing, marked);
        assert_eq!(steps[steps.len() - 2..], [failing, "check"]);
        assert_eq!(completion, Completion::CertificateRefused);
        assert_eq!(c.certificate_set(), marked, "{failing}");
    }
}

#[test]
fn what_is_refused_at_once() {
    let mut c = manager(Some(false));
    for der in [&[][..], &[0; CERTIFICATE_MAX + 1]] {
        let refused = c.stage_certificate(Some(der));
        assert!(matches!(refused, Err(StageError::Invalid(e)) if e.field == "certificate"));
    }
    assert_eq!(c.stage_certificate(Some(&[0; CERTIFICATE_MAX])), Ok(()));
    // No sector: 503 to a store and to a removal.
    let mut c = manager(None);
    assert_eq!(c.stage_certificate(Some(DER)), Err(StageError::NoStorage));
    assert_eq!(c.stage_certificate(None), Err(StageError::NoStorage));
    // Before the image mark.
    let mut c = ConfigManager::load(&[], [1, 2, 3]);
    c.restore_certificate(Some(false));
    assert_eq!(
        c.stage_certificate(Some(DER)),
        Err(StageError::ImageNotConfirmed)
    );
    assert!(c.poll_write(0).is_none());
}

/// Spec "Off during a store": the Off is stored before the next step.
#[test]
fn scenario_off_during_a_store() {
    let mut c = manager(Some(false));
    c.stage_certificate(Some(DER)).unwrap();
    let op = certificate_step(&mut c, 0);
    observe(&mut c, 0, Mode::Off);
    assert_eq!(c.done_certificate(0, op, true), None);
    let Some(Step::Run(op)) = c.poll_write(0) else {
        panic!("the Off first");
    };
    assert_eq!(op.key(), RecordKey::User);
    c.done(0, op.key(), OpResult::unlatched(true));
    assert_eq!(run(&mut c, "", true).0, ["write", "verify", "mark"]);
}

/// A factory reset to its end: the steps, each certificate erase taking the verdict of `erase_ok`.
fn reset(c: &mut ConfigManager, erase_ok: bool) -> (Vec<String>, Vec<Completion>) {
    let (mut steps, mut completions, mut now) = (Vec::new(), Vec::new(), 0);
    while !c.reset_complete() {
        match c.poll_write(now) {
            Some(Step::Run(op)) => {
                steps.push(format!("{:?}", op.key()));
                completions.extend(c.done(now, op.key(), OpResult::unlatched(true)));
            }
            Some(Step::History(op)) => {
                steps.push(format!("{op:?}"));
                c.done_history(now, HistoryResult::Done);
            }
            Some(Step::Certificate(op)) => {
                steps.push(format!("certificate {}", name(&op)));
                assert!(matches!(op, CertificateOp::Erase { then: None }));
                assert!(!c.warnings().reset_stalled);
                assert_eq!(c.done_certificate(now, op, erase_ok), None);
            }
            Some(Step::Report(completion)) => completions.push(completion),
            None => now = c.next_deadline_ms().expect("the reset goes on"),
        }
    }
    (steps, completions)
}

/// Spec "Broker certificate erased": after Off and the history, before the records.
#[test]
fn scenario_broker_certificate_erased() {
    let mut c = manager(Some(true));
    c.restore_history(HistoryStorage::Usable, []);
    c.factory_reset(0);
    let (steps, _) = reset(&mut c, true);
    assert_eq!(
        steps[..5],
        [
            "User",
            "Erase { sector: 0 }",
            "Erase { sector: 1 }",
            "certificate erase",
            "Energy",
        ]
    );
    assert!(!c.certificate_set());
    // The option is in the MQTT record, which goes: off after the restart.
    assert!(steps.iter().any(|step| step == "Mqtt"), "{steps:?}");
    // Without a sector there is nothing to erase.
    let mut c = manager(None);
    c.factory_reset(0);
    assert_eq!(reset(&mut c, true).0[..2], ["User", "Energy"]);
}

/// Spec "... or starts while one is being stored": the step under way ends, the job is dropped.
#[test]
fn a_reset_drops_the_store_and_erases_the_sector() {
    // Queued: refused by a report.
    let mut c = manager(Some(false));
    c.stage_certificate(Some(DER)).unwrap();
    c.factory_reset(0);
    assert_eq!(c.stage_certificate(Some(DER)), Err(StageError::Resetting));
    let (steps, completions) = reset(&mut c, true);
    assert_eq!(steps[..2], ["User", "certificate erase"]);
    assert!(completions.contains(&Completion::CertificateRefused));
    // At any step in flight.
    for done_steps in 0..4 {
        let mut c = manager(Some(false));
        c.stage_certificate(Some(DER)).unwrap();
        for _ in 0..done_steps {
            let op = certificate_step(&mut c, 0);
            assert_eq!(c.done_certificate(0, op, true), None);
        }
        let op = certificate_step(&mut c, 0);
        c.factory_reset(0);
        assert!(c.poll_write(0).is_none(), "one flash call at a time");
        assert_eq!(
            c.done_certificate(0, op, true),
            Some(Completion::CertificateRefused)
        );
        assert_eq!(reset(&mut c, true).0[..2], ["User", "certificate erase"]);
        assert!(!c.certificate_set(), "after {done_steps} steps");
    }
}

/// At most 3 tries, then the reset goes on, never reading as stalled.
#[test]
fn a_certificate_that_cannot_be_erased_does_not_stop_a_reset() {
    let mut c = manager(Some(true));
    c.factory_reset(0);
    let (steps, _) = reset(&mut c, false);
    let tries = steps.iter().filter(|s| *s == "certificate erase").count();
    assert_eq!(tries, 3);
    assert!(!c.warnings().reset_stalled && c.certificate_set());
}
