mod common;

use common::*;
use config::{
    charger_config, decode, decode_credentials, decode_installer, decode_system, decode_user,
    encode, encode_version, validate_installer, Bounds, Credentials, DecodeError, FieldError,
    PinRecord, Record, RecordKey, Secret, SystemConfig, SystemInput, SystemView, MAX_RECORD_LEN,
};
use evse_core::charger::{Mode, TemporarySetting, UserSettings};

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

#[test]
fn scenario_released_version_decodes() {
    let bytes = golden("user_v1_off_12000.bin");
    assert_eq!(decode_user(&bytes), Ok(user(Mode::Off, 12_000)));

    let t = decode_user(&golden("user_v1_temporary.bin")).unwrap();
    assert_eq!(
        t,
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
    assert_eq!(
        decode_installer(&golden("installer_v1_32000.bin")).map(|i| i.max_current_ma()),
        Ok(32_000)
    );
    assert_eq!(
        decode_installer(&golden("installer_v2_32000_3.bin")).map(|i| (
            i.max_current_ma(),
            i.phases(),
            i.phases_defaulted()
        )),
        Ok((32_000, 3, false))
    );
    let s = decode_system(&golden("system_v1.bin")).expect("system golden readable");
    assert_eq!(s.nominal_voltage_mv, 230_000);
    assert_eq!(s.hostname.as_str(), "nova-a1b2c3");
    assert_eq!(s.wifi_ssid.as_str(), "HomeNet");
    assert_eq!(s.wifi_psk.expose(), b"correct horse");
    assert_eq!(s.sntp_server.as_str(), "pool.ntp.org");
    assert_eq!(names(&s), ["nova.lan", "nova.fritz.box"]);
    let c = decode_credentials(&golden("credentials_v1.bin")).expect("credentials golden");
    assert_eq!(pin_fields(&c.installer_pin), pin_fields(&pin()));
}

#[test]
fn golden_records_are_the_current_encoding() {
    // The current encoder must keep producing the released v1 bytes.
    let cases: [(&str, RecordKey); 6] = [
        ("user_v1_off_12000.bin", RecordKey::User),
        ("user_v1_temporary.bin", RecordKey::User),
        ("installer_v3_largest.bin", RecordKey::Installer),
        ("installer_v4_largest.bin", RecordKey::Installer),
        ("system_v1.bin", RecordKey::System),
        ("credentials_v1.bin", RecordKey::Credentials),
    ];
    for (name, key) in cases {
        let bytes = golden(name);
        let rec = decode(key, &bytes).unwrap();
        assert_eq!(encode(&rec).unwrap().as_slice(), &bytes[..], "{name}");
    }
}

/// Spec "Record from before the phase count" (m2-phases-energy-meter D9): the golden v1
/// record reads as 32000 mA single-phase, defaulted, and this image still writes those bytes
/// in v1 (before the image mark).
#[test]
fn scenario_record_from_before_the_phase_count() {
    let v1 = golden("installer_v1_32000.bin");
    let i = decode_installer(&v1).expect("v1 readable");
    assert_eq!((i.max_current_ma(), i.phases()), (32_000, 1));
    assert!(i.phases_defaulted());
    let rec = Record::Installer(i);
    assert_eq!(encode_version(&rec, 1).unwrap().as_slice(), &v1[..]);
    // Only v1 keeps the mark: a later format holds a chosen count.
    assert!(encode_version(&rec, 2).is_err() && encode(&rec).is_err());
    let chosen = Record::Installer(validate_installer(32_000, 1).unwrap());
    let v2 = encode_version(&chosen, 2).unwrap();
    assert_eq!(v2.as_slice(), &installer_v2_bytes(32_000, 1)[..]);
    let back = decode_installer(&v2).unwrap();
    assert_eq!((back.phases(), back.phases_defaulted()), (1, false));
}

/// Only a single-phase record has a v1 encoding; a v2 record holds 1 or 3. Shedding settings need
/// v3 (`tests/shedding.rs`).
#[test]
fn installer_versions_and_phase_counts() {
    let three = Record::Installer(validate_installer(32_000, 3).unwrap());
    assert!(
        encode_version(&three, 1).is_err(),
        "v1 cannot hold 3 phases"
    );
    assert!(
        encode_version(&three, 4).is_err(),
        "no solar settings: no v4"
    );
    assert_eq!(
        encode_version(&three, 2).unwrap().as_slice(),
        &golden("installer_v2_32000_3.bin")[..]
    );
    for phases in [0u8, 2, 4, 255] {
        assert!(
            matches!(
                decode_installer(&installer_v2_bytes(32_000, phases)),
                Err(DecodeError::Invalid(FieldError {
                    field: "phases",
                    ..
                }))
            ),
            "{phases} phases"
        );
    }
    assert_eq!(
        decode_installer(&installer_v2_bytes(32_000, 3)).map(|i| i.phases()),
        Ok(3)
    );
    // The stored phase count reaches the charger at boot; 1 without a record.
    let s = SystemConfig::fail_safe([1, 2, 3]);
    let i = decode_installer(&golden("installer_v2_32000_3.bin")).unwrap();
    assert_eq!(charger_config(Some(&i), &s).installer_phases, 3);
    assert_eq!(charger_config(None, &s).installer_phases, 1);
}

/// Codec half of spec "Corrupted byte"; the warning is checked through the manager.
#[test]
fn codec_corrupted_byte() {
    let good = golden("installer_v1_32000.bin");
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
    let version = config::current_version(RecordKey::User) + 1;
    let newer = envelope(RecordKey::User as u8, version, &payload);
    assert_eq!(
        decode_user(&newer).err(),
        Some(DecodeError::NewerVersion(version))
    );
    assert_eq!(
        decode_user(&envelope(1, 0, &payload)).err(),
        Some(DecodeError::UnknownVersion(0))
    );
}

#[test]
fn record_under_the_wrong_key_is_unreadable() {
    let bytes = golden("installer_v1_32000.bin");
    assert_eq!(decode_user(&bytes).err(), Some(DecodeError::WrongKey));
}

#[test]
fn trailing_payload_bytes_are_unreadable() {
    let mut p = varint(32_000);
    p.push(0);
    assert_eq!(
        decode_installer(&envelope(2, 1, &p)).err(),
        Some(DecodeError::Payload)
    );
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
        }))
        .unwrap(),
    ) else {
        panic!("credentials round trip")
    };
    assert_eq!(pin_fields(&c.installer_pin), pin_fields(&pin()));
}

/// Codec half of spec "Stored limit above the installer maximum": the record stays
/// readable. The clamp is asserted through the manager and a `Charger` (tests/charger.rs).
#[test]
fn codec_user_limit_above_the_installer_maximum_stays_readable() {
    let mut p = varint(0); // Normal
    p.extend(varint(40_000));
    p.push(0); // no temporary
    assert_eq!(
        decode_user(&envelope(1, 1, &p)),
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
        assert_eq!((i.phases(), i.phases_defaulted()), (phases, false));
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
    let inst = envelope(2, 1, &varint(100_000));
    assert!(matches!(
        decode(RecordKey::Installer, &inst),
        Err(DecodeError::Invalid(FieldError {
            field: "max_current_ma",
            ..
        }))
    ));
    let sys = envelope(3, 1, &system_payload(50_000, "nova", "", "", ""));
    assert!(matches!(
        decode(RecordKey::System, &sys),
        Err(DecodeError::Invalid(_))
    ));
    let mut p = varint(0);
    p.extend(varint(3_000)); // permanent below 6000
    p.push(0);
    assert!(matches!(
        decode(RecordKey::User, &envelope(1, 1, &p)),
        Err(DecodeError::Invalid(_))
    ));
    let mut bad_pin = varint(2); // alg 2
    bad_pin.extend(varint(10_000));
    bad_pin.extend([0u8; 48]);
    assert!(matches!(
        decode(RecordKey::Credentials, &envelope(4, 1, &bad_pin)),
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
fn stored_lists_beyond_the_dto_do_not_decode() {
    let five = ["a.lan", "b.lan", "c.lan", "d.lan", "e.lan"];
    let bytes = envelope(
        3,
        1,
        &system_payload_with(230_000, "nova", "", "", "", &five),
    );
    assert_eq!(decode_system(&bytes).err(), Some(DecodeError::Payload));
    let long = "a".repeat(65);
    let bytes = envelope(
        3,
        1,
        &system_payload_with(230_000, "nova", "", "", "", &[&long]),
    );
    assert_eq!(decode_system(&bytes).err(), Some(DecodeError::Payload));
}

#[test]
fn a_stored_list_breaking_the_rule_is_emptied_not_the_record() {
    let bytes = envelope(
        3,
        1,
        &system_payload_with(230_000, "nova", "Net", "", "", &["nova.lan", "x.local"]),
    );
    let got = config::decode_system_report(&bytes).unwrap();
    assert!(got.extra_host_names_dropped);
    assert!(got.config.extra_host_names.is_empty());
    assert_eq!(got.config.wifi_ssid.as_str(), "Net");
    // A bad field elsewhere still makes it unreadable.
    let bytes = envelope(
        3,
        1,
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
    let bytes = encode(&Record::System(sys)).unwrap();
    assert_eq!(MAX_RECORD_LEN, 560);
    assert!(bytes.len() <= MAX_RECORD_LEN, "{}", bytes.len());
    assert!(bytes.len() > 256, "the old bound would have refused it");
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
