//! The overrun signal in the MQTT record (`m5-overrun-signal` D6, tasks 1.1 and 1.2). Records are
//! built by the independent builders of `common`. A power cut in a store: `nvs-map`,
//! `mqtt_parts.rs`.
mod common;

use common::rig::{load, unit, Flash, Rig};
use common::*;
use config::{
    decode_mqtt, encode, validate_mqtt_measurements, Completion, ConfigManager, DecodeError,
    FieldError, MqttMeasurements, MqttMeasurementsInput, MqttSettings, MqttTopic, OverrunSignal,
    Record, RecordKey, RecordStatus, StageError, VehicleSettings, MAX_RECORD_LEN,
};
use proptest::prelude::*;

const MQTT: u8 = 7;
const VEHICLE: u8 = 8;
const CAR: [&str; 4] = ["car/soc", "car/range", "car/time_left", "car/limit"];
const SIGNAL: &str = "meter/overrun";

fn topic(t: &str) -> MqttTopic {
    t.try_into().expect("fits")
}

fn signal(t: &str, http: bool, delay_s: u8) -> OverrunSignal {
    OverrunSignal {
        topic: topic(t),
        http,
        delay_s,
    }
}

fn basic() -> MqttSettings {
    decode_mqtt(&mqtt_bytes(&MqttFields::BASIC)).expect("valid")
}

fn with_signal(overrun: OverrunSignal) -> MqttMeasurements {
    MqttMeasurements {
        overrun,
        ..basic().measurements
    }
}

fn installed(mqtt: Vec<u8>) -> Flash {
    let mut flash = unit(&installer_bytes(32_000));
    flash.insert(MQTT, mqtt);
    flash.insert(VEHICLE, vehicle_bytes(CAR, 0));
    flash
}

fn basic_unit() -> Flash {
    installed(mqtt_bytes(&MqttFields::BASIC))
}

/// The largest record of version 0x80 has 560 B: shorten its battery topic by `by` bytes.
fn full_but(by: usize) -> MqttSettings {
    let mut settings = decode_mqtt(&golden("mqtt_80.bin")).expect("readable");
    let battery = &mut settings.measurements.battery_power_topic;
    assert!(battery.len() > by);
    battery.truncate(battery.len() - by);
    settings
}

#[test]
fn a_record_with_the_signal_round_trips() {
    let record = mqtt_bytes(&MqttFields::BASIC);
    for (t, http, delay_s) in [
        (SIGNAL, false, 15),
        ("", true, 15),
        ("", false, 20),
        (SIGNAL, false, 10),
        ("", true, 60),
    ] {
        let bytes = with_overrun(&record, u8::from(http), t, delay_s);
        let read = decode_mqtt(&bytes).expect("readable");
        assert_eq!(read.measurements, with_signal(signal(t, http, delay_s)));
        assert_eq!(encode(&Record::Mqtt(read)).as_deref(), Ok(&bytes[..]));
    }
    // Beside an HTTP input, whose mask comes first.
    let mut fields = MqttFields::BASIC;
    fields.topics[0] = "";
    let bytes = with_overrun(&with_http_inputs(&mqtt_bytes(&fields), 0b1), 0, SIGNAL, 30);
    let read = decode_mqtt(&bytes).expect("readable");
    assert_eq!(read.measurements.http_inputs, 0b1);
    assert_eq!(read.measurements.overrun, signal(SIGNAL, false, 30));
    assert_eq!(encode(&Record::Mqtt(read)).as_deref(), Ok(&bytes[..]));
}

/// Scenario "Signal never set": and the records of before read with the defaults.
#[test]
fn scenario_signal_never_set() {
    for name in ["mqtt_80.bin", "mqtt_81.bin"] {
        let bytes = golden(name);
        let read = decode_mqtt(&bytes).expect("readable");
        assert_eq!(read.measurements.overrun, signal("", false, 15));
        assert_eq!(encode(&Record::Mqtt(read)).as_deref(), Ok(&bytes[..]));
    }
    let mut r = Rig::marked(basic_unit());
    r.m.stage_mqtt_measurements(with_signal(signal("", false, 15)))
        .expect("valid");
    r.flush();
    assert_eq!(r.flash, basic_unit());
}

#[test]
fn scenario_update_of_an_existing_unit() {
    let flash = installed(golden("mqtt_80.bin"));
    let mut r = Rig::boot(flash.clone());
    assert_eq!(r.m.boot_status(RecordKey::Mqtt), RecordStatus::Loaded);
    assert_eq!(r.m.mqtt().measurements.overrun, OverrunSignal::default());
    r.flush();
    r.m.image_confirmed();
    r.now = 1_000_000;
    r.flush();
    assert_eq!((r.ops, r.flash), (vec![], flash));
}

#[test]
fn scenario_signal_stored() {
    let mut r = Rig::marked(basic_unit());
    r.m.stage_mqtt_measurements(with_signal(signal(SIGNAL, false, 20)))
        .expect("valid");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    assert_eq!(r.ops, [RecordKey::Mqtt]);
    let bytes = with_overrun(&mqtt_bytes(&MqttFields::BASIC), 0, SIGNAL, 20);
    assert_eq!(r.flash[&MQTT], bytes);
    // Read back after a restart, and kept by a store of the connection.
    let mut r = Rig::marked(r.flash);
    let mut other = basic();
    other.host = "other.lan".try_into().expect("fits");
    r.m.stage_mqtt_connection(other).expect("valid");
    r.flush();
    let m = load(&r.flash);
    assert_eq!(m.mqtt().host.as_str(), "other.lan");
    assert_eq!(
        m.mqtt().measurements,
        with_signal(signal(SIGNAL, false, 20))
    );
    // Cleared: back to the version that every image reads.
    let mut r = Rig::marked(r.flash);
    r.m.stage_mqtt_measurements(basic().measurements)
        .expect("valid");
    r.flush();
    assert_eq!(r.flash[&MQTT][1], 0x80);
}

#[test]
fn the_delay_has_bounds() {
    let record = mqtt_bytes(&MqttFields::BASIC);
    for delay_s in [0, 9, 10, 60, 61, 255] {
        let ok = (10..=60).contains(&delay_s);
        let mut r = Rig::marked(basic_unit());
        let staged =
            r.m.stage_mqtt_measurements(with_signal(signal(SIGNAL, false, delay_s)));
        let read = decode_mqtt(&with_overrun(&record, 0, SIGNAL, delay_s));
        assert_eq!(read.is_ok(), ok, "{delay_s}");
        if ok {
            assert_eq!(staged, Ok(()));
        } else {
            let Err(DecodeError::Invalid(refusal)) = read else {
                panic!("{read:?}");
            };
            assert_eq!(refusal.field, "grid_overrun_delay_s");
            let bounds = format!("{:?}", refusal.bounds);
            assert!(bounds.contains("10") && bounds.contains("60"), "{bounds}");
            assert_eq!(staged, Err(StageError::Invalid(refusal)));
        }
    }
}

#[test]
fn scenario_topic_and_http_both_chosen() {
    let mut r = Rig::marked(basic_unit());
    let refused =
        r.m.stage_mqtt_measurements(with_signal(signal(SIGNAL, true, 15)));
    assert!(
        matches!(
            refused,
            Err(StageError::Invalid(FieldError {
                field: "http_inputs",
                ..
            }))
        ),
        "{refused:?}"
    );
    r.flush();
    assert_eq!(r.flash, basic_unit());

    let stored = with_overrun(&mqtt_bytes(&MqttFields::BASIC), 1, SIGNAL, 15);
    let m = load(&installed(stored));
    assert!(matches!(
        m.boot_status(RecordKey::Mqtt),
        RecordStatus::Unreadable(DecodeError::Invalid(FieldError {
            field: "http_inputs",
            ..
        }))
    ));
    assert!(m.warnings().mqtt_config_unreadable);
    assert_eq!(m.mqtt().measurements, MqttMeasurements::default());
}

#[test]
fn the_signal_topic_follows_the_rules_of_the_topics() {
    let field = |e: StageError| match e {
        StageError::Invalid(f) => f.field,
        other => panic!("{other:?}"),
    };
    let mut r = Rig::marked(basic_unit());
    for bad in [
        "a/#",
        "$SYS/x",
        "nova/010203/overrun",
        "nova/meter/grid_power",
        CAR[0],
    ] {
        let e =
            r.m.stage_mqtt_measurements(with_signal(signal(bad, false, 15)))
                .expect_err(bad);
        assert_eq!(field(e), "grid_overrun_topic", "{bad}");
    }
    let input = |t| MqttMeasurementsInput {
        grid_power_topic: "meter/power",
        grid_overrun_topic: t,
        ..MqttMeasurementsInput::default()
    };
    let valid = validate_mqtt_measurements(&input(SIGNAL)).expect("valid");
    assert_eq!(valid.overrun, signal(SIGNAL, false, 15));
    for bad in ["meter/power", "a/+", &"x".repeat(53)] {
        let e = validate_mqtt_measurements(&input(bad)).expect_err(bad);
        assert_eq!(e.field, "grid_overrun_topic", "{bad}");
    }

    // Once stored, neither the car nor the base topic takes it.
    r.m.stage_mqtt_measurements(with_signal(signal(SIGNAL, false, 15)))
        .expect("valid");
    r.flush();
    let vehicle = VehicleSettings {
        soc_topic: topic(SIGNAL),
        ..VehicleSettings::default()
    };
    assert_eq!(
        field(r.m.stage_vehicle(vehicle).expect_err("taken")),
        "soc_topic"
    );
    let mut connection = basic();
    connection.base_topic = "meter".try_into().expect("fits");
    assert_eq!(
        field(r.m.stage_mqtt_connection(connection).expect_err("covered")),
        "base_topic"
    );
}

/// The signal costs its HTTP choice, its topic with a length byte and the delay, and on a record of
/// version 0x80 the mask of the HTTP inputs too.
#[test]
fn the_texts_share_560_bytes_with_the_signal() {
    for (http, t) in [(true, ""), (false, SIGNAL)] {
        let added = 4 + t.len();
        let mut settings = full_but(added);
        settings.measurements.overrun = signal(t, http, 15);
        let mut r = Rig::marked(installed(golden("mqtt_80.bin")));
        r.m.stage_mqtt_measurements(settings.measurements.clone())
            .expect("fits");
        r.flush();
        assert_eq!(r.flash[&MQTT].len(), MAX_RECORD_LEN);
        assert_eq!(r.flash[&MQTT][1], 0x82);

        let mut settings = full_but(added - 1);
        settings.measurements.overrun = signal(t, http, 15);
        assert_eq!(
            r.m.stage_mqtt_measurements(settings.measurements),
            Err(StageError::TextsTooLong { over_bytes: 1 })
        );
    }
    // What a full record of version 0x81 holds needs 3 B more for the signal, its topic empty.
    let mut measurements = decode_mqtt(&golden("mqtt_81.bin"))
        .expect("readable")
        .measurements;
    measurements.overrun = signal("", true, 15);
    let mut r = Rig::marked(installed(golden("mqtt_81.bin")));
    assert_eq!(
        r.m.stage_mqtt_measurements(measurements),
        Err(StageError::TextsTooLong { over_bytes: 3 })
    );
}

#[test]
fn truncated_and_excess_bytes_are_unreadable() {
    let good = with_overrun(&mqtt_bytes(&MqttFields::BASIC), 0, SIGNAL, 15);
    let payload = payload_of(&good);
    let read = |version, p: &[u8]| decode_mqtt(&envelope(MQTT, version, p)).err();
    assert_eq!(read(0x82, payload), None);
    for cut in 1..=SIGNAL.len() + 4 {
        let short = &payload[..payload.len() - cut];
        assert_eq!(read(0x82, short), Some(DecodeError::Payload), "{cut}");
    }
    let longer = [payload, &[0]].concat();
    assert_eq!(read(0x82, &longer), Some(DecodeError::Payload));
    assert_eq!(read(0x81, payload), Some(DecodeError::Payload));
    assert_eq!(read(0x83, payload), Some(DecodeError::NewerVersion(0x83)));
    let long = with_overrun(&mqtt_bytes(&MqttFields::BASIC), 0, &"x".repeat(53), 15);
    assert_eq!(decode_mqtt(&long).err(), Some(DecodeError::Payload));
    // Only the MQTT record has this version.
    let vehicle = envelope(VEHICLE, 0x82, payload_of(&vehicle_bytes(CAR, 0)));
    assert_eq!(
        config::decode(RecordKey::Vehicle, &vehicle).err(),
        Some(DecodeError::NewerVersion(0x82))
    );
}

#[test]
fn scenario_before_the_image_mark() {
    let mut r = Rig::boot(basic_unit());
    for overrun in [signal(SIGNAL, false, 15), signal("", true, 15)] {
        assert_eq!(
            r.m.stage_mqtt_measurements(with_signal(overrun)),
            Err(StageError::ImageNotConfirmed)
        );
    }
    r.flush();
    assert_eq!((r.ops, r.flash), (vec![], basic_unit()));
}

proptest! {
    /// Any signal: stored when it has one source at most and a delay in bounds, as decoded and as
    /// staged, and written back as it was.
    #[test]
    fn a_signal_is_read_as_it_is_staged(has_topic: bool, http: bool, delay_s: u8) {
        let t = if has_topic { SIGNAL } else { "" };
        let overrun = signal(t, http, delay_s);
        let record = mqtt_bytes(&MqttFields::BASIC);
        let bytes = with_overrun(&record, u8::from(http), t, delay_s);
        let read = decode_mqtt(&bytes);
        prop_assert_eq!(read.is_ok(), !(has_topic && http) && (10..=60).contains(&delay_s));
        let mut m: ConfigManager = load(&basic_unit());
        m.image_confirmed();
        let staged = m.stage_mqtt_measurements(with_signal(overrun.clone()));
        prop_assert_eq!(staged.is_ok(), read.is_ok());
        if let Ok(settings) = read {
            let written = encode(&Record::Mqtt(settings)).expect("fits");
            let expected = if overrun == OverrunSignal::default() { &record } else { &bytes };
            prop_assert_eq!(&written[..], &expected[..]);
        }
    }
}
