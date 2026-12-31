//! The readings that come over HTTP, in the MQTT and vehicle records (change `m3-http-inputs`,
//! task 1.1, spec `config` "Source choices survive upgrades", design D3). L1.
//!
//! Oracles: records are built by the independent builders of `common`; the goldens of version 0x81
//! come from a script outside this crate. A power cut in a store: `nvs-map`, `mqtt_parts.rs`.
mod common;

use common::rig::{load, unit, Flash, Rig};
use common::*;
use config::{
    decode_mqtt, decode_vehicle, encode, Completion, ConfigManager, DecodeError, FieldError,
    MqttMeasurements, MqttSettings, MqttTopic, OverrunSignal, Record, RecordKey, RecordStatus,
    StageError, VehicleSettings, MAX_RECORD_LEN,
};
use proptest::prelude::*;

const MQTT: u8 = 7;
const VEHICLE: u8 = 8;

/// The names of the readings, by bit (design D3).
const MQTT_BITS: [&str; 8] = [
    "grid_power_topic",
    "grid_current_l1_topic",
    "grid_current_l2_topic",
    "grid_current_l3_topic",
    "grid_voltage_topic",
    "grid_power_limit_topic",
    "battery_power_topic",
    "solar_power_topic",
];
const VEHICLE_BITS: [&str; 4] = [
    "soc_topic",
    "range_topic",
    "charge_time_left_topic",
    "charge_limit_topic",
];

const CAR: [&str; 4] = ["car/soc", "car/range", "car/time_left", "car/limit"];

fn topic(t: &str) -> MqttTopic {
    t.try_into().expect("fits")
}

/// All eight topics and both options, over `MqttFields::BASIC`.
fn all_topics() -> Vec<u8> {
    let fields = MqttFields {
        use_retained: true,
        limit_topic: "meter/limit",
        ..MqttFields::BASIC
    };
    mqtt_full_bytes(&fields, "meter/battery", "meter/solar", [true; 2])
}

fn installed(mqtt: Vec<u8>, vehicle: Vec<u8>) -> Flash {
    let mut flash = unit(&installer_bytes(32_000));
    flash.insert(MQTT, mqtt);
    flash.insert(VEHICLE, vehicle);
    flash
}

fn basic_unit() -> Flash {
    installed(mqtt_bytes(&MqttFields::BASIC), vehicle_bytes(CAR, 1))
}

/// The basic measurements with grid power over HTTP.
fn grid_power_over_http() -> MqttMeasurements {
    MqttMeasurements {
        grid_power_topic: MqttTopic::new(),
        http_inputs: 0b1,
        ..basic().measurements
    }
}

fn basic() -> MqttSettings {
    decode_mqtt(&mqtt_bytes(&MqttFields::BASIC)).expect("valid")
}

/// The basic record with grid power over HTTP, as the independent builders write it.
fn grid_power_over_http_bytes() -> Vec<u8> {
    let mut fields = MqttFields::BASIC;
    fields.topics[0] = "";
    with_http_inputs(&mqtt_bytes(&fields), 0b1)
}

fn soc_over_http() -> VehicleSettings {
    VehicleSettings {
        soc_topic: MqttTopic::new(),
        http_inputs: 0b1,
        ..decode_vehicle(&vehicle_bytes(CAR, 1)).expect("valid")
    }
}

fn soc_over_http_bytes() -> Vec<u8> {
    with_http_inputs(&vehicle_bytes(["", CAR[1], CAR[2], CAR[3]], 1), 0b1)
}

fn stage(m: &mut ConfigManager, measurements: MqttMeasurements) -> Result<(), StageError> {
    m.stage_mqtt_measurements(measurements)
}

fn assert_refused<T: core::fmt::Debug>(refusal: Result<T, StageError>) {
    assert!(
        matches!(
            refusal,
            Err(StageError::Invalid(FieldError {
                field: "http_inputs",
                ..
            }))
        ),
        "{refusal:?}"
    );
}

// ---- the record ----

#[test]
fn the_records_with_http_inputs_match_their_goldens() {
    // The largest MQTT record: seven topics, solar power over HTTP.
    let long = |n: usize, len: usize| format!("m{n}/{}", "x".repeat(len - 3));
    let topics: Vec<String> = (0..6).map(|n| long(n, 45)).collect();
    let (host, user) = (["a".repeat(30), "b".repeat(33)].join("."), "u".repeat(32));
    let fields = MqttFields {
        enabled: true,
        host: &host,
        port: 65_535,
        protocol: 1,
        client_id: &"c".repeat(23),
        user: &user,
        password: &"p".repeat(64),
        base_topic: &"b".repeat(32),
        topics: core::array::from_fn(|n| topics[n].as_str()),
        use_retained: true,
        limit_topic: &topics[5],
    };
    let golden_mqtt = golden("mqtt_81.bin");
    let first_version = mqtt_full_bytes(&fields, &long(6, 47), "", [true; 2]);
    assert_eq!(golden_mqtt, with_http_inputs(&first_version, 0b1000_0000));
    assert_eq!(golden_mqtt.len(), MAX_RECORD_LEN);
    let mqtt = decode_mqtt(&golden_mqtt).expect("readable");
    let mut expected = decode_mqtt(&first_version).expect("readable");
    assert_eq!(expected.measurements.http_inputs, 0);
    expected.measurements.http_inputs = 0b1000_0000;
    assert_eq!(mqtt, expected);
    assert_eq!(encode(&Record::Mqtt(mqtt)).as_deref(), Ok(&golden_mqtt[..]));

    let golden_vehicle = golden("vehicle_81.bin");
    let topics = ["", "home/car/range", "home/car/time_left", ""];
    assert_eq!(
        golden_vehicle,
        with_http_inputs(&vehicle_bytes(topics, 1), 0b1001)
    );
    let vehicle = decode_vehicle(&golden_vehicle).expect("readable");
    assert_eq!(vehicle.topics().map(|(_, topic)| topic), topics);
    assert_eq!(vehicle.http_inputs, 0b1001);
    assert_eq!(
        encode(&Record::Vehicle(vehicle)).as_deref(),
        Ok(&golden_vehicle[..])
    );
}

/// Bit n is the n-th reading of the design, and only that one.
#[test]
fn the_bits_are_in_the_documented_order() {
    let all = decode_mqtt(&all_topics()).expect("valid");
    assert_eq!(all.topics().map(|(name, _)| name), MQTT_BITS);
    let all = decode_vehicle(&vehicle_bytes(CAR, 0)).expect("valid");
    assert_eq!(all.topics().map(|(name, _)| name), VEHICLE_BITS);

    for bit in 0..8 {
        let mut fields = MqttFields {
            limit_topic: "meter/limit",
            ..MqttFields::BASIC
        };
        let mut solar = ["meter/battery", "meter/solar"];
        match bit {
            0..=4 => fields.topics[bit] = "",
            5 => fields.limit_topic = "",
            _ => solar[bit - 6] = "",
        }
        let record = mqtt_full_bytes(&fields, solar[0], solar[1], [false; 2]);
        for mask_bit in 0..8 {
            let read = decode_mqtt(&with_http_inputs(&record, 1 << mask_bit));
            assert_eq!(read.is_ok(), mask_bit == bit, "{bit} {mask_bit}");
        }
    }
    for bit in 0..4 {
        let mut topics = CAR;
        topics[bit] = "";
        for mask_bit in 0..8 {
            let read = decode_vehicle(&with_http_inputs(&vehicle_bytes(topics, 0), 1 << mask_bit));
            assert_eq!(read.is_ok(), mask_bit == bit, "{bit} {mask_bit}");
        }
    }
}

#[test]
fn a_record_without_its_http_inputs_or_of_another_version_is_unreadable() {
    let good = grid_power_over_http_bytes();
    let payload = payload_of(&good);
    let read = |version, payload: &[u8]| decode_mqtt(&envelope(MQTT, version, payload)).err();
    assert_eq!(read(0x81, payload), None);
    let cut = &payload[..payload.len() - 1];
    assert_eq!(read(0x81, cut), Some(DecodeError::Payload));
    let longer = [payload, &[0]].concat();
    assert_eq!(read(0x81, &longer), Some(DecodeError::Payload));
    // The mask is no entry of the first version.
    assert_eq!(read(0x80, payload), Some(DecodeError::Payload));
    assert_eq!(read(0x83, payload), Some(DecodeError::NewerVersion(0x83)));
    assert_eq!(read(0x7F, payload), Some(DecodeError::EarlierVersion(0x7F)));

    let good = soc_over_http_bytes();
    let payload = payload_of(&good);
    let read = |version, payload: &[u8]| decode_vehicle(&envelope(VEHICLE, version, payload)).err();
    assert_eq!(read(0x81, payload), None);
    let cut = &payload[..payload.len() - 1];
    assert_eq!(read(0x81, cut), Some(DecodeError::Payload));
    assert_eq!(read(0x82, payload), Some(DecodeError::NewerVersion(0x82)));
    // Only these two kinds have the version of the HTTP inputs.
    let user = user_bytes(false, 16_000, None);
    let newer = envelope(1, 0x81, &[payload_of(&user), &[0]].concat());
    assert_eq!(
        config::decode(RecordKey::User, &newer).err(),
        Some(DecodeError::NewerVersion(0x81))
    );
}

// ---- upgrades ----

#[test]
fn scenario_an_existing_installation() {
    let flash = installed(all_topics(), vehicle_bytes(CAR, 1));
    let mut r = Rig::boot(flash.clone());
    for key in [RecordKey::Mqtt, RecordKey::Vehicle] {
        assert_eq!(r.m.boot_status(key), RecordStatus::Loaded);
    }
    let mqtt = r.m.mqtt().clone();
    let topics = [
        "nova/meter/grid_power",
        "nova/meter/grid_current_l1",
        "nova/meter/grid_current_l2",
        "nova/meter/grid_current_l3",
        "nova/meter/grid_voltage",
        "meter/limit",
        "meter/battery",
        "meter/solar",
    ];
    assert_eq!(mqtt.topics().map(|(_, topic)| topic), topics);
    assert!(mqtt.measurements.use_retained && mqtt.home_assistant && mqtt.accept_commands);
    assert_eq!(mqtt.measurements.http_inputs, 0);
    assert_eq!(r.m.vehicle().topics().map(|(_, topic)| topic), CAR);
    assert_eq!(
        r.m.vehicle().range_unit,
        evse_core::measurement::RangeUnit::Mi
    );
    assert_eq!(r.m.vehicle().http_inputs, 0);
    // Neither the start nor the mark writes.
    r.flush();
    r.m.image_confirmed();
    r.now = 1_000_000;
    r.flush();
    assert_eq!((r.ops, r.flash), (vec![], flash));
    // A store without an HTTP input stays in the version that every image reads.
    let mut r = Rig::marked(installed(all_topics(), vehicle_bytes(CAR, 1)));
    stage(&mut r.m, basic().measurements).expect("valid");
    r.flush();
    assert_eq!(r.flash[&MQTT][1], 0x80);
}

/// Nor does either rewrite a record that has some.
#[test]
fn a_start_and_the_mark_leave_the_http_inputs_as_stored() {
    let flash = installed(grid_power_over_http_bytes(), soc_over_http_bytes());
    let mut r = Rig::marked(flash.clone());
    assert_eq!(r.m.mqtt().measurements, grid_power_over_http());
    assert_eq!(r.m.vehicle(), &soc_over_http());
    r.now = 1_000_000;
    r.flush();
    assert_eq!((r.ops, r.flash), (vec![], flash));
}

#[test]
fn an_absent_record_has_no_http_input() {
    let m = load(&unit(&installer_bytes(32_000)));
    assert_eq!(m.mqtt().measurements.http_inputs, 0);
    assert_eq!(m.vehicle().http_inputs, 0);
}

#[test]
fn scenario_damaged_choices() {
    let mqtt = mqtt_bytes(&MqttFields::BASIC);
    // Grid power has a topic. Every bit of this record is a reading; the vehicle one has unknown ones.
    let overlap = with_http_inputs(&mqtt, 0b1);
    let m = load(&installed(overlap, vehicle_bytes(CAR, 0)));
    assert!(matches!(
        m.boot_status(RecordKey::Mqtt),
        RecordStatus::Unreadable(DecodeError::Invalid(FieldError {
            field: "http_inputs",
            ..
        }))
    ));
    assert!(m.warnings().mqtt_config_unreadable);
    assert!(!m.mqtt().enabled);
    assert_eq!(m.mqtt().measurements, MqttMeasurements::default());
    assert_eq!(m.vehicle().topics().map(|(_, topic)| topic), CAR);

    let bad_bits = (4..8).map(|bit| with_http_inputs(&vehicle_bytes([""; 4], 0), 1 << bit));
    let overlap = with_http_inputs(&vehicle_bytes(CAR, 0), 0b1000);
    for vehicle in bad_bits.chain([overlap]) {
        let m = load(&installed(mqtt.clone(), vehicle));
        assert!(matches!(
            m.boot_status(RecordKey::Vehicle),
            RecordStatus::Unreadable(DecodeError::Invalid(_))
        ));
        assert_eq!(m.vehicle(), &VehicleSettings::default());
        assert_eq!(m.mqtt(), &basic());
        assert!(!m.warnings().mqtt_config_unreadable);
    }
}

// ---- stores ----

#[test]
fn http_inputs_are_stored_with_the_topics_of_their_record_only() {
    let mut r = Rig::marked(basic_unit());
    stage(&mut r.m, grid_power_over_http()).expect("valid");
    r.flush();
    assert_eq!(r.completions, [Completion::MqttStored]);
    assert_eq!(r.m.mqtt().measurements, grid_power_over_http());
    assert_eq!(r.flash[&MQTT], grid_power_over_http_bytes());
    assert_eq!(r.flash[&VEHICLE], vehicle_bytes(CAR, 1));

    r.m.stage_vehicle(soc_over_http()).expect("valid");
    r.flush();
    assert_eq!(r.ops, [RecordKey::Mqtt, RecordKey::Vehicle]);
    assert_eq!(r.flash[&VEHICLE], soc_over_http_bytes());
    assert_eq!(r.flash[&MQTT], grid_power_over_http_bytes());

    // Another connection keeps them.
    let mut other = basic();
    other.host = "other.lan".try_into().expect("fits");
    r.m.stage_mqtt_connection(other).expect("valid");
    r.flush();
    let m = load(&r.flash);
    assert_eq!(m.mqtt().host.as_str(), "other.lan");
    assert_eq!(m.mqtt().measurements, grid_power_over_http());
    assert_eq!(m.vehicle(), &soc_over_http());

    // Back to topics alone: the version that every image reads.
    let mut r = Rig::marked(r.flash);
    stage(&mut r.m, basic().measurements).expect("valid");
    r.m.stage_vehicle(soc_over_http())
        .expect_err("one at a time");
    r.flush();
    assert_eq!(r.flash[&MQTT][1], 0x80);
}

#[test]
fn a_reading_with_a_topic_or_an_unknown_bit_is_refused() {
    let mut r = Rig::marked(basic_unit());
    // Bits 0 to 4 have a topic in the basic settings.
    for bit in 0..5 {
        let overlap = MqttMeasurements {
            http_inputs: 1 << bit,
            ..basic().measurements
        };
        assert_refused(stage(&mut r.m, overlap));
    }
    let mut connection = basic();
    connection.measurements.http_inputs = 1;
    r.m.stage_mqtt_connection(connection)
        .expect("the stored measurements stay");
    r.flush();
    assert_eq!(r.m.mqtt(), &basic());

    let vehicle = r.m.vehicle().clone();
    for bit in 0..8 {
        let refused = VehicleSettings {
            http_inputs: 1 << bit,
            ..vehicle.clone()
        };
        assert_refused(r.m.stage_vehicle(refused));
        // Without a topic, the four readings of the vehicle are free and no other bit is.
        let no_topic = VehicleSettings {
            http_inputs: 1 << bit,
            ..VehicleSettings::default()
        };
        let mut other = Rig::marked(basic_unit());
        if bit < 4 {
            assert_eq!(other.m.stage_vehicle(no_topic), Ok(()));
        } else {
            assert_refused(other.m.stage_vehicle(no_topic));
        }
    }
    assert_eq!(r.ops, [RecordKey::Mqtt]);
    assert_eq!(r.flash, basic_unit());
}

/// A full record of the first version has no room for the byte of the HTTP inputs: the refusal says
/// so, and one character less fits.
#[test]
fn a_full_record_refuses_one_http_input_more_by_one_byte() {
    let full = decode_mqtt(&golden("mqtt_81.bin")).expect("readable");
    let mut measurements = full.measurements.clone();
    measurements.http_inputs = 0;
    measurements.battery_power_topic.push('y').expect("fits");
    let mut r = Rig::marked(installed(golden("mqtt_81.bin"), vehicle_bytes(CAR, 0)));
    stage(&mut r.m, measurements.clone()).expect("560 B in the first version");
    r.flush();
    assert_eq!(r.flash[&MQTT].len(), MAX_RECORD_LEN);
    assert_eq!(r.flash[&MQTT][1], 0x80);

    measurements.http_inputs = 0b1000_0000;
    assert_eq!(
        stage(&mut r.m, measurements.clone()),
        Err(StageError::TextsTooLong { over_bytes: 1 })
    );
    measurements.battery_power_topic.push('y').expect("fits");
    assert_eq!(
        stage(&mut r.m, measurements),
        Err(StageError::TextsTooLong { over_bytes: 2 })
    );
    stage(&mut r.m, full.measurements).expect("560 B in the second version");
    r.flush();
    assert_eq!(r.flash[&MQTT], golden("mqtt_81.bin"));
}

/// Half of the scenario; the other half is in `input_token.rs`.
#[test]
fn scenario_unconfirmed_image_refuses_source_edits() {
    let mut r = Rig::boot(basic_unit());
    assert_eq!(
        stage(&mut r.m, grid_power_over_http()),
        Err(StageError::ImageNotConfirmed)
    );
    assert_eq!(
        r.m.stage_vehicle(soc_over_http()),
        Err(StageError::ImageNotConfirmed)
    );
    r.flush();
    assert_eq!((r.ops, r.flash), (vec![], basic_unit()));
}

#[test]
fn a_factory_reset_leaves_no_http_input() {
    let mut r = Rig::marked(installed(
        grid_power_over_http_bytes(),
        soc_over_http_bytes(),
    ));
    r.m.factory_reset(0);
    r.flush();
    assert!(r.m.reset_complete());
    let m = load(&r.flash);
    assert_eq!(m.mqtt().measurements.http_inputs, 0);
    assert_eq!(m.vehicle().http_inputs, 0);
}

proptest! {
    /// Any topics and any mask: read when no reading has both sources and no bit is unknown, as
    /// staged and as decoded, and then written back as it was.
    #[test]
    fn a_reading_never_has_two_sources(
        mqtt_topics in any::<u8>(), mqtt_mask in any::<u8>(),
        vehicle_topics in 0u8..16, vehicle_mask in any::<u8>(),
    ) {
        let names: [String; 8] =
            core::array::from_fn(|n| if mqtt_topics & (1 << n) == 0 { String::new() } else { format!("m/{n}") });
        let mut fields = MqttFields::BASIC;
        fields.topics = core::array::from_fn(|n| names[n].as_str());
        fields.limit_topic = &names[5];
        let record = mqtt_full_bytes(&fields, &names[6], &names[7], [false; 2]);
        let bytes = with_http_inputs(&record, mqtt_mask);
        let read = decode_mqtt(&bytes);
        prop_assert_eq!(read.is_ok(), mqtt_topics & mqtt_mask == 0);
        let mut m = load(&basic_unit());
        m.image_confirmed();
        let measurements = MqttMeasurements {
            grid_power_topic: topic(&names[0]),
            grid_current_l1_topic: topic(&names[1]),
            grid_current_l2_topic: topic(&names[2]),
            grid_current_l3_topic: topic(&names[3]),
            grid_voltage_topic: topic(&names[4]),
            grid_power_limit_topic: topic(&names[5]),
            battery_power_topic: topic(&names[6]),
            solar_power_topic: topic(&names[7]),
            use_retained: false,
            http_inputs: mqtt_mask,
            overrun: OverrunSignal::default(),
        };
        prop_assert_eq!(stage(&mut m, measurements).is_ok(), read.is_ok());
        if let Ok(settings) = read {
            let written = encode(&Record::Mqtt(settings)).expect("fits");
            let expected = if mqtt_mask == 0 { &record } else { &bytes };
            prop_assert_eq!(&written[..], &expected[..]);
        }

        let topics = core::array::from_fn(|n| if vehicle_topics & (1 << n) == 0 { "" } else { CAR[n] });
        let record = vehicle_bytes(topics, 0);
        let bytes = with_http_inputs(&record, vehicle_mask);
        let read = decode_vehicle(&bytes);
        prop_assert_eq!(read.is_ok(), vehicle_mask < 16 && vehicle_topics & vehicle_mask == 0);
        if let Ok(settings) = read {
            let written = encode(&Record::Vehicle(settings)).expect("fits");
            let expected = if vehicle_mask == 0 { &record } else { &bytes };
            prop_assert_eq!(&written[..], &expected[..]);
        }
    }
}
