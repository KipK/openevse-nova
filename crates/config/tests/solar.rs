//! The solar settings in the installer record and mode Solar in the user record (change
//! `m2-solar-divert`, tasks 2.1 to 2.4, design D7). Stored bytes are compared with the independent
//! builders of `common`. The random sequences with power cuts are in `restart.rs`. L1.
mod common;

use common::rig::*;
use common::*;
use config::{
    decode_installer, encode, encode_version, validate_installer, DecodeError, Installer, Record,
    RecordKey, RecordStatus,
};
use evse_core::charger::Charger;
use evse_core::constraints::Gate;
use evse_core::shedding;
use evse_core::solar::{Battery, Reference, Settings};
use proptest::prelude::*;

const LARGEST: SolarFields = SolarFields {
    enabled: true,
    reference: 1,
    accepted_w: 5_000,
    hold_s: 3_600,
    battery: 2,
};

/// The option on, nothing else changed.
const ON: Settings = Settings {
    enabled: true,
    ..Settings::DEFAULT
};

fn shed(power_limit_w: u32) -> shedding::Settings {
    shedding::Settings {
        enabled: true,
        power_limit_w,
        ..shedding::Settings::DISABLED
    }
}

fn v3(max_ma: u32, phases: u8, s: shedding::Settings) -> Vec<u8> {
    installer_v3_bytes(max_ma, phases, &s.into())
}

fn v4(max_ma: u32, phases: u8, s: shedding::Settings, solar: Settings) -> Vec<u8> {
    installer_v4_bytes(max_ma, phases, &s.into(), &solar.into())
}

fn installer(phases: u8) -> Installer {
    validate_installer(32_000, phases).expect("valid")
}

// ---- 2.1 the record ----

#[test]
fn the_largest_v4_record_matches_its_golden() {
    let value = validate_installer(80_000, 3)
        .expect("valid")
        .with_shedding(shedding::Settings {
            enabled: true,
            power_limit_w: 500_000,
            current_limit_ma: 1_000_000,
            refresh_delay_s: 600,
            fallback: shedding::Fallback::Min,
            rise_filter_s: 900,
        })
        .with_solar(Settings {
            enabled: true,
            reference: Reference::SolarPower,
            accepted_w: 5_000,
            hold_s: 3_600,
            battery: Battery::CarFirst,
        });
    let golden = golden("installer_v4_largest.bin");
    assert_eq!(golden.len(), 29);
    let bytes = encode(&Record::Installer(value)).expect("fits");
    assert_eq!(bytes.as_slice(), golden);
    let shedding = SheddingFields::from(value.shedding());
    assert_eq!(golden, installer_v4_bytes(80_000, 3, &shedding, &LARGEST));
    assert_eq!(decode_installer(&golden), Ok(value));
}

#[test]
fn a_damaged_v4_record_never_decodes() {
    let good = golden("installer_v4_largest.bin");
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
fn a_v4_value_outside_the_rules_is_unreadable() {
    let with =
        |s: SolarFields| decode_installer(&installer_v4_bytes(32_000, 3, &SheddingFields::OFF, &s));
    assert_eq!(with(LARGEST).map(|i| i.solar().accepted_w), Ok(5_000));
    let cases = [
        SolarFields {
            reference: 2,
            ..LARGEST
        },
        SolarFields {
            accepted_w: 5_001,
            ..LARGEST
        },
        SolarFields {
            hold_s: 3_601,
            ..LARGEST
        },
        SolarFields {
            battery: 3,
            ..LARGEST
        },
    ];
    for s in cases {
        assert!(with(s).is_err(), "{s:?}");
    }
    // The rules of the v3 part hold too.
    for (phases, shedding) in [
        (2, SheddingFields::OFF),
        (
            3,
            SheddingFields {
                refresh_delay_s: 4,
                ..SheddingFields::OFF
            },
        ),
    ] {
        let bytes = installer_v4_bytes(32_000, phases, &shedding, &LARGEST);
        assert!(decode_installer(&bytes).is_err(), "{phases} {shedding:?}");
    }
    let good = golden("installer_v4_largest.bin");
    let longer = [&good[2..good.len() - 4], &[0]].concat();
    assert_eq!(
        decode_installer(&envelope(2, 4, &longer)),
        Err(DecodeError::Payload)
    );
}

/// v4 is written only for solar settings that differ from the defaults, and no older version ever
/// drops them.
#[test]
fn v4_is_written_only_when_it_is_needed() {
    let hold_only = Settings {
        hold_s: 60,
        ..Settings::DEFAULT
    };
    for solar in [ON, hold_only] {
        let value = Record::Installer(installer(1).with_solar(solar));
        for v in 0..=5 {
            assert_eq!(encode_version(&value, v).is_ok(), v == 4, "v{v}");
        }
    }
    let plain = Record::Installer(installer(1).with_solar(Settings::DEFAULT));
    for v in 0..=5 {
        let ok = encode_version(&plain, v).is_ok();
        assert_eq!(ok, (1..=3).contains(&v), "v{v}");
    }
    assert_eq!(encode(&plain).expect("fits")[1], 3);
}

/// The second barrier behind the job: a stored bad value would read back as an unreadable record.
#[test]
fn the_encoder_refuses_solar_values_outside_the_rules() {
    for bad in [
        Settings {
            accepted_w: 5_001,
            ..ON
        },
        Settings {
            hold_s: 3_601,
            ..ON
        },
    ] {
        let value = Record::Installer(installer(3).with_solar(bad));
        assert!(encode(&value).is_err(), "{bad:?}");
    }
}

proptest! {
    /// Total: any payload under a valid envelope decodes or is refused; a decoded record
    /// re-encodes and reads back.
    #[test]
    fn arbitrary_v4_payloads_never_panic(
        noise in prop::collection::vec(any::<u8>(), 0..=32),
        tail in prop::collection::vec(prop_oneof![0u8..=3, any::<u8>()], 0..=8),
        valid_start in any::<bool>(),
    ) {
        // A valid v3 part first, half of the time, so that the solar part is reached.
        let v3 = golden("installer_v3_largest.bin");
        let payload = if valid_start { [&v3[2..v3.len() - 4], &tail].concat() } else { noise };
        if let Ok(i) = decode_installer(&envelope(2, 4, &payload)) {
            let again = encode(&Record::Installer(i)).expect("a decoded record re-encodes");
            prop_assert_eq!(decode_installer(&again), Ok(i));
        }
    }
}

#[test]
fn scenario_record_from_before_solar() {
    let v3_limited = v3(32_000, 3, shed(9_000));
    for (name, record, phases, shedding) in [
        (
            "v1",
            golden("installer_v1_32000.bin"),
            1,
            shedding::Settings::DISABLED,
        ),
        (
            "v2",
            golden("installer_v2_32000_3.bin"),
            3,
            shedding::Settings::DISABLED,
        ),
        ("v3", v3_limited, 3, shed(9_000)),
    ] {
        let m = load(&unit(&record));
        assert_eq!(m.solar(), Settings::DEFAULT, "{name}");
        assert!(!m.solar().enabled, "{name}");
        assert_eq!(m.accepted_installer_max_ma(), 32_000, "{name}");
        assert_eq!(m.installer_phases(), phases, "{name}");
        assert_eq!(m.shedding(), shedding, "{name}");
        assert!(!m.warnings().installer_unreadable, "{name}");
        assert_eq!(m.boot_status(RecordKey::Installer), RecordStatus::Loaded);
    }
}

#[test]
fn scenario_unit_that_never_used_solar() {
    let mut r = Rig::marked(unit(&v3(32_000, 3, shed(9_000))));
    r.m.stage_shedding(shed(4_000)).expect("staged");
    r.flush();
    assert_eq!(r.installer(), v3(32_000, 3, shed(4_000)));
    r.stage_limits(20_000, 3).expect("staged");
    r.flush();
    assert_eq!(r.installer(), v3(20_000, 3, shed(4_000)));
}

/// The other way round: every other store of the record keeps the solar settings.
#[test]
fn limits_and_shedding_stores_keep_the_solar_settings() {
    let mut r = Rig::marked(unit(&v4(32_000, 3, shed(9_000), ON)));
    assert_eq!(r.m.solar(), ON);
    r.m.stage_shedding(shed(4_000)).expect("staged");
    r.flush();
    assert_eq!(r.installer(), v4(32_000, 3, shed(4_000), ON));
    // A decrease that fails, then its retry.
    r.failing = true;
    r.stage_limits(20_000, 3).expect("staged");
    r.flush();
    r.failing = false;
    r.now += config::RETRY_MS;
    r.flush();
    assert_eq!(r.installer(), v4(20_000, 3, shed(4_000), ON));
    // Before the image mark of a later update: written in the version read.
    let mut r = Rig::boot(r.flash);
    r.stage_limits(16_000, 1).expect("staged");
    r.flush();
    assert_eq!(r.installer(), v4(16_000, 1, shed(4_000), ON));
    assert_eq!(load(&r.flash).solar(), ON);
}

#[test]
fn a_damaged_v4_record_never_lets_a_charge_start() {
    let m = load(&unit(&damaged(v4(32_000, 3, shed(9_000), ON))));
    assert!(m.warnings().installer_unreadable);
    assert_eq!(m.solar(), Settings::DEFAULT, "the option is off");
    let ch = Charger::new(m.charger_config(), m.boot_settings());
    assert!(ch.state(0).closed.contains(Gate::InstallerConfigInvalid));
    assert_eq!(ch.state(0).permitted_ma, 0);
}
