//! The MQTT record (change `m2-mqtt-client`, tasks 2.2 to 2.5, design D7): the codec, the
//! validation rules, the job in the `ConfigManager` and the factory reset. Stored bytes are
//! compared with the independent builders of `common`. L1.
mod common;

use std::collections::BTreeMap;

use common::*;
use config::{
    decode, decode_mqtt, encode, validate_mqtt, validate_mqtt_measurements, Bounds, Completion,
    ConfigManager, DecodeError, FieldError, MqttInput, MqttMeasurements, MqttMeasurementsInput,
    MqttProtocol, MqttSettings, MqttTopic, Op, Record, RecordKey, RecordStatus, StageError, Step,
    MAX_RECORD_LEN, MQTT_TOPIC_MAX_LEN, RESET_ORDER,
};
use evse_core::charger::{Mode, UserSettings};
use evse_core::measurement::Quantity;
use proptest::prelude::*;

const DEVICE_ID: [u8; 3] = [1, 2, 3];
const PASSWORD: &str = "s3cret-pass";

type Flash = BTreeMap<u8, Vec<u8>>;

fn input_of<'a>(f: &MqttFields<'a>) -> MqttInput<'a> {
    MqttInput {
        enabled: f.enabled,
        host: f.host,
        port: u32::from(f.port),
        protocol: if f.protocol == 0 { "5" } else { "3.1.1" },
        client_id: f.client_id,
        user: f.user,
        password: f.password,
        base_topic: f.base_topic,
        home_assistant: false,
        accept_commands: false,
        measurements: MqttMeasurementsInput {
            grid_power_topic: f.topics[0],
            grid_current_l1_topic: f.topics[1],
            grid_current_l2_topic: f.topics[2],
            grid_current_l3_topic: f.topics[3],
            grid_voltage_topic: f.topics[4],
            use_retained: f.use_retained,
            grid_power_limit_topic: f.limit_topic,
            ..MqttMeasurementsInput::default()
        },
    }
}

fn base() -> MqttInput<'static> {
    input_of(&MqttFields::BASIC)
}

fn basic() -> MqttSettings {
    validate_mqtt(&base(), DEVICE_ID).expect("the basic settings are valid")
}

fn host_settings(host: &str) -> MqttSettings {
    validate_mqtt(&MqttInput { host, ..base() }, DEVICE_ID).expect("valid")
}

/// The field a refusal names.
fn refused(i: MqttInput<'_>) -> FieldError {
    validate_mqtt(&i, DEVICE_ID).expect_err("the settings are refused")
}

fn largest_fields() -> MqttFields<'static> {
    MqttFields {
        enabled: true,
        host: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        port: 65_535,
        protocol: 1,
        client_id: "ccccccccccccccccccccccc",
        user: "uuuuuuuuuuuuuuuuuuuuuuuuuuuuuuuu",
        password: "pppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppp",
        base_topic: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        topics: [
            "m0/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "m1/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "m2/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "m3/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            "m4/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        ],
        use_retained: true,
        limit_topic: "m5/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
    }
}

// ---- 2.2 the record ----

#[test]
fn the_largest_six_topic_record_is_554_bytes() {
    let f = largest_fields();
    assert!(f.topics.iter().all(|t| t.len() == MQTT_TOPIC_MAX_LEN));
    assert_eq!(f.limit_topic.len(), MQTT_TOPIC_MAX_LEN);
    let settings = validate_mqtt(&input_of(&f), DEVICE_ID).expect("valid at every bound");
    assert!(settings.measurements.use_retained);
    let bytes = encode(&Record::Mqtt(settings.clone())).expect("fits");
    assert_eq!(bytes.len(), 554);
    assert!(bytes.len() <= MAX_RECORD_LEN);
    assert_eq!(bytes.as_slice(), mqtt_stored_bytes(&f));
    // The v3 golden of the images before the solar topics still reads.
    let v3 = golden("mqtt_v3_largest.bin");
    assert_eq!(v3, mqtt_bytes(&f));
    assert_eq!(decode_mqtt(&v3), Ok(settings));
}

/// The v2 record of the images before the dynamic power limit (a fixture: the encoder no longer
/// writes it) still reads, with no topic for it.
#[test]
fn the_v2_golden_reads_with_no_limit_topic() {
    let f = MqttFields {
        limit_topic: "",
        ..largest_fields()
    };
    let v2 = golden("mqtt_v2_largest.bin");
    assert_eq!(v2.len(), 497);
    assert_eq!(v2, mqtt_v2_bytes(&f));
    assert_eq!(
        decode_mqtt(&v2),
        Ok(validate_mqtt(&input_of(&f), DEVICE_ID).expect("valid"))
    );
    // v2 is a strict prefix of v3: the same payload without the topic.
    let v3 = golden("mqtt_v3_largest.bin");
    assert_eq!(v2[2..v2.len() - 4], v3[2..v3.len() - 4 - 53]);
}

/// The record b6b6e61 stored (kept as a fixture: the encoder no longer writes it): it still
/// reads, with the option off.
#[test]
fn the_v1_golden_reads_with_the_option_off() {
    let f = MqttFields {
        use_retained: false,
        limit_topic: "",
        ..largest_fields()
    };
    let v1 = golden("mqtt_v1_largest.bin");
    assert_eq!(v1.len(), 496);
    assert_eq!(v1, mqtt_v1_bytes(&f));
    let settings = decode_mqtt(&v1).expect("v1 reads");
    assert!(!settings.measurements.use_retained);
    assert_eq!(
        settings,
        validate_mqtt(&input_of(&f), DEVICE_ID).expect("valid")
    );
    // v1 is a strict prefix of v2: the same payload without the last byte.
    let v2 = golden("mqtt_v2_largest.bin");
    assert_eq!(v1[2..v1.len() - 4], v2[2..v2.len() - 5]);
}

#[test]
fn a_basic_record_encodes_to_the_independent_builder_bytes() {
    let bytes = encode(&Record::Mqtt(basic())).expect("valid");
    assert_eq!(bytes.as_slice(), mqtt_stored_bytes(&MqttFields::BASIC));
    let back = decode(RecordKey::Mqtt, &bytes).expect("decodes");
    assert!(matches!(back, Record::Mqtt(m) if m == basic()));
}

#[test]
fn a_damaged_copy_never_decodes() {
    for name in [
        "mqtt_v1_largest.bin",
        "mqtt_v2_largest.bin",
        "mqtt_v3_largest.bin",
        "mqtt_v4_largest.bin",
        "mqtt_v5_largest.bin",
    ] {
        let good = golden(name);
        for at in 0..good.len() {
            for bit in 0..8u8 {
                let mut bad = good.clone();
                bad[at] ^= 1 << bit;
                assert!(decode_mqtt(&bad).is_err(), "{name} byte {at} bit {bit}");
            }
        }
        for len in 0..good.len() {
            assert!(decode_mqtt(&good[..len]).is_err(), "{name} cut at {len}");
        }
    }
}

#[test]
fn versions_and_layouts_outside_v1_to_v5_are_unreadable() {
    let v1 = mqtt_v1_bytes(&MqttFields::BASIC);
    let p1 = &v1[2..v1.len() - 4];
    let on = MqttFields {
        use_retained: true,
        ..MqttFields::BASIC
    };
    let v2 = mqtt_v2_bytes(&on);
    let p2 = &v2[2..v2.len() - 4];
    assert_eq!(
        decode_mqtt(&v2).map(|m| m.measurements.use_retained),
        Ok(true)
    );
    let with_topic = MqttFields {
        limit_topic: "meter/limit",
        ..on
    };
    let v3 = mqtt_bytes(&with_topic);
    let p3 = &v3[2..v3.len() - 4];
    // scenario_record_from_a_newer_firmware: a v6 envelope.
    assert_eq!(
        decode_mqtt(&envelope(7, 6, p3)),
        Err(DecodeError::NewerVersion(6))
    );
    // v5 without an option byte, with one more byte, with an option byte of 2 or 255, and v4
    // with the two of them.
    let v5 = mqtt_v5_bytes(&with_topic, "a", "b", [true, false]);
    let p5 = &v5[2..v5.len() - 4];
    let mut bads = vec![p5[..p5.len() - 1].to_vec(), [p5, &[0]].concat()];
    for (at, bad) in [(p5.len() - 2, 2), (p5.len() - 1, 255)] {
        let mut p = p5.to_vec();
        p[at] = bad;
        bads.push(p);
    }
    for bad in &bads {
        assert_eq!(decode_mqtt(&envelope(7, 5, bad)), Err(DecodeError::Payload));
    }
    assert_eq!(decode_mqtt(&envelope(7, 4, p5)), Err(DecodeError::Payload));
    // v4 with no solar topic bytes, with one of them, with one more byte, and v3 with them.
    let v4 = mqtt_v4_bytes(&with_topic, "a", "b");
    let p4 = &v4[2..v4.len() - 4];
    for bad in [p3, &p4[..p4.len() - 2], &[p4, &[0]].concat()] {
        assert_eq!(decode_mqtt(&envelope(7, 4, bad)), Err(DecodeError::Payload));
    }
    assert_eq!(decode_mqtt(&envelope(7, 3, p4)), Err(DecodeError::Payload));
    // v3 without its topic, with a cut topic, with one more byte, and v2 with a topic.
    for bad in [p2, &p3[..p3.len() - 1], &[p3, &[0]].concat()] {
        assert_eq!(decode_mqtt(&envelope(7, 3, bad)), Err(DecodeError::Payload));
    }
    assert_eq!(decode_mqtt(&envelope(7, 2, p3)), Err(DecodeError::Payload));
    assert_eq!(
        decode_mqtt(&envelope(7, 0, p1)),
        Err(DecodeError::UnknownVersion(0))
    );
    assert_eq!(decode_mqtt(&envelope(6, 2, p2)), Err(DecodeError::WrongKey));
    // v1 with one more byte, v2 without its last byte, v2 with one more byte: layout errors.
    assert_eq!(
        decode_mqtt(&envelope(7, 1, &[p1, &[0]].concat())),
        Err(DecodeError::Payload)
    );
    assert_eq!(decode_mqtt(&envelope(7, 2, p1)), Err(DecodeError::Payload));
    assert_eq!(
        decode_mqtt(&envelope(7, 2, &[p2, &[0]].concat())),
        Err(DecodeError::Payload)
    );
    // A bool byte of 2 (postcard: DeserializeBadBool) and 255.
    for bad in [2u8, 255] {
        let mut p = p2.to_vec();
        *p.last_mut().expect("not empty") = bad;
        assert_eq!(decode_mqtt(&envelope(7, 2, &p)), Err(DecodeError::Payload));
        p.push(0);
        assert_eq!(decode_mqtt(&envelope(7, 3, &p)), Err(DecodeError::Payload));
    }
    // A protocol that is neither MQTT 5 nor 3.1.1.
    let unknown = MqttFields {
        protocol: 2,
        ..MqttFields::BASIC
    };
    assert_eq!(
        decode_mqtt(&mqtt_bytes(&unknown)),
        Err(DecodeError::Payload)
    );
    assert_eq!(
        decode_mqtt(&mqtt_v1_bytes(&unknown)),
        Err(DecodeError::Payload)
    );
}

#[test]
fn a_stored_value_that_breaks_a_rule_is_unreadable() {
    let wildcard = MqttFields {
        topics: ["a/+", "", "", "", ""],
        ..MqttFields::BASIC
    };
    let no_user = MqttFields {
        user: "",
        ..MqttFields::BASIC
    };
    let port0 = MqttFields {
        port: 0,
        ..MqttFields::BASIC
    };
    let no_id = MqttFields {
        client_id: "",
        ..MqttFields::BASIC
    };
    let too_long = MqttFields {
        topics: [&"t".repeat(53), "", "", "", ""],
        ..MqttFields::BASIC
    };
    let t53 = "t".repeat(53);
    let limit_wildcard = MqttFields {
        limit_topic: "a/#",
        ..MqttFields::BASIC
    };
    let limit_too_long = MqttFields {
        limit_topic: &t53,
        ..MqttFields::BASIC
    };
    for (name, f) in [
        ("wildcard", wildcard),
        ("password without user", no_user),
        ("port 0", port0),
        ("empty client id", no_id),
        ("53-byte topic", too_long),
        ("wildcard in the limit topic", limit_wildcard),
        ("53-byte limit topic", limit_too_long),
    ] {
        assert!(decode_mqtt(&mqtt_bytes(&f)).is_err(), "{name}");
    }
}

#[test]
fn the_password_never_shows_in_debug_output() {
    let m = basic();
    let shown = format!("{m:?} {:?}", Record::Mqtt(m.clone()));
    assert!(shown.contains("<redacted>"), "{shown}");
    assert!(!shown.contains(PASSWORD), "{shown}");
    let manager = load(&Flash::from([(7, mqtt_bytes(&MqttFields::BASIC))]));
    assert!(!format!("{manager:?}").contains(PASSWORD));
    assert!(m.password_set());
}

#[test]
fn an_unreadable_mqtt_record_does_not_gate_the_image_mark() {
    assert!(!RecordKey::Mqtt.gates_image_mark());
    assert!(!RecordKey::Energy.gates_image_mark());
    for key in [
        RecordKey::User,
        RecordKey::Installer,
        RecordKey::System,
        RecordKey::Credentials,
        RecordKey::Provisioning,
    ] {
        assert!(key.gates_image_mark(), "{key:?}");
    }
}

proptest! {
    /// Total: any payload under a valid envelope decodes or is refused; a decoded record
    /// satisfies the rules and re-encodes to the same bytes.
    #[test]
    fn arbitrary_payloads_never_panic(
        payload in prop::collection::vec(any::<u8>(), 0..=MAX_RECORD_LEN),
        version in 1u8..=5,
    ) {
        if let Ok(m) = decode_mqtt(&envelope(7, version, &payload)) {
            let again = encode(&Record::Mqtt(m.clone())).expect("a decoded record re-encodes");
            prop_assert_eq!(decode_mqtt(&again), Ok(m));
        }
    }

    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..=600)) {
        let _ = decode_mqtt(&bytes);
    }

    /// What validation accepts of six topics always encodes in at most 554 bytes and reads back.
    #[test]
    fn accepted_settings_round_trip(
        host in "[a-z0-9.-]{0,70}",
        topic in "[a-z0-9/+#$]{0,60}",
        user in "[a-z]{0,35}",
        password in "[ -~]{0,70}",
        port in prop_oneof![0u32..=2, 65_534u32..=65_537],
        use_retained in any::<bool>(),
        limit_topic in "[a-z0-9/+#$]{0,60}",
        options in any::<[bool; 2]>(),
    ) {
        let i = MqttInput { host: &host, port, user: &user, password: &password, measurements: MqttMeasurementsInput { grid_power_topic: &topic, use_retained, grid_power_limit_topic: &limit_topic, ..base().measurements }, home_assistant: options[0], accept_commands: options[1], ..base() };
        if let Ok(m) = validate_mqtt(&i, DEVICE_ID) {
            let bytes = encode(&Record::Mqtt(m.clone())).expect("fits");
            prop_assert!(bytes.len() <= 554);
            prop_assert_eq!(decode_mqtt(&bytes), Ok(m));
        }
    }
}

// ---- 2.3 validation ----

#[test]
fn the_basic_settings_are_valid_in_both_protocols() {
    assert_eq!(basic().protocol, MqttProtocol::V5);
    let v3 = validate_mqtt(
        &MqttInput {
            protocol: "3.1.1",
            ..base()
        },
        DEVICE_ID,
    )
    .expect("valid");
    assert_eq!(v3.protocol, MqttProtocol::V3_1_1);
    assert_eq!(v3.protocol.as_str(), "3.1.1");
}

#[test]
fn an_unknown_protocol_is_refused_naming_it() {
    for p in ["", "4", "5.0", "3.1", "v5", "3.1.1 "] {
        assert_eq!(
            refused(MqttInput {
                protocol: p,
                ..base()
            })
            .field,
            "protocol",
            "{p:?}"
        );
    }
}

#[test]
fn the_host_is_required_when_enabled_and_must_be_a_name_or_ipv4() {
    let e = refused(MqttInput { host: "", ..base() });
    assert_eq!(
        (e.field, e.bounds),
        ("host", Bounds::Length { min: 1, max: 64 })
    );
    let disabled = MqttInput {
        enabled: false,
        host: "",
        ..base()
    };
    assert!(validate_mqtt(&disabled, DEVICE_ID).is_ok());
    for ok in ["192.168.1.2", "mqtt", "broker.example.org", &"a".repeat(30)] {
        assert!(
            validate_mqtt(&MqttInput { host: ok, ..base() }, DEVICE_ID).is_ok(),
            "{ok}"
        );
    }
    let long = format!("{}.{}", "a".repeat(30), "b".repeat(34));
    assert_eq!(long.len(), 65);
    for bad in [
        long.as_str(),
        "bad host",
        "1.2.3",
        "256.1.1.1",
        "a..b",
        "host.",
        "-a",
        "a_b",
        "broker.local",
        "BROKER.LOCAL",
        "local",
    ] {
        assert_eq!(
            refused(MqttInput {
                host: bad,
                ..base()
            })
            .field,
            "host",
            "{bad}"
        );
    }
}

#[test]
fn the_port_is_1_to_65535() {
    for bad in [0, 65_536, u32::MAX] {
        let e = refused(MqttInput {
            port: bad,
            ..base()
        });
        assert_eq!(
            (e.field, e.bounds),
            (
                "port",
                Bounds::Range {
                    min: 1,
                    max: 65_535
                }
            )
        );
    }
    for ok in [1, 1883, 65_535] {
        let m = validate_mqtt(&MqttInput { port: ok, ..base() }, DEVICE_ID).expect("valid");
        assert_eq!(u32::from(m.port), ok);
    }
}

#[test]
fn the_client_id_is_1_to_23_safe_characters_or_the_default() {
    let default = validate_mqtt(
        &MqttInput {
            client_id: "",
            ..base()
        },
        DEVICE_ID,
    )
    .expect("valid");
    assert_eq!(default.client_id.as_str(), "nova-010203");
    let id23 = "a1_-".repeat(5) + "abc";
    assert_eq!(id23.len(), 23);
    assert!(validate_mqtt(
        &MqttInput {
            client_id: &id23,
            ..base()
        },
        DEVICE_ID
    )
    .is_ok());
    for bad in [&format!("{id23}x"), "a b", "é", "a/b", "a+b"] {
        assert_eq!(
            refused(MqttInput {
                client_id: bad,
                ..base()
            })
            .field,
            "client_id",
            "{bad}"
        );
    }
}

#[test]
fn the_user_is_at_most_32_bytes() {
    assert!(validate_mqtt(
        &MqttInput {
            user: &"u".repeat(32),
            ..base()
        },
        DEVICE_ID
    )
    .is_ok());
    assert_eq!(
        refused(MqttInput {
            user: &"u".repeat(33),
            ..base()
        })
        .field,
        "user"
    );
    assert_eq!(
        refused(MqttInput {
            user: "a\0b",
            ..base()
        })
        .field,
        "user"
    );
}

#[test]
fn the_password_is_at_most_64_bytes() {
    assert!(validate_mqtt(
        &MqttInput {
            password: &"p".repeat(64),
            ..base()
        },
        DEVICE_ID
    )
    .is_ok());
    let e = refused(MqttInput {
        password: &"p".repeat(65),
        ..base()
    });
    assert_eq!(e.field, "password");
    assert_eq!(
        refused(MqttInput {
            password: "a\0b",
            ..base()
        })
        .field,
        "password"
    );
}

#[test]
fn scenario_password_without_user() {
    let e = refused(MqttInput {
        user: "",
        password: "x",
        ..base()
    });
    assert_eq!(e.field, "password");
    let no_auth = MqttInput {
        user: "",
        password: "",
        ..base()
    };
    assert!(validate_mqtt(&no_auth, DEVICE_ID).is_ok());
}

#[test]
fn the_base_topic_is_1_to_32_bytes() {
    assert_eq!(
        refused(MqttInput {
            base_topic: "",
            ..base()
        })
        .field,
        "base_topic"
    );
    assert_eq!(
        refused(MqttInput {
            base_topic: &"b".repeat(33),
            ..base()
        })
        .field,
        "base_topic"
    );
    assert!(validate_mqtt(
        &MqttInput {
            base_topic: &"b".repeat(32),
            ..base()
        },
        DEVICE_ID
    )
    .is_ok());
    assert_eq!(
        refused(MqttInput {
            base_topic: "nova/#",
            ..base()
        })
        .field,
        "base_topic"
    );
}

#[test]
fn a_measurement_topic_is_at_most_52_bytes_and_empty_means_not_subscribed() {
    let t52 = "t".repeat(52);
    let t53 = "t".repeat(53);
    assert!(validate_mqtt(
        &MqttInput {
            measurements: MqttMeasurementsInput {
                grid_voltage_topic: &t52,
                ..base().measurements
            },
            ..base()
        },
        DEVICE_ID
    )
    .is_ok());
    let e = refused(MqttInput {
        measurements: MqttMeasurementsInput {
            grid_voltage_topic: &t53,
            ..base().measurements
        },
        ..base()
    });
    assert_eq!(
        (e.field, e.bounds),
        ("grid_voltage_topic", Bounds::Length { min: 0, max: 52 })
    );
    let none = MqttInput {
        measurements: MqttMeasurementsInput {
            grid_power_topic: "",
            grid_current_l1_topic: "",
            grid_current_l2_topic: "",
            grid_current_l3_topic: "",
            grid_voltage_topic: "",
            ..base().measurements
        },
        ..base()
    };
    assert!(validate_mqtt(&none, DEVICE_ID).is_ok());
    let e = refused(MqttInput {
        measurements: MqttMeasurementsInput {
            grid_power_limit_topic: &t53,
            ..base().measurements
        },
        ..base()
    });
    assert_eq!(
        (e.field, e.bounds),
        ("grid_power_limit_topic", Bounds::Length { min: 0, max: 52 })
    );
}

#[test]
fn scenario_wildcard_topic() {
    let e = refused(MqttInput {
        measurements: MqttMeasurementsInput {
            grid_current_l1_topic: "zigbee2mqtt/+/rms_current",
            ..base().measurements
        },
        ..base()
    });
    assert_eq!(e.field, "grid_current_l1_topic");
    for bad in ["a/#", "a/b+", "$SYS/broker", "/a", "a/", "a\0b"] {
        assert_eq!(
            refused(MqttInput {
                measurements: MqttMeasurementsInput {
                    grid_power_topic: bad,
                    ..base().measurements
                },
                ..base()
            })
            .field,
            "grid_power_topic",
            "{bad:?}"
        );
    }
}

#[test]
fn scenario_same_topic_twice() {
    let e = refused(MqttInput {
        measurements: MqttMeasurementsInput {
            grid_current_l1_topic: "meter/a",
            grid_current_l2_topic: "meter/a",
            ..base().measurements
        },
        ..base()
    });
    assert_eq!(e.field, "grid_current_l2_topic");
    let limit = refused(MqttInput {
        measurements: MqttMeasurementsInput {
            grid_power_limit_topic: "nova/meter/grid_power",
            ..base().measurements
        },
        ..base()
    });
    assert_eq!(limit.field, "grid_power_limit_topic");
}

#[test]
fn a_measurement_topic_is_not_under_the_base_topic() {
    let under = MqttInput {
        measurements: MqttMeasurementsInput {
            grid_power_topic: "nova/010203/status",
            ..base().measurements
        },
        ..base()
    };
    assert_eq!(refused(under).field, "grid_power_topic");
    // Only `<base>/...` is reserved: a sibling that shares the prefix is not under it.
    let sibling = MqttInput {
        measurements: MqttMeasurementsInput {
            grid_power_topic: "nova/0102034/x",
            ..base().measurements
        },
        ..base()
    };
    assert!(validate_mqtt(&sibling, DEVICE_ID).is_ok());
}

// ---- 2.2 and 2.4 in the manager ----

fn load(flash: &Flash) -> ConfigManager {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .map(|(k, b)| (RecordKey::from_u8(*k).expect("known key"), b.as_slice()))
        .collect();
    ConfigManager::load(&keys, DEVICE_ID)
}

/// A commissioned, claimed unit, user Normal at 16000 mA.
fn unit_flash() -> Flash {
    Flash::from([
        (1, user_bytes(false, 16_000, None)),
        (2, installer_bytes(32_000)),
        (4, credentials_bytes(1, 2)),
    ])
}

fn with_mqtt() -> Flash {
    let mut f = unit_flash();
    f.insert(7, mqtt_bytes(&MqttFields::BASIC));
    f
}

/// The writer of the `config` task: performs each step on a `BTreeMap` flash.
struct Rig {
    flash: Flash,
    m: ConfigManager,
    now: u64,
    failing: bool,
    completions: Vec<Completion>,
    ops: Vec<(RecordKey, bool)>,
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

    fn complete(&mut self, op: &Op) {
        let key = op.key();
        let ok = !(self.failing && key == RecordKey::Mqtt);
        if ok {
            match op {
                Op::Write { bytes, .. } => self.flash.insert(key as u8, bytes.to_vec()),
                Op::Erase { .. } => self.flash.remove(&(key as u8)),
            };
        }
        self.ops.push((key, matches!(op, Op::Erase { .. })));
        self.completions.extend(self.m.done(self.now, key, ok));
    }
}

#[test]
fn scenario_fresh_unit() {
    let m = load(&unit_flash());
    assert_eq!(m.boot_status(RecordKey::Mqtt), RecordStatus::Absent);
    let s = m.mqtt();
    assert!(!s.enabled);
    assert_eq!(s.port, 1883);
    assert_eq!(s.protocol, MqttProtocol::V5);
    assert_eq!(s.client_id.as_str(), "nova-010203");
    assert_eq!(s.base_topic.as_str(), "nova/010203");
    assert!(!s.password_set());
    assert!(s.topics().iter().all(|(_, t)| t.is_empty()));
    assert!(!m.warnings().mqtt_config_unreadable);
}

#[test]
fn a_stored_record_is_read_at_boot() {
    let m = load(&with_mqtt());
    assert_eq!(m.boot_status(RecordKey::Mqtt), RecordStatus::Loaded);
    assert_eq!(m.mqtt(), &basic());
    assert!(!m.warnings().mqtt_config_unreadable);
}

#[test]
fn scenario_damaged_record() {
    let mut flash = with_mqtt();
    let bytes = flash.get_mut(&7).expect("stored");
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    let mut r = Rig::boot(flash);
    assert!(matches!(
        r.m.boot_status(RecordKey::Mqtt),
        RecordStatus::Unreadable(_)
    ));
    assert!(!r.m.mqtt().enabled);
    assert!(!r.m.mqtt().password_set());
    assert!(r.m.warnings().mqtt_config_unreadable);
    // The warning lasts until a store succeeds, and the image can still be marked: the
    // firmware's gate skips this record.
    assert!(!RecordKey::Mqtt.gates_image_mark());
    r.m.image_confirmed();
    r.m.stage_mqtt_connection(basic()).expect("staged");
    assert!(r.m.warnings().mqtt_config_unreadable);
    r.flush();
    assert!(!r.m.warnings().mqtt_config_unreadable);
    // The connection stored; the topics are lost with the record.
    assert_eq!(
        r.m.mqtt(),
        &MqttSettings {
            measurements: MqttMeasurements::default(),
            ..basic()
        }
    );
}

/// m2-measurements-page, review 1.5: after a damaged record each part stores alone, over the
/// defaults of the other.
#[test]
fn a_part_stored_after_a_damaged_record_leaves_the_other_at_its_defaults() {
    let mut flash = with_mqtt();
    let bytes = flash.get_mut(&7).expect("stored");
    let mid = bytes.len() / 2;
    bytes[mid] ^= 1;
    for connection in [true, false] {
        let mut r = Rig::marked(flash.clone());
        assert!(r.m.warnings().mqtt_config_unreadable);
        let expected = if connection {
            r.m.stage_mqtt_connection(basic()).expect("staged");
            MqttSettings {
                measurements: MqttMeasurements::default(),
                ..basic()
            }
        } else {
            r.m.stage_mqtt_measurements(basic().measurements)
                .expect("staged");
            MqttSettings {
                measurements: basic().measurements,
                ..MqttSettings::fail_safe(DEVICE_ID)
            }
        };
        r.flush();
        assert!(!r.m.warnings().mqtt_config_unreadable);
        assert_eq!(load(&r.flash).mqtt(), &expected);
    }
}

#[test]
fn scenario_broker_changed() {
    let mut r = Rig::marked(with_mqtt());
    r.m.stage_mqtt_connection(host_settings("192.168.1.9"))
        .expect("staged");
    // Staged is not stored: the running settings are the old ones and nothing was reported.
    assert_eq!(r.m.mqtt().host.as_str(), "broker.local.lan");
    let Some(Step::Run(op)) = r.m.poll_write(0) else {
        panic!("the write is due at once");
    };
    assert_eq!(op.key(), RecordKey::Mqtt);
    let Op::Write { bytes, .. } = &op else {
        panic!("a write");
    };
    assert_eq!(mqtt_host(bytes).as_deref(), Some("192.168.1.9"));
    // In flight: still the old settings.
    assert_eq!(r.m.mqtt().host.as_str(), "broker.local.lan");
    assert_eq!(
        r.m.done(0, RecordKey::Mqtt, true),
        Some(Completion::MqttStored)
    );
    assert_eq!(r.m.mqtt().host.as_str(), "192.168.1.9");
}

#[test]
fn scenario_store_fails() {
    let mut r = Rig::marked(with_mqtt());
    r.failing = true;
    r.m.stage_mqtt_connection(host_settings("192.168.1.9"))
        .expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttRefused]);
    assert_eq!(r.m.mqtt(), &basic(), "running settings unchanged");
    assert_eq!(
        r.flash.get(&7),
        Some(&mqtt_bytes(&MqttFields::BASIC)),
        "stored unchanged"
    );
    // Never retried on its own: the installer decides.
    assert!(r.m.poll_write(1_000_000).is_none());
    assert!(r.m.next_deadline_ms().is_none());
}

#[test]
fn scenario_before_the_image_mark() {
    let mut r = Rig::boot(unit_flash());
    assert_eq!(
        r.m.stage_mqtt_connection(basic()),
        Err(StageError::ImageNotConfirmed)
    );
    // Never queued: nothing is written when the mark comes.
    assert!(r.m.poll_write(0).is_none());
    r.m.image_confirmed();
    assert!(r.m.poll_write(0).is_none());
    assert!(r.m.next_deadline_ms().is_none());
    // Also with a record already stored: the rule is the mark, not the record.
    let mut stored = Rig::boot(with_mqtt());
    assert_eq!(
        stored.m.stage_mqtt_connection(basic()),
        Err(StageError::ImageNotConfirmed)
    );
}

#[test]
fn a_second_job_is_busy_until_the_first_ends() {
    let mut r = Rig::marked(unit_flash());
    r.m.stage_mqtt_connection(basic()).expect("staged");
    assert_eq!(r.m.stage_mqtt_connection(basic()), Err(StageError::Busy));
    let Some(Step::Run(op)) = r.m.poll_write(0) else {
        panic!("due");
    };
    assert_eq!(
        r.m.stage_mqtt_connection(basic()),
        Err(StageError::Busy),
        "in flight"
    );
    r.complete(&op);
    assert_eq!(r.completions, [Completion::MqttStored]);
    r.m.stage_mqtt_connection(host_settings("192.168.1.9"))
        .expect("free again");
}

#[test]
fn a_staged_value_is_validated_again() {
    let mut r = Rig::marked(unit_flash());
    let mut bad = basic();
    bad.measurements.grid_power_topic.clear();
    bad.measurements
        .grid_power_topic
        .push_str("a/+")
        .expect("fits");
    assert!(
        matches!(r.m.stage_mqtt_measurements(bad.measurements), Err(StageError::Invalid(e)) if e.field == "grid_power_topic")
    );
    assert!(r.m.poll_write(0).is_none());
}

#[test]
fn the_off_goes_first_and_the_meter_last() {
    let mut r = Rig::marked(unit_flash());
    // A change to Off is pending, the meter is dirty and a restart flush made it due.
    let off = UserSettings {
        mode: Mode::Off,
        permanent_ma: 16_000,
        temporary: None,
    };
    r.m.observe_user(0, &off, None);
    let mut core1 = Core1::default();
    core1.reading(1, true);
    core1.count(60_000, 230_000 * 16_000);
    let _ = r.m.observe_energy(60_000, 60_000, &core1.c.clone());
    assert!(r.m.flush_energy(60_000));
    r.m.stage_mqtt_connection(basic()).expect("staged");
    r.now = 60_000;
    r.flush();
    let written: Vec<RecordKey> = r.ops.iter().map(|(k, _)| *k).collect();
    assert_eq!(
        written,
        [RecordKey::User, RecordKey::Mqtt, RecordKey::Energy]
    );
}

// ---- 2.5 factory reset ----

#[test]
fn the_reset_erases_mqtt_before_the_access_point_password_and_the_credentials() {
    let pos = |k| RESET_ORDER.iter().position(|r| *r == k).expect("listed");
    assert!(pos(RecordKey::Mqtt) < pos(RecordKey::Provisioning));
    assert!(pos(RecordKey::Provisioning) < pos(RecordKey::Credentials));
    assert!(pos(RecordKey::System) < pos(RecordKey::Mqtt));
    assert_eq!(RESET_ORDER.last(), Some(&RecordKey::Credentials));
}

#[test]
fn scenario_mqtt_password_erased_by_the_reset() {
    let mut r = Rig::marked(with_mqtt());
    assert!(r.m.mqtt().password_set());
    r.m.factory_reset(0);
    r.flush();
    assert!(r.m.reset_complete());
    let erased: Vec<RecordKey> = r.ops.iter().filter(|(_, e)| *e).map(|(k, _)| *k).collect();
    assert_eq!(erased, RESET_ORDER);
    assert!(!r.flash.contains_key(&7));
    let after = load(&r.flash);
    assert!(!after.mqtt().password_set());
    assert!(!after.mqtt().enabled, "no MQTT connection is attempted");
    assert!(!after.warnings().mqtt_config_unreadable);
}

#[test]
fn scenario_a_staged_mqtt_job_is_refused_by_a_reset() {
    let mut r = Rig::marked(with_mqtt());
    r.m.stage_mqtt_connection(host_settings("192.168.1.9"))
        .expect("staged");
    r.m.factory_reset(0);
    assert_eq!(
        r.m.stage_mqtt_connection(basic()),
        Err(StageError::Resetting)
    );
    r.flush();
    assert_eq!(
        r.completions
            .iter()
            .filter(|c| **c == Completion::MqttRefused)
            .count(),
        1
    );
    assert!(
        !r.completions.contains(&Completion::MqttStored),
        "mqtt_rev is not bumped"
    );
    assert!(
        !r.ops
            .iter()
            .any(|(k, erase)| *k == RecordKey::Mqtt && !erase),
        "the job was never written"
    );
    assert_eq!(r.m.mqtt().host.as_str(), "broker.local.lan");
}

#[test]
fn a_store_in_flight_when_a_reset_starts_is_not_applied() {
    let mut r = Rig::marked(with_mqtt());
    r.m.stage_mqtt_connection(host_settings("192.168.1.9"))
        .expect("staged");
    let Some(Step::Run(op)) = r.m.poll_write(0) else {
        panic!("due");
    };
    r.m.factory_reset(0);
    r.complete(&op);
    r.flush();
    assert_eq!(r.completions.first(), Some(&Completion::MqttRefused));
    assert!(!r.completions.contains(&Completion::MqttStored));
    assert_eq!(r.m.mqtt().host.as_str(), "broker.local.lan");
    assert!(r.m.reset_complete());
    assert!(
        !r.flash.contains_key(&7),
        "the reset erased what the store wrote"
    );
}

// ---- D11: the retained option and record v2; m2-load-shedding D9: the limit topic and v3 ----

fn flash_with_v1_golden() -> Flash {
    let mut f = unit_flash();
    f.insert(7, golden("mqtt_v1_largest.bin"));
    f
}

#[test]
fn scenario_record_stored_before_the_retained_option() {
    let m = load(&flash_with_v1_golden());
    assert_eq!(m.boot_status(RecordKey::Mqtt), RecordStatus::Loaded);
    assert!(!m.mqtt().measurements.use_retained);
    assert!(m.mqtt().enabled);
    assert!(!m.warnings().mqtt_config_unreadable);
}

#[test]
fn scenario_record_from_a_newer_firmware() {
    let v3 = mqtt_bytes(&MqttFields::BASIC);
    let mut flash = unit_flash();
    flash.insert(7, envelope(7, 6, &v3[2..v3.len() - 4]));
    let m = load(&flash);
    assert!(matches!(
        m.boot_status(RecordKey::Mqtt),
        RecordStatus::Unreadable(_)
    ));
    assert!(!m.mqtt().enabled);
    assert!(!m.mqtt().measurements.use_retained);
    assert!(m.warnings().mqtt_config_unreadable);
}

#[test]
fn a_unit_loaded_from_the_v1_golden_stores_in_version_5() {
    let mut r = Rig::marked(flash_with_v1_golden());
    let mut next = r.m.mqtt().clone();
    next.measurements.use_retained = true;
    r.m.stage_mqtt_measurements(next.measurements.clone())
        .expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    let stored = r.flash.get(&7).expect("stored");
    assert_eq!(stored[1], 5, "written in version 5");
    assert_eq!(decode_mqtt(stored), Ok(next.clone()));
    assert!(r.m.mqtt().measurements.use_retained);
    // A reboot reads the option back.
    assert_eq!(load(&r.flash).mqtt(), &next);
}

#[test]
fn the_option_defaults_off_and_follows_the_input() {
    assert!(!basic().measurements.use_retained);
    let on = validate_mqtt(
        &MqttInput {
            measurements: MqttMeasurementsInput {
                use_retained: true,
                ..base().measurements
            },
            ..base()
        },
        DEVICE_ID,
    )
    .expect("valid");
    assert!(on.measurements.use_retained);
    let bytes = encode(&Record::Mqtt(on)).expect("fits");
    let on_fields = MqttFields {
        use_retained: true,
        ..MqttFields::BASIC
    };
    assert_eq!(bytes.as_slice(), mqtt_stored_bytes(&on_fields));
    assert_eq!(
        bytes[bytes.len() - 10..bytes.len() - 4],
        [1, 0, 0, 0, 0, 0],
        "the option, the three empty topics, the two options off"
    );
    assert!(!MqttSettings::fail_safe(DEVICE_ID).measurements.use_retained);
}

#[test]
fn scenario_record_stored_before_the_dynamic_power_limit_topic() {
    let mut flash = unit_flash();
    flash.insert(7, golden("mqtt_v2_largest.bin"));
    let m = load(&flash);
    assert_eq!(m.boot_status(RecordKey::Mqtt), RecordStatus::Loaded);
    assert!(m.mqtt().enabled && m.mqtt().measurements.use_retained);
    assert_eq!(
        m.mqtt().measurements.grid_voltage_topic.as_str(),
        largest_fields().topics[4]
    );
    assert_eq!(m.mqtt().measurements.grid_power_limit_topic.as_str(), "");
    assert!(!m.warnings().mqtt_config_unreadable);
}

#[test]
fn scenario_topic_stored() {
    let mut r = Rig::marked(with_mqtt());
    let next = validate_mqtt(
        &MqttInput {
            measurements: MqttMeasurementsInput {
                grid_power_limit_topic: "home/meter/power_limit",
                ..base().measurements
            },
            ..base()
        },
        DEVICE_ID,
    )
    .expect("valid");
    r.m.stage_mqtt_measurements(next.measurements.clone())
        .expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    let after = load(&r.flash);
    assert_eq!(after.mqtt(), &next);
    // The subscribe list is `topics()` zipped with `Quantity::ALL`.
    assert_eq!(
        after.mqtt().topics()[Quantity::GridPowerLimit.index()],
        ("grid_power_limit_topic", "home/meter/power_limit")
    );
}

#[test]
fn scenario_six_topics_of_the_maximum_length() {
    let largest = validate_mqtt(&input_of(&largest_fields()), DEVICE_ID).expect("valid");
    assert!(largest.topics()[..6].iter().all(|(_, t)| t.len() == 52));
    let mut r = Rig::marked(with_mqtt());
    r.m.stage_mqtt_connection(largest.clone()).expect("staged");
    r.flush();
    r.m.stage_mqtt_measurements(largest.measurements.clone())
        .expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored; 2]);
    assert_eq!(load(&r.flash).mqtt(), &largest);
}

// ---- m2-measurements-page 1.1, 1.2: two parts, one record ----

/// Six distinct topics and the option on, behind the `BASIC` connection.
const SIX: MqttFields<'static> = MqttFields {
    use_retained: true,
    limit_topic: "nova/meter/grid_power_limit",
    ..MqttFields::BASIC
};

fn topic(t: &str) -> MqttTopic {
    t.try_into().expect("fits")
}

/// The measurement part of `f`, written name by name: a swap in the code under test shows.
fn measurements_of(f: &MqttFields<'_>) -> MqttMeasurements {
    let [power, l1, l2, l3, voltage] = f.topics;
    MqttMeasurements {
        grid_power_topic: topic(power),
        grid_current_l1_topic: topic(l1),
        grid_current_l2_topic: topic(l2),
        grid_current_l3_topic: topic(l3),
        grid_voltage_topic: topic(voltage),
        use_retained: f.use_retained,
        grid_power_limit_topic: topic(f.limit_topic),
        ..MqttMeasurements::default()
    }
}

fn flash_of(bytes: Vec<u8>) -> Flash {
    let mut f = unit_flash();
    f.insert(7, bytes);
    f
}

/// The connection settings another PUT submits: every field differs from `BASIC`. Its
/// measurement part is empty, as the router of the connection resource builds it.
fn new_connection(base_topic: &str) -> MqttSettings {
    validate_mqtt(
        &MqttInput {
            enabled: true,
            host: "192.168.1.9",
            port: 8883,
            protocol: "3.1.1",
            client_id: "garage",
            user: "other",
            password: "other-pass",
            base_topic,
            home_assistant: false,
            accept_commands: false,
            measurements: MqttMeasurementsInput::default(),
        },
        DEVICE_ID,
    )
    .expect("valid")
}

#[test]
fn scenario_update_with_topics_stored() {
    let five = MqttFields {
        use_retained: false,
        limit_topic: "",
        ..SIX
    };
    let retained = MqttFields {
        limit_topic: "",
        ..SIX
    };
    for (bytes, fields) in [
        (mqtt_v1_bytes(&five), five),
        (mqtt_v2_bytes(&retained), retained),
        (mqtt_bytes(&SIX), SIX),
        (mqtt_v4_bytes(&SIX, "", ""), SIX),
    ] {
        let version = bytes[1];
        let mut r = Rig::marked(flash_of(bytes.clone()));
        assert_eq!(
            r.m.mqtt().measurements,
            measurements_of(&fields),
            "v{version}"
        );
        assert!(!r.m.warnings().mqtt_config_unreadable, "v{version}");
        assert!(r.m.poll_write(1_000_000).is_none(), "v{version}: no write");
        assert_eq!(r.flash.get(&7), Some(&bytes));
    }
}

#[test]
fn scenario_connection_stored() {
    let mut r = Rig::marked(flash_of(mqtt_bytes(&SIX)));
    r.m.stage_mqtt_connection(new_connection("nova/other"))
        .expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    let after = load(&r.flash);
    assert_eq!(after.mqtt().host.as_str(), "192.168.1.9");
    assert_eq!(after.mqtt().measurements, measurements_of(&SIX));
}

#[test]
fn scenario_measurements_stored() {
    let mut r = Rig::marked(with_mqtt());
    let next = validate_mqtt_measurements(&MqttMeasurementsInput {
        grid_power_topic: "home/meter/new_power",
        ..MqttMeasurementsInput::default()
    })
    .expect("valid");
    r.m.stage_mqtt_measurements(next.clone()).expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    let after = load(&r.flash);
    assert_eq!(
        after.mqtt(),
        &MqttSettings {
            measurements: next,
            ..basic()
        }
    );
    // The subscribe list is `topics()` zipped with `Quantity::ALL`.
    assert_eq!(
        after.mqtt().topics()[Quantity::GridPower.index()].1,
        "home/meter/new_power"
    );
}

#[test]
fn scenario_measurements_stored_before_any_connection() {
    let mut r = Rig::marked(unit_flash());
    r.m.stage_mqtt_measurements(measurements_of(&SIX))
        .expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    let after = load(&r.flash);
    assert!(!after.mqtt().enabled);
    assert_eq!(
        after.mqtt(),
        &MqttSettings {
            measurements: measurements_of(&SIX),
            ..MqttSettings::fail_safe(DEVICE_ID)
        }
    );
}

#[test]
fn scenario_two_stores_at_once() {
    for connection_first in [true, false] {
        let mut r = Rig::marked(flash_of(mqtt_bytes(&SIX)));
        let connection = new_connection("nova/other");
        let measurements = MqttMeasurements::default();
        let second = |r: &mut Rig| {
            if connection_first {
                r.m.stage_mqtt_measurements(measurements.clone())
            } else {
                r.m.stage_mqtt_connection(connection.clone())
            }
        };
        if connection_first {
            r.m.stage_mqtt_connection(connection.clone())
                .expect("staged");
        } else {
            r.m.stage_mqtt_measurements(measurements.clone())
                .expect("staged");
        }
        assert_eq!(second(&mut r), Err(StageError::Busy), "queued");
        let Some(Step::Run(op)) = r.m.poll_write(0) else {
            panic!("due");
        };
        assert_eq!(second(&mut r), Err(StageError::Busy), "in flight");
        r.complete(&op);
        r.flush();
        assert_eq!(r.completions, [Completion::MqttStored]);
        let after = load(&r.flash);
        let expected = if connection_first {
            MqttSettings {
                measurements: measurements_of(&SIX),
                ..connection.clone()
            }
        } else {
            MqttSettings {
                measurements: measurements.clone(),
                ..basic()
            }
        };
        assert_eq!(after.mqtt(), &expected);
    }
}

#[test]
fn scenario_base_topic_above_a_stored_topic() {
    for fields in [
        MqttFields {
            topics: ["home/meter/power", "", "", "", ""],
            ..MqttFields::BASIC
        },
        MqttFields {
            topics: [""; 5],
            limit_topic: "home/meter/power",
            ..MqttFields::BASIC
        },
    ] {
        let mut r = Rig::marked(flash_of(mqtt_bytes(&fields)));
        let refusal = r.m.stage_mqtt_connection(new_connection("home/meter"));
        assert!(
            matches!(&refusal, Err(StageError::Invalid(e)) if e.field == "base_topic"),
            "{refusal:?}"
        );
        assert!(r.m.poll_write(0).is_none(), "nothing is stored");
    }
    // On a store of the measurements, the refused field is the topic.
    let mut r = Rig::marked(with_mqtt());
    let under = MqttMeasurements {
        grid_voltage_topic: topic("nova/010203/volts"),
        ..MqttMeasurements::default()
    };
    let refusal = r.m.stage_mqtt_measurements(under);
    assert!(
        matches!(&refusal, Err(StageError::Invalid(e)) if e.field == "grid_voltage_topic"),
        "{refusal:?}"
    );
    assert!(r.m.poll_write(0).is_none());
}

#[test]
fn a_connection_store_still_names_its_own_refused_field() {
    let mut r = Rig::marked(with_mqtt());
    let mut bad = new_connection("nova/other");
    bad.host.clear();
    let refusal = r.m.stage_mqtt_connection(bad);
    assert!(
        matches!(&refusal, Err(StageError::Invalid(e)) if e.field == "host"),
        "{refusal:?}"
    );
}

#[test]
fn the_measurement_part_alone_is_held_to_the_topic_rules() {
    let refused = |i| validate_mqtt_measurements(&i).expect_err("refused").field;
    assert_eq!(
        refused(MqttMeasurementsInput {
            grid_current_l2_topic: "a/+",
            ..Default::default()
        }),
        "grid_current_l2_topic"
    );
    assert_eq!(
        refused(MqttMeasurementsInput {
            grid_power_topic: "meter/a",
            grid_voltage_topic: "meter/a",
            ..Default::default()
        }),
        "grid_voltage_topic"
    );
    assert_eq!(
        refused(MqttMeasurementsInput {
            grid_power_limit_topic: &"t".repeat(53),
            ..Default::default()
        }),
        "grid_power_limit_topic"
    );
}

#[derive(Clone, Debug)]
struct Owned {
    enabled: bool,
    port: u16,
    protocol: u8,
    client_id: String,
    user: String,
    password: String,
    base_topic: String,
    topics: [String; 6],
    /// Battery power and solar power for the car.
    solar: [String; 2],
    use_retained: bool,
    /// "Home Assistant" and "accept commands": part of the connection.
    options: [bool; 2],
}

impl Owned {
    /// The connection of `self` with the measurements of `m`.
    fn fields<'a>(&'a self, m: &'a Owned) -> MqttFields<'a> {
        let [power, l1, l2, l3, voltage, limit] = &m.topics;
        MqttFields {
            enabled: self.enabled,
            host: "broker.lan",
            port: self.port,
            protocol: self.protocol,
            client_id: &self.client_id,
            user: &self.user,
            password: &self.password,
            base_topic: &self.base_topic,
            topics: [power, l1, l2, l3, voltage],
            use_retained: m.use_retained,
            limit_topic: limit,
        }
    }
}

prop_compose! {
    /// Valid settings: every set topic is distinct by its prefix and outside `base/`.
    fn owned()(
        enabled in any::<bool>(),
        port in 1u16..,
        protocol in 0u8..2,
        client_id in "[a-z0-9_-]{1,23}",
        user in "[a-z]{1,32}",
        password in "[a-z0-9]{0,64}",
        base in "[a-z]{1,27}",
        suffixes in prop::array::uniform6(prop::option::of("[a-z]{1,49}")),
        use_retained in any::<bool>(),
        solar_suffixes in prop::array::uniform2(prop::option::of("[a-z]{1,16}")),
        options in any::<[bool; 2]>(),
    ) -> Owned {
        let mut n = 0;
        let topics = suffixes.map(|s| {
            n += 1;
            s.map_or_else(String::new, |s| format!("t{n}/{s}"))
        });
        let solar = solar_suffixes.map(|s| {
            n += 1;
            s.map_or_else(String::new, |s| format!("t{n}/{s}"))
        });
        Owned {
            enabled, port, protocol, client_id, user, password,
            base_topic: format!("base/{base}"), topics, solar, use_retained, options,
        }
    }
}

proptest! {
    /// INV1 and INV2: after a store of one part, the record holds that part as submitted and the
    /// other byte for byte as before.
    #[test]
    fn one_part_stored_leaves_the_other_equal(
        before in owned(),
        next in owned(),
        connection in any::<bool>(),
    ) {
        let record = |connection: &Owned, m: &Owned| {
            let [battery, solar] = &m.solar;
            mqtt_v5_bytes(&connection.fields(m), battery, solar, connection.options)
        };
        let mut r = Rig::marked(flash_of(record(&before, &before)));
        let fields = next.fields(&next);
        let submitted = validate_mqtt(
            &MqttInput {
                measurements: MqttMeasurementsInput {
                    battery_power_topic: &next.solar[0],
                    solar_power_topic: &next.solar[1],
                    ..input_of(&fields).measurements
                },
                home_assistant: next.options[0],
                accept_commands: next.options[1],
                ..input_of(&fields)
            },
            DEVICE_ID,
        )
        .expect("valid");
        let expected = if connection {
            r.m.stage_mqtt_connection(submitted).expect("staged");
            record(&next, &before)
        } else {
            r.m.stage_mqtt_measurements(submitted.measurements).expect("staged");
            record(&before, &next)
        };
        r.flush();
        prop_assert_eq!(&r.completions, &[Completion::MqttStored]);
        prop_assert_eq!(r.flash.get(&7), Some(&expected));
    }
}

// ---- m2-solar-divert 4.1, 4.2: the topics of the solar measurements ----

const BATTERY: &str = "home/battery/power";
const SOLAR: &str = "home/solar/for_car";

/// The measurement part of `SIX` with these two topics.
fn solar_measurements(battery: &str, solar: &str) -> MqttMeasurements {
    MqttMeasurements {
        battery_power_topic: topic(battery),
        solar_power_topic: topic(solar),
        ..measurements_of(&SIX)
    }
}

fn stored_measurements(r: &mut Rig, m: MqttMeasurements) -> &[u8] {
    r.m.stage_mqtt_measurements(m).expect("staged");
    r.flush();
    assert_eq!(r.completions.pop(), Some(Completion::MqttStored));
    r.flash.get(&7).expect("stored")
}

#[test]
fn scenario_battery_power_not_configured() {
    let grid = validate_mqtt_measurements(&MqttMeasurementsInput {
        grid_power_topic: "meter/power",
        ..MqttMeasurementsInput::default()
    })
    .expect("valid");
    let topics = grid.topics();
    for q in [Quantity::BatteryPower, Quantity::SolarPower] {
        assert_eq!(topics[q.index()].1, "", "{q:?}");
    }
    assert_eq!(
        topics[Quantity::BatteryPower.index()].0,
        "battery_power_topic"
    );
    assert_eq!(topics[Quantity::SolarPower.index()].0, "solar_power_topic");
}

#[test]
fn scenario_battery_power_topic_stored() {
    for (battery, solar) in [(BATTERY, ""), ("", SOLAR), (BATTERY, SOLAR)] {
        let mut r = Rig::marked(flash_of(mqtt_bytes(&SIX)));
        let m = solar_measurements(battery, solar);
        let stored = stored_measurements(&mut r, m.clone());
        assert_eq!(stored, mqtt_v5_bytes(&SIX, battery, solar, [false; 2]));
        let after = load(&r.flash);
        assert_eq!(
            after.mqtt(),
            &MqttSettings {
                measurements: m,
                ..basic()
            }
        );
        assert_eq!(
            after.mqtt().topics()[Quantity::BatteryPower.index()].1,
            battery
        );
        assert_eq!(after.mqtt().topics()[Quantity::SolarPower.index()].1, solar);
        assert!(!after.warnings().mqtt_config_unreadable);
    }
}

#[test]
fn scenario_record_stored_before_the_solar_topics() {
    for bytes in [mqtt_v1_bytes(&SIX), mqtt_v2_bytes(&SIX), mqtt_bytes(&SIX)] {
        let m = load(&flash_of(bytes));
        assert_eq!(m.mqtt().measurements.battery_power_topic.as_str(), "");
        assert_eq!(m.mqtt().measurements.solar_power_topic.as_str(), "");
        assert!(!m.warnings().mqtt_config_unreadable);
    }
}

/// The texts of `largest_fields` with all eight topics cut to `len` bytes.
fn eight(len: usize) -> MqttSettings {
    let mut f = largest_fields();
    f.topics = f.topics.map(|t| &t[..len]);
    f.limit_topic = &f.limit_topic[..len];
    let battery = format!("m6/{}", "x".repeat(len - 3));
    let solar = format!("m7/{}", "x".repeat(len - 3));
    let mut input = input_of(&f);
    input.measurements.battery_power_topic = &battery;
    input.measurements.solar_power_topic = &solar;
    validate_mqtt(&input, DEVICE_ID).expect("valid at every field")
}

/// The largest record that fits: eight topics of 40 bytes, the last cut by the two bytes of the
/// options. The v4 golden, without them, still reads.
#[test]
fn the_largest_v5_record_is_560_bytes_and_matches_its_golden() {
    let mut f = largest_fields();
    f.topics = f.topics.map(|t| &t[..40]);
    f.limit_topic = &f.limit_topic[..40];
    let battery = format!("m6/{}", "x".repeat(37));
    let mut solar = format!("m7/{}", "x".repeat(37));
    let v4 = golden("mqtt_v4_largest.bin");
    assert_eq!(v4, mqtt_v4_bytes(&f, &battery, &solar));
    assert_eq!(decode_mqtt(&v4), Ok(eight(40)));
    solar.truncate(38);
    let settings = MqttSettings {
        home_assistant: true,
        accept_commands: true,
        measurements: MqttMeasurements {
            solar_power_topic: topic(&solar),
            ..eight(40).measurements
        },
        ..eight(40)
    };
    let bytes = encode(&Record::Mqtt(settings.clone())).expect("fits");
    assert_eq!(bytes.len(), MAX_RECORD_LEN);
    assert_eq!(
        bytes.as_slice(),
        mqtt_v5_bytes(&f, &battery, &solar, [true; 2])
    );
    assert_eq!(bytes.as_slice(), golden("mqtt_v5_largest.bin"));
    assert_eq!(decode_mqtt(&golden("mqtt_v5_largest.bin")), Ok(settings));
}

fn refused_as_too_long(r: Result<(), StageError>, expected: u16) {
    assert_eq!(
        r,
        Err(StageError::TextsTooLong {
            over_bytes: expected
        })
    );
}

#[test]
fn scenario_everything_at_its_longest() {
    let mut connection = eight(40);
    connection.measurements.solar_power_topic.truncate(38);
    let long = eight(52);
    let mut r = Rig::marked(flash_of(mqtt_bytes(&largest_fields())));
    let before = r.m.mqtt().clone();
    assert_eq!(before.host, connection.host);
    refused_as_too_long(r.m.stage_mqtt_measurements(long.measurements), 98);
    assert!(r.m.poll_write(0).is_none(), "nothing is stored");
    assert_eq!(r.m.mqtt(), &before);
    // One byte over is refused as one byte, and nothing over fits.
    let mut at_limit = connection.clone();
    at_limit
        .measurements
        .solar_power_topic
        .push('y')
        .expect("fits");
    refused_as_too_long(r.m.stage_mqtt_measurements(at_limit.measurements), 1);
    r.m.stage_mqtt_measurements(connection.measurements)
        .expect("560 B fit");
}

#[test]
fn scenario_usual_lengths() {
    // Host, client id, user, password and base topic: 117 bytes together.
    let host = "broker.lan";
    let client_id = "nova-garage";
    let user = "u".repeat(20);
    let password = "p".repeat(44);
    let base_topic = "b".repeat(32);
    assert_eq!(
        host.len() + client_id.len() + user.len() + password.len() + base_topic.len(),
        117
    );
    let topics: Vec<String> = (0..8).map(|n| format!("m{n}/{}", "x".repeat(49))).collect();
    let input = MqttInput {
        host,
        client_id,
        user: &user,
        password: &password,
        base_topic: &base_topic,
        port: 65_535,
        measurements: MqttMeasurementsInput {
            grid_power_topic: &topics[0],
            grid_current_l1_topic: &topics[1],
            grid_current_l2_topic: &topics[2],
            grid_current_l3_topic: &topics[3],
            grid_voltage_topic: &topics[4],
            grid_power_limit_topic: &topics[5],
            battery_power_topic: &topics[6],
            solar_power_topic: &topics[7],
            use_retained: true,
        },
        ..base()
    };
    let settings = validate_mqtt(&input, DEVICE_ID).expect("valid");
    let mut r = Rig::marked(with_mqtt());
    r.m.stage_mqtt_connection(settings.clone()).expect("staged");
    r.flush();
    r.m.stage_mqtt_measurements(settings.measurements.clone())
        .expect("fits");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored; 2]);
    assert_eq!(r.flash[&7].len(), MAX_RECORD_LEN);
    assert_eq!(load(&r.flash).mqtt(), &settings);
}

#[test]
fn scenario_connection_texts_too_long_for_the_stored_topics() {
    let long = eight(52);
    let mut r = Rig::marked(with_mqtt());
    r.m.stage_mqtt_measurements(long.measurements.clone())
        .expect("fits beside the basic connection");
    r.flush();
    let before = r.m.mqtt().clone();
    let largest = validate_mqtt(&input_of(&largest_fields()), DEVICE_ID).expect("valid");
    refused_as_too_long(r.m.stage_mqtt_connection(largest), 98);
    assert!(r.m.poll_write(0).is_none(), "nothing is stored");
    assert_eq!(r.m.mqtt(), &before);
}

// ---- m3-mqtt-discovery 1.1: the options, and the base topic ----

#[test]
fn scenario_record_from_before_the_options() {
    let v4 = mqtt_v4_bytes(&SIX, BATTERY, SOLAR);
    let older = MqttFields {
        limit_topic: "",
        ..SIX
    };
    for bytes in [
        mqtt_v1_bytes(&older),
        mqtt_v2_bytes(&older),
        mqtt_bytes(&SIX),
        v4,
    ] {
        let version = bytes[1];
        let m = load(&flash_of(bytes));
        let s = m.mqtt();
        assert!(!s.home_assistant && !s.accept_commands, "v{version}");
        let f = if version < 3 { older } else { SIX };
        let (battery, solar) = if version == 4 {
            (BATTERY, SOLAR)
        } else {
            ("", "")
        };
        let mut measurements = MqttMeasurements {
            battery_power_topic: topic(battery),
            solar_power_topic: topic(solar),
            ..measurements_of(&f)
        };
        measurements.use_retained = version >= 2;
        assert_eq!(
            s,
            &MqttSettings {
                measurements,
                ..basic()
            },
            "v{version}"
        );
        assert!(!m.warnings().mqtt_config_unreadable, "v{version}");
    }
}

#[test]
fn scenario_options_kept() {
    for [home_assistant, accept_commands] in [[true, true], [true, false], [false, true]] {
        let mut r = Rig::marked(flash_of(mqtt_bytes(&SIX)));
        let connection = MqttSettings {
            home_assistant,
            accept_commands,
            ..basic()
        };
        r.m.stage_mqtt_connection(connection).expect("staged");
        r.flush();
        assert_eq!(
            r.flash[&7],
            mqtt_v5_bytes(&SIX, "", "", [home_assistant, accept_commands])
        );
        // A store of the other part keeps them.
        r.m.stage_mqtt_measurements(measurements_of(&SIX))
            .expect("staged");
        r.flush();
        let after = load(&r.flash);
        assert_eq!(
            after.mqtt(),
            &MqttSettings {
                home_assistant,
                accept_commands,
                measurements: measurements_of(&SIX),
                ..basic()
            }
        );
    }
}

fn base_topic_refused(base_topic: &str) {
    let e = refused(MqttInput {
        base_topic,
        ..base()
    });
    assert_eq!(e.field, "base_topic", "{base_topic}");
}

#[test]
fn scenario_base_topic_refused() {
    base_topic_refused("homeassistant");
    base_topic_refused("homeassistant/nova");
    // Only that first level, spelled that way.
    for base_topic in ["homeassistant2", "HomeAssistant", "a/homeassistant"] {
        validate_mqtt(
            &MqttInput {
                base_topic,
                ..base()
            },
            DEVICE_ID,
        )
        .expect(base_topic);
    }
}

#[test]
fn scenario_base_topic_among_the_commands_of_another_charger() {
    base_topic_refused("nova/set");
    base_topic_refused("set");
    for base_topic in ["nova/settings", "nova/reset", "set/nova"] {
        validate_mqtt(
            &MqttInput {
                base_topic,
                ..base()
            },
            DEVICE_ID,
        )
        .expect(base_topic);
    }
}

#[test]
fn scenario_stored_before_this_rule() {
    for base_topic in ["homeassistant/nova", "homeassistant", "nova/set"] {
        let fields = MqttFields {
            base_topic,
            ..MqttFields::BASIC
        };
        let mut r = Rig::marked(flash_of(mqtt_bytes(&fields)));
        assert_eq!(r.m.mqtt().base_topic.as_str(), base_topic);
        assert!(r.m.mqtt().enabled && !r.m.warnings().mqtt_config_unreadable);
        // The other part still stores over it.
        r.m.stage_mqtt_measurements(measurements_of(&fields))
            .expect("staged");
        r.flush();
        assert_eq!(load(&r.flash).mqtt().base_topic.as_str(), base_topic);
    }
}
