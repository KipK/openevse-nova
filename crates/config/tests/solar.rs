//! The solar settings in the installer record and mode Solar in the user record (change
//! `m2-solar-divert`, tasks 2.1 to 2.4, design D7). Stored bytes are compared with the independent
//! builders of `common`. The random sequences with power cuts are in `restart.rs`. L1.
mod common;

use common::rig::*;
use common::*;
use config::{
    decode_installer, decode_user, encode, encode_version, validate_installer, validate_solar,
    Bounds, Completion, DecodeError, FieldError, Installer, Op, Record, RecordKey, RecordStatus,
    SolarInput, Step, NORMAL_WRITE_PERIOD_MS,
};
use evse_core::charger::{Charger, Mode, UserSettings};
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

// ---- 2.2 mode Solar in the user record ----

fn user(mode: Mode) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma: 16_000,
        temporary: None,
    }
}

fn stored_mode(flash: &Flash) -> Mode {
    decode_user(&flash[&1]).expect("readable").mode
}

#[test]
fn mode_solar_is_a_third_value_of_user_record_v1() {
    let bytes = encode(&Record::User(user(Mode::Solar))).expect("fits");
    assert_eq!(bytes.as_slice(), user_mode_bytes(2, 16_000, None));
    assert_eq!(bytes[1], 1, "still version 1");
    assert_eq!(decode_user(&bytes), Ok(user(Mode::Solar)));
    let unknown = decode_user(&user_mode_bytes(3, 16_000, None));
    assert_eq!(unknown, Err(DecodeError::Payload));
}

#[test]
fn scenario_mode_solar_restored() {
    let mut r = Rig::marked(unit(&v4(32_000, 1, shed(9_000), ON)));
    r.m.observe_settings(0, &user(Mode::Solar));
    assert_eq!(r.m.next_deadline_ms(), Some(0), "due at once");
    r.flush();
    let m = load(&r.flash);
    assert_eq!(m.boot_settings(), user(Mode::Solar));
    assert!(!m.warnings().user_settings_lost);
    let ch = Charger::new(m.charger_config(), m.boot_settings());
    assert_eq!(ch.state(0).settings.mode, Mode::Solar);
}

/// The user record as the image before mode Solar reads it.
mod previous_image {
    use serde::Deserialize;

    #[derive(Debug, PartialEq, Deserialize)]
    pub enum Mode {
        Normal,
        Off,
    }

    #[derive(Debug, Deserialize)]
    pub struct User {
        pub mode: Mode,
        pub permanent_ma: u32,
        pub _temporary: Option<(u32, u64, u64)>,
    }

    pub fn decode(record: &[u8]) -> Result<User, postcard::Error> {
        postcard::from_bytes(&record[2..record.len() - 4])
    }
}

#[test]
fn the_previous_image_reads_mode_solar_as_lost_settings() {
    let record = |mode| encode(&Record::User(user(mode))).expect("fits");
    for (mode, before) in [
        (Mode::Normal, previous_image::Mode::Normal),
        (Mode::Off, previous_image::Mode::Off),
    ] {
        let u = previous_image::decode(&record(mode)).expect("readable");
        assert_eq!((u.mode, u.permanent_ma), (before, 16_000));
    }
    assert!(previous_image::decode(&record(Mode::Solar)).is_err());
    // What a record with an unknown mode gives, here as in that image: Off, never a charge.
    let mut flash = unit(&v3(32_000, 1, shed(9_000)));
    flash.insert(1, user_mode_bytes(3, 16_000, None));
    let m = load(&flash);
    assert_eq!(m.boot_settings().mode, Mode::Off);
    assert_eq!(m.boot_settings().permanent_ma, 6_000);
    assert!(m.warnings().user_settings_lost);
}

#[test]
fn scenario_mode_toggling_flood_with_three_modes() {
    let mut r = Rig::marked(unit(&v4(32_000, 1, shed(9_000), ON)));
    let cycle = [Mode::Off, Mode::Solar, Mode::Normal];
    let mut last = Mode::Normal;
    for i in 0..600 {
        last = cycle[i % 3];
        r.now += 100;
        r.m.observe_settings(r.now, &user(last));
        r.flush();
    }
    assert_ne!(last, Mode::Off);
    r.now += 100;
    r.m.observe_settings(r.now, &user(Mode::Off));
    r.now += 1_000;
    r.flush();
    assert_eq!(stored_mode(&r.flash), Mode::Off);
    r.now += 60_000;
    r.flush();
    assert_eq!(stored_mode(&r.flash), Mode::Off);
    let writes = r.ops.len();
    assert!((3..=15).contains(&writes), "{writes} user writes");
}

/// Normal and Solar share one spacing: neither goes around the other's.
#[test]
fn a_change_between_normal_and_solar_waits_for_the_write_period() {
    let mut r = Rig::marked(unit(&v4(32_000, 1, shed(9_000), ON)));
    let mut stored = None;
    for mode in [Mode::Solar, Mode::Normal, Mode::Solar] {
        r.m.observe_settings(r.now, &user(mode));
        if let Some(at) = stored {
            assert!(!r.m.user_write_due(r.now), "{mode:?} inside the period");
            assert_eq!(r.m.next_deadline_ms(), Some(at + NORMAL_WRITE_PERIOD_MS));
            r.now = at + NORMAL_WRITE_PERIOD_MS;
        }
        assert!(r.m.user_write_due(r.now));
        r.flush();
        stored = Some(r.now);
        assert_eq!(stored_mode(&r.flash), mode);
        r.now += 100;
    }
}

/// "Storage latency when heap is low", for mode Solar: only the store in flight delays it, and the
/// period above when it ends later. The figures of a slow store are measured on L2 for Off.
#[test]
fn mode_solar_is_stored_right_after_a_slow_store() {
    const SLOW_MS: u64 = 2_450;
    let mut r = Rig::marked(unit(&v4(32_000, 1, shed(9_000), ON)));
    r.m.stage_shedding(shed(4_000)).expect("staged");
    let slow = r.start();
    r.m.observe_settings(50, &user(Mode::Solar));
    assert!(r.m.poll_write(50).is_none(), "one store at a time");
    r.now = SLOW_MS;
    r.complete(&slow);
    assert!(r.m.next_deadline_ms().is_some_and(|t| t <= r.now));
    let op = r.start();
    assert!(matches!(
        &op,
        Op::Write { key: RecordKey::User, bytes } if bytes[2] == 2
    ));
    r.now += SLOW_MS;
    r.complete(&op);
    assert_eq!(r.completions.last(), Some(&Completion::UserStored));
    assert_eq!(stored_mode(&r.flash), Mode::Solar);
    assert!(r.now - 50 <= 5_000);
}

/// A change to Off never waits for the period of a stored Solar.
#[test]
fn off_right_after_solar_is_stored_at_once() {
    let mut r = Rig::marked(unit(&v4(32_000, 1, shed(9_000), ON)));
    r.m.observe_settings(0, &user(Mode::Solar));
    let solar = r.start();
    r.m.observe_settings(10, &user(Mode::Off));
    r.now = 20;
    r.complete(&solar);
    assert!(r.m.user_write_due(r.now));
    let Some(Step::Run(off)) = r.m.poll_write(r.now) else {
        panic!("the Off is not written at once");
    };
    r.complete(&off);
    assert_eq!(stored_mode(&r.flash), Mode::Off);
}

// ---- 2.3 validation ----

fn input() -> SolarInput<'static> {
    SolarInput {
        enabled: true,
        reference: "grid",
        accepted_grid_power_w: 0,
        hold_s: 300,
        battery: "none",
        refresh_delay_s: 90,
    }
}

fn refused(i: SolarInput<'_>) -> FieldError {
    validate_solar(&i).expect_err("the settings are refused")
}

/// Out of range on one numeric field: refused by name with these bounds; both bounds accepted.
fn check_range(field: &str, min: u32, max: u32, with: impl Fn(u32) -> SolarInput<'static>) {
    // 65,536 + max: a value cut to 16 bits would pass.
    let below = min.checked_sub(1);
    for bad in below.into_iter().chain([max + 1, 65_536 + max, u32::MAX]) {
        let e = refused(with(bad));
        let bounds = Bounds::Range {
            min: min.into(),
            max: max.into(),
        };
        assert_eq!((e.field, e.bounds), (field, bounds), "{bad}");
    }
    for ok in [min, max] {
        assert!(validate_solar(&with(ok)).is_ok(), "{ok}");
    }
}

#[test]
fn the_defaults_are_valid_and_give_the_default_settings() {
    let off = validate_solar(&SolarInput {
        enabled: false,
        ..input()
    });
    let update = off.expect("valid");
    assert_eq!(update.settings, Settings::DEFAULT);
    assert_eq!(update.refresh_delay_s, 90);
    assert_eq!(validate_solar(&input()).map(|u| u.settings), Ok(ON));
}

#[test]
fn the_reference_is_grid_or_solar_power() {
    for bad in ["", "Grid", "solar", "grid "] {
        let e = refused(SolarInput {
            reference: bad,
            ..input()
        });
        assert_eq!(e.field, "reference", "{bad:?}");
    }
    for (text, value) in [
        ("grid", Reference::Grid),
        ("solar_power", Reference::SolarPower),
    ] {
        let u = validate_solar(&SolarInput {
            reference: text,
            ..input()
        });
        assert_eq!(u.map(|u| u.settings.reference), Ok(value));
    }
}

#[test]
fn the_accepted_grid_power_is_0_to_5000_w() {
    check_range("accepted_grid_power_w", 0, 5_000, |w| SolarInput {
        accepted_grid_power_w: w,
        ..input()
    });
}

#[test]
fn the_hold_is_0_to_3600_s() {
    check_range("hold_s", 0, 3_600, |s| SolarInput {
        hold_s: s,
        ..input()
    });
}

#[test]
fn scenario_hold_time_too_long() {
    let e = refused(SolarInput {
        hold_s: 4_000,
        ..input()
    });
    assert_eq!(e.field, "hold_s");
}

#[test]
fn the_battery_setting_is_one_of_three() {
    for bad in ["", "None", "battery", "car_first "] {
        let e = refused(SolarInput {
            battery: bad,
            ..input()
        });
        assert_eq!(e.field, "battery", "{bad:?}");
    }
    for (text, value) in [
        ("none", Battery::None),
        ("battery_first", Battery::BatteryFirst),
        ("car_first", Battery::CarFirst),
    ] {
        // Kept with either reference, although it only counts with the grid surplus.
        for reference in ["grid", "solar_power"] {
            let u = validate_solar(&SolarInput {
                battery: text,
                reference,
                ..input()
            });
            assert_eq!(u.map(|u| u.settings.battery), Ok(value));
        }
    }
}

#[test]
fn the_refresh_delay_is_5_to_600_s() {
    check_range("refresh_delay_s", 5, 600, |s| SolarInput {
        refresh_delay_s: s,
        ..input()
    });
}

proptest! {
    /// Validation accepts exactly what the bounds say, and what it accepts encodes and reads back.
    #[test]
    fn accepted_solar_settings_round_trip(
        enabled in any::<bool>(),
        reference in 0usize..2,
        accepted_grid_power_w in prop_oneof![0u32..=5_010, any::<u32>()],
        hold_s in prop_oneof![0u32..=3_610, any::<u32>()],
        battery in 0usize..3,
        refresh_delay_s in prop_oneof![0u32..=610, any::<u32>()],
    ) {
        let ok = accepted_grid_power_w <= 5_000
            && hold_s <= 3_600
            && (5..=600).contains(&refresh_delay_s);
        let r = validate_solar(&SolarInput {
            enabled,
            reference: ["grid", "solar_power"][reference],
            accepted_grid_power_w,
            hold_s,
            battery: ["none", "battery_first", "car_first"][battery],
            refresh_delay_s,
        });
        prop_assert_eq!(r.is_ok(), ok);
        if let Ok(u) = r {
            let fields = SolarFields {
                enabled,
                reference: reference as u8,
                accepted_w: accepted_grid_power_w,
                hold_s: hold_s as u16,
                battery: battery as u8,
            };
            let value = installer(3).with_solar(u.settings);
            let bytes = encode(&Record::Installer(value)).expect("fits");
            let expected = if fields == SolarFields::DEFAULT {
                installer_v3_bytes(32_000, 3, &SheddingFields::OFF)
            } else {
                installer_v4_bytes(32_000, 3, &SheddingFields::OFF, &fields)
            };
            prop_assert_eq!(bytes.as_slice(), expected);
            prop_assert_eq!(decode_installer(&bytes), Ok(value));
        }
    }
}
