mod common;

use common::*;
use config::{
    charger_config, decode, decode_credentials, decode_energy, decode_installer,
    decode_provisioning, decode_system, decode_user, decode_user_record, encode, max_record_len,
    validate_installer, validate_vehicle, Bounds, Credentials, DecodeError, EnergyRecord,
    FieldError, Pages, PinRecord, Provisioning, Record, RecordKey, Secret, SystemConfig,
    SystemInput, SystemView, UserRecord, VehicleInput, MAX_RECORD_LEN,
};
use evse_core::charger::{
    LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings, WakeOptions,
};
use evse_core::schedule::Schedule;
use evse_core::screen::DisplayText;
use evse_core::status_led::Settings as LedSettings;

fn user(mode: Mode, ma: u32) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma: ma,
        temporary: None,
    }
}

fn sys_input<'a>() -> SystemInput<'a> {
    SystemInput {
        nominal_voltage_mv: 230_000,
        hostname: "nova-a1b2c3",
        wifi_ssid: "HomeNet",
        wifi_psk: "correct horse",
        sntp_server: "pool.ntp.org",
        extra_host_names: &[],
    }
}

fn names(s: &SystemConfig) -> Vec<&str> {
    s.extra_host_names.iter().map(|n| n.as_str()).collect()
}

fn pin() -> PinRecord {
    PinRecord {
        alg: 1,
        iterations: 10_000,
        salt: core::array::from_fn(|i| i as u8),
        hash: core::array::from_fn(|i| 32 + i as u8),
    }
}

/// Field-wise comparison for tests only: `PinRecord` has no `PartialEq` on purpose.
fn pin_fields(p: &PinRecord) -> (u8, u32, [u8; 16], [u8; 32]) {
    (p.alg, p.iterations, p.salt, p.hash)
}

// ---- 2.1 envelope, golden records ----

/// The golden record of each kind, with the one of the newest layout before version 0x80.
const GOLDEN: [(RecordKey, &str, &str); 7] = [
    (RecordKey::User, "user_80.bin", "user_v3_schedule.bin"),
    (
        RecordKey::Installer,
        "installer_80.bin",
        "installer_v4_largest.bin",
    ),
    (RecordKey::System, "system_80.bin", "system_v1.bin"),
    (
        RecordKey::Credentials,
        "credentials_80.bin",
        "credentials_v1.bin",
    ),
    (
        RecordKey::Provisioning,
        "provisioning_80.bin",
        "provisioning_v1.bin",
    ),
    (RecordKey::Energy, "energy_80.bin", "energy_v1.bin"),
    (RecordKey::Mqtt, "mqtt_80.bin", "mqtt_v5_largest.bin"),
];

/// The kind that had no earlier format.
const VEHICLE_GOLDEN: (RecordKey, &str) = (RecordKey::Vehicle, "vehicle_80.bin");

/// evolve-nvs-config I1: the transition image rewrites a record without touching its payload.
#[test]
fn the_fixed_part_is_the_payload_of_the_newest_earlier_layout() {
    for (key, current, earlier) in GOLDEN {
        let (current, earlier) = (golden(current), golden(earlier));
        assert_eq!(payload_of(&current), payload_of(&earlier), "{key:?}");
        assert_eq!(current, stored(key as u8, payload_of(&earlier)), "{key:?}");
        assert!(earlier[1] < 0x80);
        assert_eq!(
            decode(key, &earlier).err(),
            Some(DecodeError::EarlierVersion(earlier[1])),
            "{key:?}: an earlier format is not decoded"
        );
    }
}

#[test]
fn golden_records_are_the_current_encoding() {
    let current = GOLDEN.map(|(key, current, _)| (key, current));
    for (key, name) in current.into_iter().chain([VEHICLE_GOLDEN]) {
        let bytes = golden(name);
        let rec = decode(key, &bytes).unwrap();
        assert_eq!(encode(&rec).unwrap().as_slice(), &bytes[..], "{key:?}");
    }
}

#[test]
fn golden_records_decode_to_their_values() {
    let s = decode_system(&golden("system_80.bin")).expect("system golden readable");
    assert_eq!(s.nominal_voltage_mv, 230_000);
    assert_eq!(s.hostname.as_str(), "nova-a1b2c3");
    assert_eq!(s.wifi_ssid.as_str(), "HomeNet");
    assert_eq!(s.wifi_psk.expose(), b"correct horse");
    assert_eq!(s.sntp_server.as_str(), "pool.ntp.org");
    assert_eq!(names(&s), ["nova.lan", "nova.fritz.box"]);
    let c = decode_credentials(&golden("credentials_80.bin")).expect("credentials golden");
    assert_eq!(pin_fields(&c.installer_pin), pin_fields(&pin()));
    assert_eq!(c.open_pages, Pages::SCHEDULE, "never chosen");
    let p = decode_provisioning(&golden("provisioning_80.bin")).expect("provisioning golden");
    assert_eq!(p.ap_psk.expose(), b"k7Tq-93xZ_mA");
    assert_eq!(
        decode_energy(&golden("energy_80.bin")),
        Ok(EnergyRecord {
            total_mwh: 12_345_678_901,
            session_mwh: 4_321_000,
            session_time_s: 5_400,
            session_open: true,
            importable: false,
            session_started_at_s: 0,
        })
    );
    // The user, installer, MQTT and vehicle ones: `schedule.rs`, `solar.rs`, `mqtt.rs`, `vehicle.rs`.
}

/// Reads as the settings it was written from: `user_bytes` and the encoder agree.
#[test]
fn a_user_record_with_a_temporary_limit_round_trips() {
    let temporary = (10_000, 1_767_225_600, 1_767_229_200);
    let bytes = user_bytes(false, 16_000, Some(temporary));
    let u = decode_user(&bytes).unwrap();
    assert_eq!(
        u,
        UserSettings {
            mode: Mode::Normal,
            permanent_ma: 16_000,
            temporary: Some(TemporarySetting {
                limit_ma: 10_000,
                set_at_unix_s: 1_767_225_600,
                until_unix_s: 1_767_229_200,
            }),
        }
    );
    assert_eq!(encode(&Record::User(u.into())).unwrap().as_slice(), bytes);
    let off = user_bytes(true, 12_000, None);
    assert_eq!(decode_user(&off), Ok(user(Mode::Off, 12_000)));
}

/// A record holds 1 or 3 phases.
#[test]
fn installer_phase_counts() {
    for phases in [0u8, 2, 4, 255] {
        assert!(
            matches!(
                decode_installer(&installer_phases_bytes(32_000, phases)),
                Err(DecodeError::Invalid(FieldError {
                    field: "phases",
                    ..
                }))
            ),
            "{phases} phases"
        );
    }
    // The stored phase count reaches the charger at boot; 1 without a record.
    let s = SystemConfig::fail_safe([1, 2, 3]);
    let bytes = installer_phases_bytes(32_000, 3);
    let i = decode_installer(&bytes).unwrap();
    assert_eq!(i.phases(), 3);
    assert_eq!(encode(&Record::Installer(i)).unwrap().as_slice(), bytes);
    assert_eq!(charger_config(Some(&i), &s).installer_phases, 3);
    assert_eq!(charger_config(None, &s).installer_phases, 1);
}

// ---- entries ----

/// One valid record of each kind, without entries.
fn one_of_each() -> Vec<(RecordKey, Vec<u8>)> {
    let current = GOLDEN.map(|(key, current, _)| (key, current));
    let all = current.into_iter().chain([VEHICLE_GOLDEN]);
    all.map(|(key, name)| match key {
        // The largest one leaves no room for entries.
        RecordKey::Mqtt => (key, mqtt_bytes(&MqttFields::BASIC)),
        _ => (key, golden(name)),
    })
    .collect()
}

/// Entries that this image does not know: the record reads as if they were not there, and the next
/// write drops them.
#[test]
fn unknown_entries_are_skipped_and_not_written_again() {
    let entries = [entry(200, &[]), entry(255, b"option")].concat();
    for (key, bytes) in one_of_each() {
        let rec = decode(key, &with_entries(&bytes, &entries)).unwrap();
        assert_eq!(encode(&rec).unwrap().as_slice(), bytes, "{key:?}");
    }
}

#[test]
fn malformed_entries_make_the_record_unreadable() {
    let ok = entry(200, &[1, 2]);
    let cases: [(&str, Vec<u8>); 7] = [
        ("number 0", entry(0, &[1])),
        ("repeated", [ok.clone(), ok.clone()].concat()),
        ("out of order", [ok.clone(), entry(199, &[1])].concat()),
        ("a number alone", vec![200]),
        ("half a length", vec![200, 1]),
        ("a length past the end", vec![200, 3, 0, 1, 2]),
        ("bytes after an entry", [ok, vec![0]].concat()),
    ];
    for (key, bytes) in one_of_each() {
        for (name, entries) in &cases {
            assert_eq!(
                decode(key, &with_entries(&bytes, entries)).err(),
                Some(DecodeError::Payload),
                "{key:?}, {name}"
            );
        }
    }
}

/// Codec half of spec "Corrupted byte"; the warning is checked through the manager.
#[test]
fn codec_corrupted_byte() {
    let good = installer_bytes(32_000);
    for i in 0..good.len() {
        for bit in [0x01u8, 0x80] {
            let mut bad = good.clone();
            bad[i] ^= bit;
            assert!(decode(RecordKey::Installer, &bad).is_err(), "byte {i}");
        }
    }
    let mut bad = good.clone();
    bad[3] ^= 0x10;
    assert_eq!(decode_installer(&bad).err(), Some(DecodeError::BadCrc));
}

/// Codec half of spec "Record from a newer firmware"; the replacement is checked through
/// the manager.
#[test]
fn codec_record_from_a_newer_firmware() {
    let mut payload = varint(1);
    payload.extend(varint(12_000));
    payload.push(0);
    let newer = envelope(1, 0x81, &payload);
    assert_eq!(
        decode_user(&newer).err(),
        Some(DecodeError::NewerVersion(0x81))
    );
    for version in [0, 1, 0x7F] {
        assert_eq!(
            decode_user(&envelope(1, version, &payload)).err(),
            Some(DecodeError::EarlierVersion(version))
        );
    }
}

#[test]
fn record_under_the_wrong_key_is_unreadable() {
    let bytes = installer_bytes(32_000);
    assert_eq!(decode_user(&bytes).err(), Some(DecodeError::WrongKey));
}

#[test]
fn trailing_payload_bytes_are_unreadable() {
    let bytes = with_entries(&installer_bytes(32_000), &[0]);
    assert_eq!(decode_installer(&bytes).err(), Some(DecodeError::Payload));
}

#[test]
fn short_and_long_inputs() {
    assert_eq!(decode_user(&[]).err(), Some(DecodeError::TooShort));
    assert_eq!(decode_user(&[0; 5]).err(), Some(DecodeError::TooShort));
    assert_eq!(
        decode_user(&[0; MAX_RECORD_LEN + 1]).err(),
        Some(DecodeError::TooLong)
    );
}

#[test]
fn encode_decode_round_trip() {
    let recs = [
        Record::User(user(Mode::Normal, 6_000).into()),
        Record::Installer(validate_installer(80_000, 1).unwrap()),
        Record::Installer(validate_installer(6_000, 3).unwrap()),
        Record::System(config::validate_system(&sys_input()).unwrap()),
        Record::Credentials(Credentials {
            installer_pin: pin(),
            open_pages: Pages::DEFAULT,
        }),
    ];
    for r in recs {
        let bytes = encode(&r).unwrap();
        let back = decode(r.key(), &bytes).unwrap();
        assert_eq!(format!("{back:?}"), format!("{r:?}"));
        assert_eq!(encode(&back).unwrap(), bytes);
    }
    let Ok(Record::Credentials(c)) = decode(
        RecordKey::Credentials,
        &encode(&Record::Credentials(Credentials {
            installer_pin: pin(),
            open_pages: Pages::DEFAULT,
        }))
        .unwrap(),
    ) else {
        panic!("credentials round trip")
    };
    assert_eq!(pin_fields(&c.installer_pin), pin_fields(&pin()));
}

/// The credentials record of [`pin`] with `pages` open, as the encoder writes it.
fn credentials_opening(pages: Pages) -> Vec<u8> {
    let record = Record::Credentials(Credentials {
        installer_pin: pin(),
        open_pages: pages,
    });
    encode(&record).expect("valid").to_vec()
}

/// m3-settings-by-subject D5: the choice is an entry of the credentials record, and every set of
/// pages is read back.
#[test]
fn the_open_pages_are_kept_with_the_password() {
    let golden = golden("credentials_80.bin");
    assert_eq!(credentials_opening(Pages::DEFAULT), golden, "no entry");
    // The entry holds two bytes at most (postcard varint of 10 bits).
    let every_page = with_entries(&golden, &entry(1, &varint(0x3FF)));
    assert_eq!(credentials_opening(Pages::ALL), every_page);
    for bits in 0..1024u32 {
        let pages = Pages::NAMED.iter().enumerate();
        let pages = pages.filter(|(n, _)| bits & (1 << n) != 0);
        let pages = pages.fold(Pages::NONE, |set, (_, (_, page))| set.with(*page));
        let stored = credentials_opening(pages);
        let back = decode_credentials(&stored).expect("readable");
        assert_eq!(back.open_pages, pages, "{bits:#x}");
        assert_eq!(pin_fields(&back.installer_pin), pin_fields(&pin()));
    }
}

/// A bit that is no page opens nothing: neither Access, Electrical installation nor Safety has one.
#[test]
fn an_unknown_bit_of_the_open_pages_opens_nothing() {
    let golden = golden("credentials_80.bin");
    let decoded = |bits| {
        let bytes = with_entries(&golden, &entry(1, &varint(bits)));
        decode_credentials(&bytes).map(|c| c.open_pages)
    };
    assert_eq!(decoded(0xFC00), Ok(Pages::NONE));
    assert_eq!(decoded(0xFC02), Ok(Pages::SOLAR));
    assert_eq!(decoded(0x1_0000), Err(DecodeError::Payload), "not 16 bits");
}

/// A cut or changed record never opens a page: it is unreadable as a whole, which asks for a
/// factory reset.
#[test]
fn a_damaged_credentials_record_opens_nothing() {
    let whole = credentials_opening(Pages::ALL);
    for cut in 0..whole.len() {
        assert!(decode_credentials(&whole[..cut]).is_err(), "{cut} bytes");
        let mut changed = whole.clone();
        changed[cut] ^= 0x10;
        assert!(decode_credentials(&changed).is_err(), "byte {cut}");
    }
}

/// Codec half of spec "Stored limit above the installer maximum": the record stays
/// readable. The clamp is asserted through the manager and a `Charger` (tests/charger.rs).
#[test]
fn codec_user_limit_above_the_installer_maximum_stays_readable() {
    assert_eq!(
        decode_user(&user_bytes(false, 40_000, None)),
        Ok(user(Mode::Normal, 40_000))
    );
}

#[test]
fn charger_config_takes_voltage_and_keeps_link_defaults() {
    let mut s = SystemConfig::fail_safe([1, 2, 3]);
    s.nominal_voltage_mv = 240_000;
    let cfg = charger_config(Some(&validate_installer(16_000, 1).unwrap()), &s);
    assert_eq!(cfg.link.voltage_mv, 240_000);
    let expect = rapi::link::LinkConfig {
        voltage_mv: 240_000,
        ..Default::default()
    };
    assert_eq!(cfg.link, expect);
    assert_eq!(s.hostname.as_str(), "nova-010203");
    // No readable installer record: the fail-safe 0 mA (design D4).
    assert_eq!(charger_config(None, &s).installer_max_ma, 0);
}

// ---- the settings of the status LEDs (m4-status-led D6) ----

fn led(brightness_pct: u8, rest_brightness_pct: u8, rest_delay_s: u16) -> LedSettings {
    LedSettings {
        brightness_pct,
        rest_brightness_pct,
        rest_delay_s,
    }
}

/// A system record as an image without these settings writes it.
fn earlier_system() -> Vec<u8> {
    let payload = system_payload(240_000, "garage", "HomeNet", "correct horse", "time.lan");
    stored(RecordKey::System as u8, &payload)
}

#[test]
fn scenario_record_of_an_earlier_image() {
    let s = decode_system(&earlier_system()).expect("readable");
    assert!(!s.wake.wake_vehicle && !s.wake.short_charge);
    assert_eq!(s.led, led(40, 5, 60));
    assert_eq!(s.wifi_ssid.as_str(), "HomeNet");
    assert_eq!(s.nominal_voltage_mv, 240_000);
    // The defaults are not stored.
    let again = encode(&Record::System(s)).expect("valid");
    assert_eq!(again.to_vec(), earlier_system());
}

/// What an older image reads is the record without the entries that it does not know.
#[test]
fn led_settings_are_three_entries() {
    let mut s = decode_system(&earlier_system()).expect("readable");
    s.led = led(20, 1, 3_600);
    let bytes = encode(&Record::System(s.clone())).expect("valid").to_vec();
    let entries = [entry(3, &[20]), entry(4, &[1]), entry(5, &[0x90, 0x1C])].concat();
    assert_eq!(bytes, with_entries(&earlier_system(), &entries));
    assert_eq!(decode_system(&bytes), Ok(s));
}

#[test]
fn a_led_setting_out_of_its_range_is_refused_by_name() {
    let stored = |settings| {
        let mut s = decode_system(&earlier_system()).expect("readable");
        s.led = settings;
        encode(&Record::System(s)).map(|_| ()).map_err(|e| e.field)
    };
    for ok in [led(0, 0, 10), led(100, 100, 3_600)] {
        assert_eq!(stored(ok), Ok(()), "{ok:?}");
    }
    for (bad, field) in [
        (led(101, 0, 60), "brightness_pct"),
        (led(40, 101, 60), "rest_brightness_pct"),
        (led(40, 0, 9), "rest_delay_s"),
        (led(40, 0, 3_601), "rest_delay_s"),
    ] {
        assert_eq!(stored(bad), Err(field), "{bad:?}");
    }
    // Stored by no image: the record is unreadable, and every setting reads as its default.
    let bytes = with_entries(&earlier_system(), &entry(3, &[101]));
    assert!(matches!(
        decode_system(&bytes),
        Err(DecodeError::Invalid(e)) if e.field == "brightness_pct"
    ));
    // Never cut to fit.
    let wide = config::validate_led(256 + 40, 0, 60);
    assert_eq!(wide.map_err(|e| e.field), Err("brightness_pct"));
    let wide = config::validate_led(40, 0, 65_536 + 60);
    assert_eq!(wide.map_err(|e| e.field), Err("rest_delay_s"));
}

// ---- who writes the controller's display (m4-controller-display D10) ----

/// What an older image reads is the record without the entry: the controller's text.
#[test]
fn the_display_text_is_one_entry() {
    let s = decode_system(&earlier_system()).expect("readable");
    assert_eq!(s.display_text, DisplayText::Controller);
    // 1 and 2 are those of earlier images, 3 to 9 are `m6-language-packs` D11.
    for (text, stored) in [
        (DisplayText::En, 1),
        (DisplayText::Fr, 2),
        (DisplayText::Es, 3),
        (DisplayText::De, 4),
        (DisplayText::Cs, 5),
        (DisplayText::Nl, 6),
        (DisplayText::It, 7),
        (DisplayText::Pt, 8),
        (DisplayText::Hu, 9),
    ] {
        let s = SystemConfig {
            display_text: text,
            ..s.clone()
        };
        let bytes = encode(&Record::System(s.clone())).expect("valid").to_vec();
        assert_eq!(bytes, with_entries(&earlier_system(), &entry(6, &[stored])));
        assert_eq!(decode_system(&bytes), Ok(s));
    }
}

/// `m4-screen-at-rest`: an older image reads the default, dark at rest.
#[test]
fn the_display_that_stays_lit_is_one_entry() {
    let s = decode_system(&earlier_system()).expect("readable");
    assert!(s.display_off_at_rest);
    let s = SystemConfig {
        display_off_at_rest: false,
        ..s
    };
    let bytes = encode(&Record::System(s.clone())).expect("valid").to_vec();
    assert_eq!(bytes, with_entries(&earlier_system(), &entry(7, &[0])));
    assert_eq!(decode_system(&bytes), Ok(s));
}

#[test]
fn scenario_manual_start_option_of_an_earlier_record() {
    let mut system = decode_system(&earlier_system()).unwrap();
    assert!(!system.wake.manual_start, "off");
    system.wake.manual_start = true;
    let bytes = encode(&Record::System(system.clone())).unwrap();
    assert_eq!(
        bytes.to_vec(),
        with_entries(&earlier_system(), &entry(9, &[1]))
    );
    assert_eq!(decode_system(&bytes), Ok(system));
}

/// Without the entry, as an older image writes the record: the car waits for a new start.
#[test]
fn scenario_start_dropped_by_an_older_image() {
    let earlier = golden("user_80.bin");
    let mut user = decode_user_record(&earlier).unwrap();
    assert!(!user.start_given);
    user.start_given = true;
    let bytes = encode(&Record::User(user)).unwrap();
    assert_eq!(bytes.to_vec(), with_entries(&earlier, &entry(3, &[1])));
    assert_eq!(decode_user_record(&bytes), Ok(user));
}

#[test]
fn the_two_wake_options_are_one_entry() {
    let mut system = decode_system(&earlier_system()).unwrap();
    for (wake_vehicle, short_charge) in [(true, false), (false, true), (true, true)] {
        system.wake = WakeOptions {
            wake_vehicle,
            short_charge,
            manual_start: false,
        };
        let bytes = encode(&Record::System(system.clone())).unwrap();
        let wake = entry(8, &[u8::from(wake_vehicle), u8::from(short_charge)]);
        assert_eq!(bytes.to_vec(), with_entries(&earlier_system(), &wake));
        assert_eq!(decode_system(&bytes), Ok(system.clone()));
    }
}

/// Spec `config` "Language of a newer image". An earlier image does the same with 3 to 9.
#[test]
fn scenario_language_of_a_newer_image() {
    let earlier = decode_system(&earlier_system()).expect("readable");
    for value in [0, 10, 255] {
        let bytes = with_entries(&earlier_system(), &entry(6, &[value]));
        assert_eq!(decode_system(&bytes).as_ref(), Ok(&earlier), "{value}");
    }
}

// ---- 2.2 validation ----

fn range(field: &'static str, min: u64, max: u64) -> FieldError {
    FieldError {
        field,
        bounds: Bounds::Range { min, max },
    }
}

#[test]
fn scenario_installer_maximum_too_high() {
    assert_eq!(
        config::validate_installer(100_000, 1),
        Err(range("max_current_ma", 6000, 80_000))
    );
    // An `Installer` exists only through validation, so 100000 mA cannot be encoded; the
    // "stored record is unchanged" half is checked through the manager.
}

/// Spec "Two phases" (m2-phases-energy-meter task 2.3), codec half: refused with field
/// "phases" and the allowed values 1 and 3. The "record unchanged" half is in tests/manager.rs.
#[test]
fn scenario_two_phases() {
    let refused = FieldError {
        field: "phases",
        bounds: Bounds::OneOf(&[1, 3]),
    };
    assert_eq!(config::validate_installer(32_000, 2), Err(refused));
    for phases in [0u8, 4, 255] {
        assert_eq!(config::validate_installer(32_000, phases), Err(refused));
    }
    assert_eq!(config::INSTALLER_PHASES, [1, 3]);
    for phases in [1u8, 3] {
        let i = config::validate_installer(32_000, phases).expect("allowed");
        assert_eq!(i.phases(), phases);
    }
}

#[test]
fn scenario_voltage_too_low() {
    assert_eq!(
        config::validate_nominal_voltage(50_000),
        Err(range("nominal_voltage_mv", 100_000, 260_000))
    );
    let input = SystemInput {
        nominal_voltage_mv: 50_000,
        ..sys_input()
    };
    assert_eq!(
        config::validate_system(&input).map(|_| ()),
        Err(range("nominal_voltage_mv", 100_000, 260_000))
    );
}

#[test]
fn boundaries_installer_and_voltage() {
    for (v, ok) in [
        (5_999, false),
        (6_000, true),
        (80_000, true),
        (80_001, false),
    ] {
        assert_eq!(config::validate_installer(v, 1).is_ok(), ok, "{v} mA");
    }
    for (v, ok) in [
        (99_999, false),
        (100_000, true),
        (260_000, true),
        (260_001, false),
    ] {
        assert_eq!(config::validate_nominal_voltage(v).is_ok(), ok, "{v} mV");
    }
}

#[test]
fn boundaries_user_limits_and_temporary_duration() {
    for (ma, ok) in [
        (5_999, false),
        (6_000, true),
        (80_000, true),
        (80_001, false),
    ] {
        assert_eq!(config::validate_user(&user(Mode::Normal, ma)).is_ok(), ok);
    }
    let base = 1_767_225_600u64;
    for (d, ok) in [(59, false), (60, true), (86_400, true), (86_401, false)] {
        let u = UserSettings {
            temporary: Some(TemporarySetting {
                limit_ma: 8_000,
                set_at_unix_s: base,
                until_unix_s: base + d,
            }),
            ..user(Mode::Normal, 16_000)
        };
        assert_eq!(config::validate_user(&u).is_ok(), ok, "{d} s");
    }
    // until before set_at, set_at before 2026, temporary limit out of range
    let mk = |limit_ma, set_at_unix_s, until_unix_s| UserSettings {
        temporary: Some(TemporarySetting {
            limit_ma,
            set_at_unix_s,
            until_unix_s,
        }),
        ..user(Mode::Normal, 16_000)
    };
    assert!(config::validate_user(&mk(8_000, base, base - 1)).is_err());
    assert!(config::validate_user(&mk(8_000, base - 1, base + 100)).is_err());
    assert!(config::validate_user(&mk(5_999, base, base + 100)).is_err());
    assert!(config::validate_user(&mk(80_001, base, base + 100)).is_err());
}

#[test]
fn boundaries_system_strings() {
    let ok = |f: &dyn Fn(&mut SystemInput<'static>)| {
        let mut i = SystemInput {
            nominal_voltage_mv: 230_000,
            hostname: "nova",
            wifi_ssid: "x",
            wifi_psk: "",
            sntp_server: "",
            extra_host_names: &[],
        };
        f(&mut i);
        config::validate_system(&i).map_err(|e| e.field)
    };
    let s32 = "s".repeat(32);
    let s33 = "s".repeat(33);
    // Leak for 'static: tiny test strings.
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let (s32, s33) = (leak(s32), leak(s33));
    assert!(ok(&|i| i.wifi_ssid = s32).is_ok());
    assert_eq!(ok(&|i| i.wifi_ssid = s33), Err("wifi_ssid"));
    assert!(ok(&|i| i.wifi_ssid = "").is_ok());
    for (n, good) in [(7, false), (8, true), (63, true), (64, false)] {
        let p = leak("p".repeat(n));
        assert_eq!(ok(&|i| i.wifi_psk = p).is_ok(), good, "psk {n}");
    }
    assert_eq!(ok(&|i| i.wifi_psk = "pässwörd1"), Err("wifi_psk"));
    assert_eq!(ok(&|i| i.hostname = "nova."), Err("hostname"));
    assert_eq!(ok(&|i| i.hostname = ""), Err("hostname"));
    assert_eq!(ok(&|i| i.hostname = "Nova"), Err("hostname"));
    assert_eq!(ok(&|i| i.hostname = "-nova"), Err("hostname"));
    assert_eq!(ok(&|i| i.hostname = "a.b"), Err("hostname"));
    // Reserved: the API's Host/Origin allow-list includes `<hostname>`.
    let localhost = config::validate_system(&SystemInput {
        hostname: "localhost",
        ..sys_input()
    });
    assert!(matches!(
        localhost,
        Err(FieldError {
            field: "hostname",
            bounds: Bounds::Format(_)
        })
    ));
    assert!(ok(&|i| i.hostname = "localhost2").is_ok());
    // SSID: no C0 control character (a NUL truncates it in the C ESP-IDF APIs), nor DEL.
    for bad in ["Home\0Net", "\0", "a\u{1f}", "\tTab", "line\n", "~!\u{7f}"] {
        let r = config::validate_system(&SystemInput {
            wifi_ssid: bad,
            ..sys_input()
        });
        assert!(
            matches!(
                r,
                Err(FieldError {
                    field: "wifi_ssid",
                    bounds: Bounds::Format(_)
                })
            ),
            "{bad:?}"
        );
    }
    for good in ["Caf\u{e9} \u{1F600}", " space "] {
        assert!(ok(&|i| i.wifi_ssid = good).is_ok(), "{good:?}");
    }
    assert!(ok(&|i| i.hostname = s32).is_ok());
    assert_eq!(ok(&|i| i.hostname = s33), Err("hostname"));
    for (h, good) in [
        ("pool.ntp.org", true),
        ("192.168.1.1", true),
        ("192.168.1", false),
        ("256.1.1.1", false),
        ("time.example.com.", false),
        ("-x.org", false),
        ("a..b", false),
    ] {
        assert_eq!(ok(&|i| i.sntp_server = h).is_ok(), good, "{h}");
    }
    let long = leak(format!("{}.org", "a".repeat(62)));
    assert_eq!(ok(&|i| i.sntp_server = long), Err("sntp_server"));
}

#[test]
fn out_of_range_values_in_a_valid_envelope_are_unreadable() {
    let inst = installer_bytes(100_000);
    assert!(matches!(
        decode(RecordKey::Installer, &inst),
        Err(DecodeError::Invalid(FieldError {
            field: "max_current_ma",
            ..
        }))
    ));
    let sys = stored(3, &system_payload(50_000, "nova", "", "", ""));
    assert!(matches!(
        decode(RecordKey::System, &sys),
        Err(DecodeError::Invalid(_))
    ));
    // Permanent limit below 6000 mA.
    assert!(matches!(
        decode(RecordKey::User, &user_bytes(false, 3_000, None)),
        Err(DecodeError::Invalid(_))
    ));
    let mut bad_pin = varint(2); // alg 2
    bad_pin.extend(varint(10_000));
    bad_pin.extend([0u8; 48]);
    assert!(matches!(
        decode(RecordKey::Credentials, &stored(4, &bad_pin)),
        Err(DecodeError::Invalid(_))
    ));
}

// ---- 2.3 secrets ----

const PSK: &str = "hunter2-hunter2";

fn system_with_psk() -> SystemConfig {
    config::validate_system(&SystemInput {
        wifi_psk: PSK,
        ..sys_input()
    })
    .unwrap()
}

#[test]
fn scenario_configuration_read() {
    let view = SystemView::from(&system_with_psk());
    assert!(view.wifi_psk_set);
    assert!(!format!("{view:?}").contains(PSK));
    let none = config::validate_system(&SystemInput {
        wifi_psk: "",
        ..sys_input()
    })
    .unwrap();
    assert!(!SystemView::from(&none).wifi_psk_set);
}

#[test]
fn scenario_debug_output() {
    let s = system_with_psk();
    let text = format!("{s:?}");
    assert!(text.contains("wifi_psk: <redacted>"), "{text}");
    assert_eq!(
        format!("{:?}", Secret::<8>::from_bytes(b"abc").unwrap()),
        "<redacted>"
    );
}

#[test]
fn formatted_config_types_never_contain_a_secret() {
    let sys = system_with_psk();
    let secret_pin = PinRecord {
        alg: 1,
        iterations: 10_000,
        salt: [0xA5; 16],
        hash: [0x5A; 32],
    };
    let creds = Credentials {
        installer_pin: secret_pin.clone(),
        open_pages: Pages::DEFAULT,
    };
    let secret = Secret::<63>::from_bytes(PSK.as_bytes()).unwrap();
    let rec_sys = Record::System(sys.clone());
    let rec_cred = Record::Credentials(creds.clone());
    let outputs = [
        format!("{sys:?}"),
        format!("{sys:#?}"),
        format!("{:?}", SystemView::from(&sys)),
        format!("{creds:?}"),
        format!("{secret_pin:?}"),
        format!("{secret:?}"),
        format!("{rec_sys:?}"),
        format!("{rec_cred:#?}"),
        format!(
            "{:?}",
            decode(RecordKey::System, &encode(&rec_sys).unwrap())
        ),
        format!(
            "{:?}",
            decode(RecordKey::Credentials, &encode(&rec_cred).unwrap())
        ),
    ];
    assert_no_secret(&outputs);
}

/// No PSK text or bytes (decimal or hex), no salt or hash bytes of `formatted_config_types…`.
fn assert_no_secret(outputs: &[String]) {
    let hash_dec = format!("{:?}", [0x5Au8; 32]);
    let psk_dec = format!("{:?}", PSK.as_bytes());
    let psk_hex: String = PSK.bytes().map(|b| format!("{b:02x}")).collect();
    for o in outputs {
        assert!(!o.contains(PSK), "{o}");
        assert!(!o.contains(&psk_dec[1..psk_dec.len() - 1]), "{o}");
        assert!(!o.contains(&psk_hex[..12]), "{o}");
        assert!(!o.to_lowercase().contains("a5a5"), "{o}");
        assert!(!o.to_lowercase().contains("5a5a"), "{o}");
        assert!(!o.contains(&hash_dec[1..8]), "{o}");
        assert!(!o.contains("90, 90"), "{o}");
        assert!(!o.contains("165, 165"), "{o}");
    }
}

/// m3-settings-by-subject: what was lost is an entry of the system record. Without one nothing was
/// lost, and nothing is written.
#[test]
fn the_lost_system_values_are_kept_with_the_record() {
    let golden = golden("system_80.bin");
    let intact = decode_system(&golden).unwrap();
    assert!(!intact.voltage_lost && !intact.extra_host_names_dropped);
    for (voltage_lost, extra_host_names_dropped, entries) in [
        (false, false, vec![]),
        (true, false, entry(1, &[1])),
        (false, true, entry(2, &[1])),
        (true, true, [entry(1, &[1]), entry(2, &[1])].concat()),
    ] {
        let system = SystemConfig {
            voltage_lost,
            extra_host_names_dropped,
            ..intact.clone()
        };
        let bytes = encode(&Record::System(system.clone())).unwrap();
        assert_eq!(bytes.as_slice(), with_entries(&golden, &entries));
        assert_eq!(decode_system(&bytes), Ok(system));
    }
    for value in [&[2][..], &[], &[1, 1]] {
        let bytes = with_entries(&golden, &entry(1, value));
        assert_eq!(decode_system(&bytes), Err(DecodeError::Payload));
    }
}

// ---- 2.5 extra host names ----

fn with_names<'a>(extra: &'a [&'a str]) -> SystemInput<'a> {
    SystemInput {
        extra_host_names: extra,
        ..sys_input()
    }
}

fn names_error() -> FieldError {
    FieldError {
        field: "extra_host_names",
        bounds: Bounds::Length { min: 1, max: 64 },
    }
}

#[test]
fn codec_extra_host_names_round_trip() {
    let list = [
        "nova.lan",
        "nova.fritz.box",
        "evse",
        "xn--borne-6ta.example.org",
    ];
    let sys = config::validate_system(&with_names(&list)).unwrap();
    assert_eq!(names(&sys), list);
    // Stored and restored unchanged (a restart is a decode of the stored bytes).
    let bytes = encode(&Record::System(sys.clone())).unwrap();
    assert_eq!(names(&decode_system(&bytes).unwrap()), list);
    assert_eq!(
        SystemView::from(&sys).extra_host_names,
        sys.extra_host_names
    );
    // Single-label names and duplicates are valid.
    assert!(config::validate_system(&with_names(&["evse", "evse"])).is_ok());
}

#[test]
fn scenario_invalid_extra_host_name() {
    let long = "a.".repeat(32) + "bc";
    assert_eq!(long.len(), 66);
    let long = &long[..65];
    for bad in [
        "Nova.lan",
        "nova.lan.",
        "192.168.1.20",
        "localhost",
        "dev.localhost",
        "localhost.localdomain",
        "localhost4",
        "localhost6",
        "ip6-localhost",
        "ip6-loopback",
        "a.ip6-loopback",
        "dev.localhost.localdomain",
        "local",
        "garage.local",
        "-nova.lan",
        "nova..lan",
        "",
        ".lan",
        "nova-.lan",
        "nova_x.lan",
        "n\u{f6}va.lan",
        "nova.123",
        "nova lan",
        long,
    ] {
        let r = config::validate_system(&with_names(&["ok.lan", bad])).map(|_| ());
        assert_eq!(r, Err(names_error()), "{bad:?}");
    }
    // Look-alikes of the reserved names are fine.
    for good in [
        "localhost2",
        "mylocal",
        "local.example.org",
        "a.localhosts",
        "localhost.example.org",
        "ip6-localhost2",
        "localdomain",
        "my.localhost4x",
    ] {
        assert!(
            config::validate_system(&with_names(&[good])).is_ok(),
            "{good}"
        );
    }
    // Length boundaries: 64 bytes pass, 65 do not; a label is at most 63.
    let n64 = format!("{}.{}", "a".repeat(30), "b".repeat(33));
    assert_eq!(n64.len(), 64);
    assert!(config::is_valid_host_name(&n64));
    assert!(!config::is_valid_host_name(&format!("{n64}c")));
    assert!(config::is_valid_host_name(&"a".repeat(63)));
    assert!(!config::is_valid_host_name(&"a".repeat(64)));
}

#[test]
fn scenario_too_many_extra_host_names() {
    let r = config::validate_system(&with_names(&["a.lan", "b.lan", "c.lan", "d.lan", "e.lan"]))
        .map(|_| ());
    assert!(matches!(
        r,
        Err(FieldError {
            field: "extra_host_names",
            ..
        })
    ));
}

#[test]
fn stored_lists_beyond_the_schema_do_not_decode() {
    let five = ["a.lan", "b.lan", "c.lan", "d.lan", "e.lan"];
    let bytes = stored(3, &system_payload_with(230_000, "nova", "", "", "", &five));
    assert_eq!(decode_system(&bytes).err(), Some(DecodeError::Payload));
    let long = "a".repeat(65);
    let bytes = stored(
        3,
        &system_payload_with(230_000, "nova", "", "", "", &[&long]),
    );
    assert_eq!(decode_system(&bytes).err(), Some(DecodeError::Payload));
}

#[test]
fn a_stored_list_breaking_the_rule_is_emptied_not_the_record() {
    let bytes = stored(
        3,
        &system_payload_with(230_000, "nova", "Net", "", "", &["nova.lan", "x.local"]),
    );
    let got = decode_system(&bytes).unwrap();
    assert!(got.extra_host_names_dropped);
    assert!(got.extra_host_names.is_empty());
    assert_eq!(got.wifi_ssid.as_str(), "Net");
    // A bad field elsewhere still makes it unreadable.
    let bytes = stored(
        3,
        &system_payload_with(50_000, "nova", "Net", "", "", &["x.local"]),
    );
    assert!(matches!(
        decode_system(&bytes),
        Err(DecodeError::Invalid(FieldError {
            field: "nominal_voltage_mv",
            ..
        }))
    ));
}

#[test]
fn fail_safe_has_no_extra_host_names() {
    assert!(SystemConfig::fail_safe([1, 2, 3])
        .extra_host_names
        .is_empty());
}

#[test]
fn worst_case_system_record_fits_in_the_limit() {
    let names = ["a", "b", "c", "d"].map(|c| format!("{}.{}", c.repeat(30), "z".repeat(33)));
    assert!(names.iter().all(|n| n.len() == 64));
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let (ssid, psk, host) = ("s".repeat(32), "p".repeat(63), "h".repeat(32));
    let sntp = format!("{}.{}", "x".repeat(30), "y".repeat(33));
    assert_eq!(sntp.len(), 64);
    let sys = config::validate_system(&SystemInput {
        nominal_voltage_mv: 260_000,
        hostname: &host,
        wifi_ssid: &ssid,
        wifi_psk: &psk,
        sntp_server: &sntp,
        extra_host_names: &refs,
    })
    .unwrap();
    // Every optional entry at its longest.
    let sys = SystemConfig {
        wake: WakeOptions {
            wake_vehicle: true,
            short_charge: true,
            manual_start: true,
        },
        display_text: DisplayText::Fr,
        display_off_at_rest: false,
        led: led(100, 100, 3_600),
        voltage_lost: true,
        extra_host_names_dropped: true,
        ..sys
    };
    let bytes = encode(&Record::System(sys)).unwrap();
    assert_eq!(MAX_RECORD_LEN, 560);
    assert!(bytes.len() <= MAX_RECORD_LEN, "{}", bytes.len());
    assert!(bytes.len() > 256, "the old bound would have refused it");
}

/// evolve-nvs-config I3, with the system record above and the MQTT one in `mqtt.rs`. The user record
/// is in mode Off: whatever is set beside it, the Off fits.
#[test]
fn scenario_off_always_fits_and_so_does_every_other_largest_record() {
    let schedule = ScheduleFields {
        enabled: true,
        slots: vec![(127, 1_438, 1_439); 6],
        sun_outside: true,
        goal_wh: Some(200_000),
        zone: Some(ZoneFields {
            name: "z".repeat(40),
            offset_min: -720,
            summer: Some((840, (11, 5, 7, 1_439), (12, 5, 7, 1_439))),
        }),
    };
    let user = UserRecord {
        settings: UserSettings {
            mode: Mode::Off,
            permanent_ma: 80_000,
            temporary: Some(TemporarySetting {
                limit_ma: 80_000,
                set_at_unix_s: u64::MAX - 86_400,
                until_unix_s: u64::MAX,
            }),
        },
        limit: Some(SessionLimit {
            value: LimitValue::EnergyWh(200_000),
            from: u32::MAX,
            reached: true,
        }),
        schedule: Schedule {
            random_start_min: 60,
            ..schedule.value().expect("fits")
        },
        start_given: true,
    };
    let user_with_a_car_limit = UserRecord {
        limit: Some(SessionLimit {
            value: LimitValue::RangeMi(1_000),
            from: 1,
            reached: true,
        }),
        ..user
    };
    let topics = ["a", "b", "c", "d"].map(|t| t.repeat(52));
    let vehicle = validate_vehicle(&VehicleInput {
        soc_topic: &topics[0],
        range_topic: &topics[1],
        range_unit: "mi",
        charge_time_left_topic: &topics[2],
        charge_limit_topic: &topics[3],
    })
    .expect("valid");
    let installer = decode_installer(&golden("installer_80.bin")).expect("the largest one");
    let ap_psk = Secret::from_bytes(&[b'p'; 63]).expect("fits");
    let credentials = Credentials {
        installer_pin: PinRecord {
            iterations: 100_000,
            ..pin()
        },
        open_pages: Pages::DEFAULT,
    };
    let energy = EnergyRecord {
        total_mwh: u64::MAX,
        session_mwh: u64::MAX,
        session_time_s: u32::MAX,
        session_open: true,
        importable: true,
        session_started_at_s: u32::MAX,
    };
    for (record, most) in [
        (Record::User(user), 167),
        (Record::User(user_with_a_car_limit), 166),
        (Record::Vehicle(vehicle), 219),
        (Record::Installer(installer), 30),
        (Record::Credentials(credentials), 60),
        (Record::Provisioning(Provisioning { ap_psk }), 70),
        (Record::Energy(energy), 41),
    ] {
        let bytes = encode(&record).expect("valid at every bound");
        let key = record.key();
        assert!(bytes.len() <= most, "{key:?}: {} B", bytes.len());
        assert!(most <= max_record_len(key));
        let back = decode(key, &bytes).expect("readable");
        assert_eq!(encode(&back).expect("still valid"), bytes, "{key:?}");
    }
}

#[test]
fn wifi_join_follows_the_stored_rules_and_refuses_an_empty_ssid() {
    use config::validate_wifi_join;
    assert_eq!(validate_wifi_join("home", "correct horse"), Ok(()));
    assert_eq!(validate_wifi_join("home", ""), Ok(()), "open network");
    assert_eq!(validate_wifi_join(&"s".repeat(32), "12345678"), Ok(()));
    let ssid = validate_wifi_join("", "correct horse").unwrap_err();
    assert_eq!(ssid.field, "wifi_ssid");
    assert_eq!(
        validate_wifi_join("a\u{1}b", "").unwrap_err().field,
        "wifi_ssid"
    );
    assert_eq!(
        validate_wifi_join("home", "short").unwrap_err().field,
        "wifi_psk"
    );
    assert_eq!(
        validate_wifi_join("home", "caf\u{e9}1234")
            .unwrap_err()
            .field,
        "wifi_psk"
    );
}
