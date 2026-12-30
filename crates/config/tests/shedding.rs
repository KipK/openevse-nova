//! The load shedding settings in the installer record (change `m2-load-shedding`, tasks 2.1 to
//! 2.3, design D8): the record, the validation rules and the job in the
//! `ConfigManager`. Stored bytes are compared with the independent builders of `common`. The
//! random sequences with power cuts are in `restart.rs`. L1.
mod common;

use common::rig::*;
use common::*;
use config::{
    decode_installer, encode, validate_installer, validate_shedding, Bounds, Completion,
    FieldError, Record, RecordKey, RecordStatus, SheddingInput, StageError, SystemConfig, RETRY_MS,
};
use evse_core::charger::{Charger, Mode, UserSettings};
use evse_core::constraints::Gate;
use evse_core::shedding::{Fallback, Settings};
use proptest::prelude::*;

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
fn the_largest_shedding_settings_are_stored() {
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
    assert_eq!(
        bytes.as_slice(),
        installer_shedding_bytes(80_000, 3, &largest_fields())
    );
    let back = decode_installer(&bytes).expect("readable");
    assert_eq!(back, installer);
    assert_eq!(back.shedding(), shedding);
}

#[test]
fn a_value_outside_the_rules_is_unreadable() {
    let ok = largest_fields();
    let with =
        |phases, s: SheddingFields| decode_installer(&installer_shedding_bytes(32_000, phases, &s));
    for phases in [1, 3] {
        assert!(with(phases, ok).is_ok_and(|i| i.phases() == phases));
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
}

proptest! {
    /// Total: any payload under a valid envelope decodes or is refused; a decoded record
    /// re-encodes and reads back.
    #[test]
    fn arbitrary_payloads_never_panic(
        payload in prop::collection::vec(any::<u8>(), 0..=32),
    ) {
        if let Ok(i) = decode_installer(&stored(2, &payload)) {
            let again = encode(&Record::Installer(i)).expect("a decoded record re-encodes");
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
                installer_shedding_bytes(32_000, 3, &SheddingFields::from(s))
            );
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
    let mut r = Rig::marked(unit(&installer_phases_bytes(32_000, 1)));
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

/// An installer record with a power limit, W.
fn limited(max_ma: u32, phases: u8, power_limit_w: u32) -> Vec<u8> {
    installer_shedding_bytes(max_ma, phases, &SheddingFields::from(limit(power_limit_w)))
}

/// Commissioned, and shedding never set.
#[test]
fn scenario_limits_stored_without_shedding() {
    let mut r = Rig::marked(Flash::from([(4, credentials_bytes(1, 2))]));
    assert_eq!(r.m.shedding(), Settings::DISABLED, "a fresh unit");
    r.stage_limits(32_000, 3).expect("claimed");
    r.flush();
    assert_eq!(r.installer(), installer_phases_bytes(32_000, 3));
    let m = load(&r.flash);
    assert_eq!(m.shedding(), Settings::DISABLED);
    assert_eq!(m.accepted_installer_max_ma(), 32_000);
    assert_eq!(m.installer_phases(), 3);
    assert!(!m.warnings().installer_unreadable);
    assert_eq!(m.boot_status(RecordKey::Installer), RecordStatus::Loaded);
}

#[test]
fn scenario_damaged_installer_record() {
    let limited = limited(32_000, 1, 9_000);
    for (name, record) in [
        ("damaged", damaged(limited.clone())),
        ("newer format", envelope(2, 0x81, payload_of(&limited))),
        ("earlier format", golden("installer_v4_largest.bin")),
    ] {
        let m = load(&unit(&record));
        assert!(m.warnings().installer_unreadable, "{name}");
        assert_eq!(m.shedding(), Settings::UNREADABLE, "{name}");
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
    let mut r = Rig::marked(unit(&installer_phases_bytes(32_000, 3)));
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

/// Before the mark a limits job is written at once, the whole value kept.
#[test]
fn scenario_lower_maximum_before_the_image_mark() {
    let solar = SolarFields {
        enabled: true,
        ..SolarFields::DEFAULT
    };
    let shed = SheddingFields::from(limit(9_000));
    let record = |max_ma| installer_solar_bytes(max_ma, 3, &shed, &solar);
    let mut r = Rig::boot(unit(&record(32_000)));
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
    assert_eq!(r.installer(), record(16_000));
    // The retry of an unsaved decrease too.
    let mut r = Rig::boot(unit(&record(32_000)));
    r.failing = true;
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    r.failing = false;
    r.now += RETRY_MS;
    r.flush();
    assert_eq!(r.installer(), record(16_000));
    assert!(!r.m.warnings().installer_not_saved);
}

#[test]
fn scenario_limits_stored_again_after_the_damage() {
    let flash = unit(&damaged(limited(32_000, 1, 9_000)));
    // Before the mark, refused whatever the phase count, and never queued: the previous image may
    // still read the record (evolve-nvs-config D4).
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
        installer_shedding_bytes(20_000, 3, &SheddingFields::LOST)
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
        installer_phases_bytes(32_000, 3),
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
    let mut r = Rig::marked(unit(&installer_phases_bytes(32_000, 1)));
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
    let flash = unit(&damaged(limited(32_000, 3, 9_000)));
    let mut r = Rig::marked(flash.clone());
    assert!(r.m.installer_phases_defaulted());
    for settings in [limit(9_000), Settings::DISABLED] {
        assert_eq!(r.m.stage_shedding(settings), Err(StageError::LimitsNotSet));
    }
    r.flush();
    assert_eq!(r.flash, flash, "nothing is stored or queued");
    // Limits that are not stored choose no count.
    r.failing = true;
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    assert!(r.m.installer_phases_defaulted());
    assert_eq!(
        r.m.stage_shedding(limit(9_000)),
        Err(StageError::LimitsNotSet)
    );
    r.failing = false;
    r.stage_limits(16_000, 3).expect("staged");
    r.flush();
    assert!(!r.m.installer_phases_defaulted());
    r.m.stage_shedding(limit(9_000)).expect("accepted");
    r.flush();
    assert_eq!(r.installer(), limited(16_000, 3, 9_000));
    assert!(!load(&r.flash).installer_phases_defaulted());
}

#[test]
fn a_due_off_goes_before_a_shedding_store() {
    let mut r = Rig::marked(unit(&installer_phases_bytes(32_000, 1)));
    r.m.stage_shedding(limit(9_000)).expect("staged");
    r.m.observe_user(
        0,
        &UserSettings {
            mode: Mode::Off,
            permanent_ma: 16_000,
            temporary: None,
        },
        None,
        false,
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
