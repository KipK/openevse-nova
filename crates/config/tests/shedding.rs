//! The load shedding settings in the installer record (change `m2-load-shedding`, tasks 2.1 to
//! 2.3, design D8): the codec of record v3, the validation rules and the job in the
//! `ConfigManager`. Stored bytes are compared with the independent builders of `common`. The
//! random sequences with power cuts are in `restart.rs`. L1.
mod common;

use std::collections::BTreeMap;

use common::*;
use config::{
    decode_installer, encode, encode_version, validate_installer, validate_shedding, Bounds,
    Completion, ConfigManager, DecodeError, FieldError, Op, Record, RecordKey, RecordStatus,
    SheddingInput, StageError, Step, SystemConfig, MAX_RECORD_LEN, RETRY_MS,
};
use evse_core::charger::{Charger, Mode, UserSettings};
use evse_core::constraints::Gate;
use evse_core::shedding::{Fallback, Settings};
use proptest::prelude::*;

const DEVICE_ID: [u8; 3] = [1, 2, 3];

type Flash = BTreeMap<u8, Vec<u8>>;

fn input() -> SheddingInput<'static> {
    SheddingInput {
        enabled: true,
        power_limit_w: Some(9_000),
        current_limit_ma: None,
        refresh_delay_s: 60,
        fallback: "stop",
        rise_filter_s: 60,
    }
}

fn limit(power_limit_w: u32) -> Settings {
    validate_shedding(&SheddingInput {
        power_limit_w: Some(power_limit_w),
        ..input()
    })
    .expect("valid")
}

fn refused(i: SheddingInput<'_>) -> FieldError {
    validate_shedding(&i).expect_err("the settings are refused")
}

fn largest_fields() -> SheddingFields {
    SheddingFields {
        enabled: true,
        power_limit_w: 500_000,
        current_limit_ma: 1_000_000,
        refresh_delay_s: 600,
        fallback: 1,
        rise_filter_s: 900,
    }
}

// ---- 2.1 the record ----

#[test]
fn the_largest_v3_record_matches_its_golden() {
    let shedding = validate_shedding(&SheddingInput {
        enabled: true,
        power_limit_w: Some(500_000),
        current_limit_ma: Some(1_000_000),
        refresh_delay_s: 600,
        fallback: "min",
        rise_filter_s: 900,
    })
    .expect("valid at every bound");
    let installer = validate_installer(80_000, 3)
        .expect("valid")
        .with_shedding(shedding);
    let bytes = encode(&Record::Installer(installer)).expect("fits");
    let v3 = golden("installer_v3_largest.bin");
    assert_eq!(v3.len(), 22);
    assert_eq!(bytes.as_slice(), v3);
    assert_eq!(v3, installer_v3_bytes(80_000, 3, &largest_fields()));
    let back = decode_installer(&v3).expect("readable");
    assert_eq!(back, installer);
    assert_eq!(back.shedding(), shedding);
}

#[test]
fn a_damaged_v3_record_never_decodes() {
    let good = golden("installer_v3_largest.bin");
    for at in 0..good.len() {
        for bit in 0..8u8 {
            let mut bad = good.clone();
            bad[at] ^= 1 << bit;
            assert!(decode_installer(&bad).is_err(), "byte {at} bit {bit}");
        }
    }
    for len in 0..good.len() {
        assert!(decode_installer(&good[..len]).is_err(), "cut at {len}");
    }
}

#[test]
fn a_v3_value_outside_the_rules_is_unreadable() {
    let ok = largest_fields();
    let with =
        |phases, s: SheddingFields| decode_installer(&installer_v3_bytes(32_000, phases, &s));
    for phases in [1, 3] {
        assert!(with(phases, ok).is_ok_and(|i| i.phases() == phases && !i.phases_defaulted()));
    }
    let cases = [
        (
            "power limit under the range",
            SheddingFields {
                power_limit_w: 999,
                ..ok
            },
        ),
        (
            "power limit over the range",
            SheddingFields {
                power_limit_w: 500_001,
                ..ok
            },
        ),
        (
            "current limit under the range",
            SheddingFields {
                current_limit_ma: 5_999,
                ..ok
            },
        ),
        (
            "current limit over the range",
            SheddingFields {
                current_limit_ma: 1_000_001,
                ..ok
            },
        ),
        (
            "refresh delay under the range",
            SheddingFields {
                refresh_delay_s: 4,
                ..ok
            },
        ),
        (
            "refresh delay over the range",
            SheddingFields {
                refresh_delay_s: 601,
                ..ok
            },
        ),
        (
            "rise filter over the range",
            SheddingFields {
                rise_filter_s: 901,
                ..ok
            },
        ),
        ("unknown fallback", SheddingFields { fallback: 2, ..ok }),
        (
            "settings lost with the fallback min",
            SheddingFields {
                fallback: 1,
                ..SheddingFields::LOST
            },
        ),
    ];
    for (name, s) in cases {
        assert!(with(1, s).is_err(), "{name}");
    }
    assert!(with(2, ok).is_err(), "2 phases");
    // A v2 payload in a v3 envelope, one more byte, a newer version.
    let v2 = installer_v2_bytes(32_000, 3);
    assert_eq!(
        decode_installer(&envelope(2, 3, &v2[2..v2.len() - 4])),
        Err(DecodeError::Payload)
    );
    let v3 = installer_v3_bytes(32_000, 3, &ok);
    let payload = &v3[2..v3.len() - 4];
    assert_eq!(
        decode_installer(&envelope(2, 3, &[payload, &[0]].concat())),
        Err(DecodeError::Payload)
    );
    assert_eq!(
        decode_installer(&envelope(2, 4, payload)),
        Err(DecodeError::NewerVersion(4))
    );
}

/// An older format is written only for a value it holds whole: settings, "settings lost", three
/// phases and the mark of a defaulted count are never dropped by the choice of the format.
#[test]
fn an_older_version_never_drops_a_value() {
    let one = validate_installer(32_000, 1).expect("valid");
    let three = validate_installer(32_000, 3).expect("valid");
    let defaulted = decode_installer(&installer_bytes(32_000)).expect("v1");
    let cases = [
        ("one phase", one, vec![1, 2, 3]),
        ("three phases", three, vec![2, 3]),
        ("defaulted", defaulted, vec![1]),
        ("shedding set", one.with_shedding(limit(9_000)), vec![3]),
        (
            "settings lost",
            one.with_shedding(Settings::UNREADABLE),
            vec![3],
        ),
    ];
    for (name, value, versions) in cases {
        let record = Record::Installer(value);
        for v in 0..=4 {
            let bytes = encode_version(&record, v);
            assert_eq!(bytes.is_ok(), versions.contains(&v), "{name} in v{v}");
            if let Ok(bytes) = bytes {
                let back = decode_installer(&bytes).expect("readable");
                assert_eq!(back.phases(), value.phases(), "{name} in v{v}");
                assert_eq!(back.shedding(), value.shedding(), "{name} in v{v}");
                assert!(back.phases_defaulted() || !value.phases_defaulted());
            }
        }
    }
}

proptest! {
    /// Total: any payload under a valid envelope decodes or is refused; a decoded record
    /// re-encodes and reads back.
    #[test]
    fn arbitrary_payloads_never_panic(
        payload in prop::collection::vec(any::<u8>(), 0..=32),
        version in 1u8..=3,
    ) {
        if let Ok(i) = decode_installer(&envelope(2, version, &payload)) {
            // Only v1 holds a phase count never chosen.
            let version = if i.phases_defaulted() { 1 } else { 3 };
            let again =
                encode_version(&Record::Installer(i), version).expect("a decoded record re-encodes");
            prop_assert_eq!(decode_installer(&again), Ok(i));
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..=600)) {
        let _ = decode_installer(&bytes);
    }

    /// What validation accepts encodes and reads back, in the bytes of the independent builder;
    /// it accepts exactly what the bounds say.
    #[test]
    fn accepted_settings_round_trip(
        enabled in any::<bool>(),
        power_limit_w in prop::option::of(prop_oneof![0u32..=2_000, 499_000u32..=501_000, any::<u32>()]),
        current_limit_ma in prop::option::of(prop_oneof![5_000u32..=7_000, 999_000u32..=1_001_000, any::<u32>()]),
        refresh_delay_s in prop_oneof![0u32..=700, any::<u32>()],
        rise_filter_s in prop_oneof![0u32..=1_000, any::<u32>()],
        stop in any::<bool>(),
    ) {
        let ok = power_limit_w.is_none_or(|w| (1_000..=500_000).contains(&w))
            && current_limit_ma.is_none_or(|ma| (6_000..=1_000_000).contains(&ma))
            && (5..=600).contains(&refresh_delay_s)
            && rise_filter_s <= 900
            && (!enabled || power_limit_w.is_some() || current_limit_ma.is_some());
        let r = validate_shedding(&SheddingInput {
            enabled,
            power_limit_w,
            current_limit_ma,
            refresh_delay_s,
            fallback: if stop { "stop" } else { "min" },
            rise_filter_s,
        });
        prop_assert_eq!(r.is_ok(), ok);
        if let Ok(s) = r {
            let value = validate_installer(32_000, 3).expect("valid").with_shedding(s);
            let bytes = encode(&Record::Installer(value)).expect("fits");
            prop_assert_eq!(
                bytes.as_slice(),
                installer_v3_bytes(32_000, 3, &SheddingFields::from(s))
            );
            prop_assert!(bytes.len() <= 22 && bytes.len() <= MAX_RECORD_LEN);
            prop_assert_eq!(decode_installer(&bytes), Ok(value));
        }
    }
}

/// The second barrier behind `stage_shedding`: a stored bad value would read back as an unreadable
/// record (0 mA).
#[test]
fn the_encoder_refuses_settings_that_validation_refuses() {
    let limits = validate_installer(32_000, 3).expect("valid");
    for bad in [
        Settings {
            power_limit_w: 999,
            ..limit(9_000)
        },
        Settings {
            power_limit_w: 0,
            fallback: Fallback::Min,
            ..limit(9_000)
        },
    ] {
        assert!(
            encode(&Record::Installer(limits.with_shedding(bad))).is_err(),
            "{bad:?}"
        );
    }
}

// ---- 2.2 validation ----

#[test]
fn the_power_limit_is_absent_or_1000_to_500000_w() {
    let e = refused(SheddingInput {
        power_limit_w: Some(999),
        ..input()
    });
    assert_eq!(
        (e.field, e.bounds),
        (
            "power_limit_w",
            Bounds::Range {
                min: 1_000,
                max: 500_000
            }
        )
    );
    // 0 is not "none": only an absent limit is.
    for bad in [0, 500_001, u32::MAX] {
        let e = refused(SheddingInput {
            power_limit_w: Some(bad),
            ..input()
        });
        assert_eq!(e.field, "power_limit_w", "{bad} W");
    }
    assert_eq!(limit(1_000).power_limit_w, 1_000);
    assert_eq!(limit(500_000).power_limit_w, 500_000);
}

#[test]
fn the_current_limit_is_absent_or_6000_to_1000000_ma() {
    for bad in [0, 5_999, 1_000_001, u32::MAX] {
        let e = refused(SheddingInput {
            current_limit_ma: Some(bad),
            ..input()
        });
        assert_eq!(
            (e.field, e.bounds),
            (
                "current_limit_ma",
                Bounds::Range {
                    min: 6_000,
                    max: 1_000_000
                }
            ),
            "{bad} mA"
        );
    }
    for ok in [6_000, 1_000_000] {
        // The current limit alone is enough to enable shedding.
        let s = validate_shedding(&SheddingInput {
            power_limit_w: None,
            current_limit_ma: Some(ok),
            ..input()
        })
        .expect("valid");
        assert_eq!((s.power_limit_w, s.current_limit_ma), (0, ok));
    }
}

#[test]
fn scenario_enabled_without_a_limit() {
    let none = SheddingInput {
        power_limit_w: None,
        ..input()
    };
    let e = refused(none);
    assert_eq!(
        (e.field, e.bounds),
        (
            "power_limit_w",
            Bounds::Range {
                min: 1_000,
                max: 500_000
            }
        )
    );
    // Disabled needs no limit.
    assert!(validate_shedding(&SheddingInput {
        enabled: false,
        ..none
    })
    .is_ok());
    // The manager refuses the built value too, so "settings lost" never comes from a store.
    let mut r = Rig::marked(unit(&installer_v2_bytes(32_000, 1)));
    let before = r.flash.clone();
    assert!(matches!(
        r.m.stage_shedding(Settings::UNREADABLE),
        Err(StageError::Invalid(e)) if e.field == "power_limit_w"
    ));
    r.flush();
    assert_eq!(r.flash, before, "nothing is stored");
}

#[test]
fn scenario_refresh_delay_too_short() {
    for bad in [2, 0, 4, 601, 65_536 + 60, u32::MAX] {
        let e = refused(SheddingInput {
            refresh_delay_s: bad,
            ..input()
        });
        assert_eq!(
            (e.field, e.bounds),
            ("refresh_delay_s", Bounds::Range { min: 5, max: 600 }),
            "{bad} s"
        );
    }
    for ok in [5, 600] {
        assert!(validate_shedding(&SheddingInput {
            refresh_delay_s: ok,
            ..input()
        })
        .is_ok());
    }
}

#[test]
fn the_fallback_is_stop_or_min() {
    for bad in ["", "Stop", "max", "min "] {
        let e = refused(SheddingInput {
            fallback: bad,
            ..input()
        });
        assert_eq!(e.field, "fallback", "{bad:?}");
    }
    for (text, value) in [("stop", Fallback::Stop), ("min", Fallback::Min)] {
        let s = validate_shedding(&SheddingInput {
            fallback: text,
            ..input()
        });
        assert_eq!(s.map(|s| s.fallback), Ok(value));
    }
}

#[test]
fn the_rise_filter_is_0_to_900_s() {
    for bad in [901, 65_536, u32::MAX] {
        let e = refused(SheddingInput {
            rise_filter_s: bad,
            ..input()
        });
        assert_eq!(
            (e.field, e.bounds),
            ("rise_filter_s", Bounds::Range { min: 0, max: 900 }),
            "{bad} s"
        );
    }
    for ok in [0, 900] {
        assert!(validate_shedding(&SheddingInput {
            rise_filter_s: ok,
            ..input()
        })
        .is_ok());
    }
}

// ---- 2.1 and 2.3 in the manager ----

fn load(flash: &Flash) -> ConfigManager {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&keys, DEVICE_ID)
}

/// A claimed unit, user Normal at 16000 mA, with this installer record.
fn unit(installer: &[u8]) -> Flash {
    Flash::from([
        (1, user_bytes(false, 16_000, None)),
        (2, installer.to_vec()),
        (4, credentials_bytes(1, 2)),
    ])
}

fn damaged(mut bytes: Vec<u8>) -> Vec<u8> {
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    bytes
}

/// v3 with a power limit, W.
fn limited(max_ma: u32, phases: u8, power_limit_w: u32) -> Vec<u8> {
    installer_v3_bytes(max_ma, phases, &SheddingFields::from(limit(power_limit_w)))
}

/// The writer of the `config` task: performs each step on a `BTreeMap` flash.
struct Rig {
    flash: Flash,
    m: ConfigManager,
    now: u64,
    failing: bool,
    completions: Vec<Completion>,
    ops: Vec<RecordKey>,
}

impl Rig {
    fn boot(flash: Flash) -> Rig {
        Rig {
            m: load(&flash),
            flash,
            now: 0,
            failing: false,
            completions: Vec::new(),
            ops: Vec::new(),
        }
    }

    fn marked(flash: Flash) -> Rig {
        let mut r = Rig::boot(flash);
        r.m.image_confirmed();
        r
    }

    fn start(&mut self) -> Op {
        match self.m.poll_write(self.now) {
            Some(Step::Run(op)) => op,
            other => panic!("expected an operation, got {other:?}"),
        }
    }

    fn complete(&mut self, op: &Op) {
        let key = op.key();
        // Only the installer record fails.
        let ok = !(self.failing && key == RecordKey::Installer);
        if ok {
            match op {
                Op::Write { bytes, .. } => self.flash.insert(key as u8, bytes.to_vec()),
                Op::Erase { .. } => self.flash.remove(&(key as u8)),
            };
        }
        self.ops.push(key);
        self.completions.extend(self.m.done(self.now, key, ok));
    }

    fn flush(&mut self) {
        for _ in 0..100 {
            match self.m.poll_write(self.now) {
                None => return,
                Some(Step::Report(c)) => self.completions.push(c),
                Some(Step::Run(op)) => self.complete(&op),
            }
        }
        panic!("the writer loop did not settle");
    }

    fn stage_limits(&mut self, max_ma: u32, phases: u8) -> Result<(), StageError> {
        self.m.stage_installer(self.now, max_ma, phases).map(|_| ())
    }

    fn installer(&self) -> &[u8] {
        &self.flash[&2]
    }
}

#[test]
fn scenario_installer_record_from_before_shedding() {
    for (name, record, phases) in [
        ("v1", golden("installer_v1_32000.bin"), 1),
        ("v2", golden("installer_v2_32000_3.bin"), 3),
    ] {
        let m = load(&unit(&record));
        assert_eq!(m.shedding(), Settings::DISABLED, "{name}");
        assert_eq!(m.accepted_installer_max_ma(), 32_000, "{name}");
        assert_eq!(m.installer_phases(), phases, "{name}");
        assert!(!m.warnings().installer_unreadable, "{name}");
        assert_eq!(m.boot_status(RecordKey::Installer), RecordStatus::Loaded);
    }
    // A fresh unit has no settings either.
    assert_eq!(load(&Flash::new()).shedding(), Settings::DISABLED);
}

#[test]
fn scenario_damaged_installer_record() {
    for record in [
        installer_bytes(32_000),
        installer_v2_bytes(32_000, 3),
        limited(32_000, 1, 9_000),
        // A record from a newer image is unreadable as well.
        envelope(2, 4, &[1, 2, 3]),
    ] {
        let version = record[1];
        let m = load(&unit(&if version == 4 {
            record
        } else {
            damaged(record)
        }));
        assert!(m.warnings().installer_unreadable, "v{version}");
        assert_eq!(m.shedding(), Settings::UNREADABLE, "v{version}");
        let lost = m.shedding();
        assert!(lost.enabled && lost.power_limit_w == 0 && lost.current_limit_ma == 0);
        assert_eq!(lost.fallback, Fallback::Stop);
        let ch = Charger::new(m.charger_config(), m.boot_settings());
        assert!(ch.state(0).closed.contains(Gate::InstallerConfigInvalid));
    }
}

#[test]
fn scenario_mqtt_record_unreadable() {
    let mut flash = unit(&limited(32_000, 1, 9_000));
    flash.insert(7, damaged(mqtt_bytes(&MqttFields::BASIC)));
    let m = load(&flash);
    assert!(m.warnings().mqtt_config_unreadable && !m.mqtt().enabled);
    // The other half (the fallback with no data source) is `evse-core`'s: no topic is configured.
    assert_eq!(m.shedding(), limit(9_000));
    assert_eq!(m.accepted_installer_max_ma(), 32_000);
}

#[test]
fn stored_settings_are_in_force_once_written_and_after_a_restart() {
    let mut r = Rig::marked(unit(&installer_v2_bytes(32_000, 3)));
    r.m.stage_shedding(limit(9_000)).expect("staged");
    assert_eq!(r.m.next_deadline_ms(), Some(0), "due at once");
    assert_eq!(r.m.shedding(), Settings::DISABLED, "staged is not stored");
    let op = r.start();
    assert_eq!(r.m.shedding(), Settings::DISABLED, "in flight");
    r.complete(&op);
    assert_eq!(r.completions, [Completion::SheddingStored]);
    assert_eq!(r.m.shedding(), limit(9_000));
    assert_eq!(r.installer(), limited(32_000, 3, 9_000));
    let after = load(&r.flash);
    assert_eq!(after.shedding(), limit(9_000));
    assert_eq!(after.accepted_installer_max_ma(), 32_000);
    assert_eq!(after.installer_phases(), 3);
    // Disabling is a store like another one.
    r.m.stage_shedding(Settings::DISABLED).expect("staged");
    r.flush();
    assert_eq!(load(&r.flash).shedding(), Settings::DISABLED);
}

#[test]
fn scenario_store_fails() {
    let mut r = Rig::marked(unit(&limited(32_000, 1, 9_000)));
    r.failing = true;
    r.m.stage_shedding(limit(4_000)).expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::SheddingRefused]);
    assert_eq!(r.m.shedding(), limit(9_000), "running settings unchanged");
    assert_eq!(r.installer(), limited(32_000, 1, 9_000), "stored unchanged");
    // Never retried on its own, and the next PUT is not blocked.
    assert!(r.m.next_deadline_ms().is_none());
    assert!(r.m.poll_write(1_000_000).is_none());
    r.failing = false;
    r.m.stage_shedding(limit(4_000)).expect("free again");
    r.flush();
    assert_eq!(r.m.shedding(), limit(4_000));
}

#[test]
fn scenario_limits_changed_after_shedding_was_set() {
    let mut r = Rig::marked(unit(&limited(32_000, 1, 9_000)));
    r.stage_limits(20_000, 3).expect("staged");
    r.flush();
    assert_eq!(r.installer(), limited(20_000, 3, 9_000));
    assert_eq!(r.m.shedding(), limit(9_000));
    // An unsaved decrease and its retry keep them too.
    r.failing = true;
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    assert_eq!(r.m.shedding(), limit(9_000));
    r.failing = false;
    r.now += RETRY_MS;
    r.flush();
    assert_eq!(r.installer(), limited(16_000, 3, 9_000));
    let after = load(&r.flash);
    assert_eq!(after.shedding(), limit(9_000));
    assert_eq!(after.accepted_installer_max_ma(), 16_000);
}

#[test]
fn scenario_shedding_stored_while_a_lower_maximum_is_not_saved_yet() {
    let mut r = Rig::marked(unit(&limited(32_000, 1, 9_000)));
    r.failing = true;
    r.stage_limits(16_000, 1).expect("staged");
    r.flush();
    assert!(matches!(
        r.completions[..],
        [Completion::InstallerUnsaved { max_ma: 16_000, .. }]
    ));
    assert!(r.m.warnings().installer_not_saved);
    // The retry waits; the shedding store fails first: the maximum stays unsaved and retried.
    r.m.stage_shedding(limit(4_000))
        .expect("a retry is not a pending request");
    r.flush();
    assert_eq!(r.completions.last(), Some(&Completion::SheddingRefused));
    assert!(r.m.warnings().installer_not_saved);
    assert_eq!(r.m.next_deadline_ms(), Some(RETRY_MS));
    // This one succeeds, before the retry is due.
    r.failing = false;
    r.m.stage_shedding(limit(4_000)).expect("staged");
    r.flush();
    assert_eq!(r.completions.last(), Some(&Completion::SheddingStored));
    assert_eq!(r.installer(), limited(16_000, 1, 4_000));
    assert!(
        !r.m.warnings().installer_not_saved,
        "saved with the settings"
    );
    let ops = r.ops.len();
    r.now += 10 * RETRY_MS;
    r.flush();
    assert_eq!(r.ops.len(), ops, "no retry is left");
    let after = load(&r.flash);
    assert_eq!(after.accepted_installer_max_ma(), 16_000);
    assert_eq!(after.shedding(), limit(4_000));
}

/// The retry of an unsaved decrease is in flight when the shedding PUT arrives.
#[test]
fn shedding_staged_during_a_retry_is_written_after_it() {
    for retry_ok in [true, false] {
        let mut r = Rig::marked(unit(&limited(32_000, 1, 9_000)));
        r.failing = true;
        r.stage_limits(16_000, 1).expect("staged");
        r.flush();
        r.now += RETRY_MS;
        let retry = r.start();
        r.m.stage_shedding(limit(4_000)).expect("staged");
        r.failing = !retry_ok;
        r.complete(&retry);
        r.failing = false;
        r.flush();
        assert_eq!(r.completions.last(), Some(&Completion::SheddingStored));
        assert_eq!(r.installer(), limited(16_000, 1, 4_000), "{retry_ok}");
        assert!(!r.m.warnings().installer_not_saved, "{retry_ok}");
        assert!(r.m.next_deadline_ms().is_none(), "{retry_ok}");
    }
}

/// Before the mark a limits job is written in the version read, whole value kept.
#[test]
fn scenario_lower_maximum_before_the_image_mark() {
    // The scenario: a three-phase record from before shedding.
    let mut r = Rig::boot(unit(&installer_v2_bytes(32_000, 3)));
    r.stage_limits(16_000, 3).expect("a decrease never waits");
    assert!(!r.m.writes_wait_for_mark());
    r.flush();
    assert!(matches!(
        r.completions[..],
        [Completion::InstallerStored {
            max_ma: 16_000,
            phases: 3,
            ..
        }]
    ));
    assert_eq!(
        r.installer(),
        installer_v2_bytes(16_000, 3),
        "readable by the previous image"
    );
    assert_eq!(load(&r.flash).accepted_installer_max_ma(), 16_000);
    // The other versions: v1, and v3 when the previous image wrote it.
    for (read, phases, written) in [
        (installer_bytes(32_000), 1, installer_bytes(16_000)),
        (
            installer_v2_bytes(32_000, 1),
            1,
            installer_v2_bytes(16_000, 1),
        ),
        (limited(32_000, 3, 9_000), 3, limited(16_000, 3, 9_000)),
    ] {
        let mut r = Rig::boot(unit(&read));
        r.stage_limits(16_000, phases).expect("staged");
        r.flush();
        assert_eq!(r.installer(), written, "read in v{}", read[1]);
        // The retry of an unsaved decrease keeps the version as well.
        let mut r = Rig::boot(unit(&read));
        r.failing = true;
        r.stage_limits(16_000, phases).expect("staged");
        r.flush();
        r.failing = false;
        r.now += RETRY_MS;
        r.flush();
        assert_eq!(r.installer(), written, "retry, read in v{}", read[1]);
        assert!(!r.m.warnings().installer_not_saved);
    }
}

#[test]
fn scenario_limits_stored_again_after_the_damage() {
    let flash = unit(&damaged(limited(32_000, 1, 9_000)));
    // Before the mark no format of the previous image can say "settings lost": refused, whatever
    // the phase count, and never queued.
    let mut r = Rig::boot(flash.clone());
    for phases in [1, 3] {
        assert_eq!(
            r.stage_limits(20_000, phases),
            Err(StageError::ImageNotConfirmed)
        );
    }
    r.m.image_confirmed();
    r.flush();
    assert_eq!(r.flash, flash, "nothing was queued");

    r.stage_limits(20_000, 3).expect("staged");
    // A cut between the two halves of the commissioning leaves the damage as it was.
    let user = r.start();
    assert_eq!(user.key(), RecordKey::User);
    r.complete(&user);
    let cut = load(&r.flash);
    assert_eq!(cut.accepted_installer_max_ma(), 0);
    assert_eq!(cut.shedding(), Settings::UNREADABLE);
    r.flush();
    assert_eq!(
        r.installer(),
        installer_v3_bytes(20_000, 3, &SheddingFields::LOST)
    );
    assert!(!r.m.warnings().installer_unreadable);
    assert_eq!(r.m.shedding(), Settings::UNREADABLE, "still lost");

    // Across restarts and further limits, until the installer stores settings, enabled or not.
    let mut r = Rig::marked(r.flash);
    assert_eq!(r.m.accepted_installer_max_ma(), 20_000);
    assert_eq!(r.m.shedding(), Settings::UNREADABLE);
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    let mut r = Rig::marked(r.flash);
    assert_eq!(r.m.shedding(), Settings::UNREADABLE);
    r.m.stage_shedding(Settings::DISABLED).expect("staged");
    r.flush();
    assert_eq!(load(&r.flash).shedding(), Settings::DISABLED);
    assert_eq!(load(&r.flash).accepted_installer_max_ma(), 16_000);
}

#[test]
fn scenario_no_installer_maximum_yet() {
    let claimed = Flash::from([(4, credentials_bytes(1, 2))]);
    let unreadable = unit(&damaged(installer_bytes(32_000)));
    for flash in [claimed, unreadable] {
        let mut r = Rig::marked(flash.clone());
        assert_eq!(
            r.m.stage_shedding(limit(9_000)),
            Err(StageError::LimitsNotSet)
        );
        r.flush();
        assert_eq!(r.flash, flash, "nothing stored, no user limits either");
        // Not busy: commissioning goes on, then the settings are accepted.
        r.stage_limits(32_000, 1).expect("staged");
        assert_eq!(
            r.m.stage_shedding(limit(9_000)),
            Err(StageError::LimitsNotSet),
            "staged limits are not accepted yet"
        );
        r.flush();
        r.m.stage_shedding(limit(9_000)).expect("staged");
        r.flush();
        assert_eq!(r.installer(), limited(32_000, 1, 9_000));
    }
    let mut r = Rig::marked(Flash::new());
    assert_eq!(
        r.m.stage_shedding(limit(9_000)),
        Err(StageError::NotClaimed)
    );
}

#[test]
fn scenario_before_the_image_mark() {
    for record in [
        installer_bytes(32_000),
        installer_v2_bytes(32_000, 3),
        limited(32_000, 3, 9_000),
    ] {
        let flash = unit(&record);
        let mut r = Rig::boot(flash.clone());
        // The rule is the mark, not the record.
        assert_eq!(
            r.m.stage_shedding(limit(4_000)),
            Err(StageError::ImageNotConfirmed)
        );
        r.m.image_confirmed();
        assert!(r.m.next_deadline_ms().is_none(), "never queued");
        r.flush();
        assert_eq!(r.flash, flash, "nothing is stored");
        assert!(r.completions.is_empty());
    }
}

/// One requested write of the installer record at a time, whichever resource asks.
#[test]
fn limits_and_shedding_jobs_are_serialised() {
    let mut r = Rig::marked(unit(&installer_v2_bytes(32_000, 1)));
    r.m.stage_shedding(limit(9_000)).expect("staged");
    let shedding = |r: &mut Rig| r.m.stage_shedding(limit(4_000));
    assert_eq!(shedding(&mut r), Err(StageError::Busy));
    assert_eq!(r.stage_limits(16_000, 1), Err(StageError::Busy));
    let op = r.start();
    assert_eq!(shedding(&mut r), Err(StageError::Busy), "in flight");
    assert_eq!(r.stage_limits(16_000, 1), Err(StageError::Busy));
    r.complete(&op);
    r.stage_limits(16_000, 1).expect("free again");
    assert_eq!(shedding(&mut r), Err(StageError::Busy));
    let op = r.start();
    assert_eq!(shedding(&mut r), Err(StageError::Busy), "in flight");
    r.complete(&op);
    r.m.stage_shedding(limit(4_000)).expect("free again");
    r.flush();
    assert_eq!(r.installer(), limited(16_000, 1, 4_000));
}

/// Every power limit needs the real phase count, so settings wait for one the installer chose.
#[test]
fn scenario_no_chosen_phase_count_yet() {
    let flash = unit(&installer_bytes(32_000));
    let mut r = Rig::marked(flash.clone());
    assert!(r.m.installer_phases_defaulted());
    for settings in [limit(9_000), Settings::DISABLED] {
        assert_eq!(r.m.stage_shedding(settings), Err(StageError::LimitsNotSet));
    }
    r.flush();
    assert_eq!(r.flash, flash, "nothing is stored or queued");
    // The retry of an unsaved decrease chooses no count either: still v1, still refused.
    r.failing = true;
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    r.failing = false;
    r.now += RETRY_MS;
    r.flush();
    assert_eq!(r.installer(), installer_bytes(16_000));
    assert_eq!(
        r.m.stage_shedding(limit(9_000)),
        Err(StageError::LimitsNotSet)
    );
    // A limits PUT chooses it.
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    r.m.stage_shedding(limit(9_000)).expect("accepted");
    r.flush();
    assert_eq!(r.installer(), limited(16_000, 3, 9_000));
    assert!(!load(&r.flash).installer_phases_defaulted());
}

#[test]
fn a_due_off_goes_before_a_shedding_store() {
    let mut r = Rig::marked(unit(&installer_v2_bytes(32_000, 1)));
    r.m.stage_shedding(limit(9_000)).expect("staged");
    r.m.observe_settings(
        0,
        &UserSettings {
            mode: Mode::Off,
            permanent_ma: 16_000,
            temporary: None,
        },
    );
    r.m.stage_system(SystemConfig::fail_safe(DEVICE_ID))
        .expect("staged");
    r.flush();
    assert_eq!(
        r.ops,
        [RecordKey::User, RecordKey::Installer, RecordKey::System]
    );
}

#[test]
fn a_factory_reset_drops_a_staged_store_and_ignores_one_in_flight() {
    for in_flight in [false, true] {
        let mut r = Rig::marked(unit(&limited(32_000, 1, 9_000)));
        r.m.stage_shedding(limit(4_000)).expect("staged");
        let op = in_flight.then(|| r.start());
        r.m.factory_reset(0);
        assert_eq!(r.m.stage_shedding(limit(4_000)), Err(StageError::Resetting));
        if let Some(op) = op {
            r.complete(&op);
        }
        r.flush();
        let refused = Completion::SheddingRefused;
        assert_eq!(r.completions.iter().filter(|c| **c == refused).count(), 1);
        assert!(!r.completions.contains(&Completion::SheddingStored));
        assert_eq!(r.m.shedding(), limit(9_000));
        assert!(r.m.reset_complete());
        assert!(!r.flash.contains_key(&2));
    }
}
