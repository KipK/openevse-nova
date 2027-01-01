//! The two parts of the MQTT record through the map (change `m2-measurements-page`, task 1.3): a
//! power cut during a store of either leaves both parts of before, or both of after. L1, on
//! `RamFlash`. The same for the vehicle record (change `m3-vehicle-data`, task 2.2).
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{
    decode_mqtt, decode_vehicle, encode, validate_mqtt, validate_vehicle, ConfigManager, MqttInput,
    MqttMeasurementsInput, MqttSettings, Op, Record, RecordKey, Step, VehicleInput,
    VehicleSettings, NVS_SECTOR_SIZE,
};
use nvs_map::{RamFlash, RecordMap};

const LEN: usize = 5 * NVS_SECTOR_SIZE;

type Map = RecordMap<RamFlash<Vec<u8>>>;

fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("RamFlash never pends"),
    }
}

fn map_on(bytes: Vec<u8>) -> Map {
    RecordMap::new(RamFlash::new(bytes), 0..LEN as u32).unwrap()
}

fn settings(host: &str, power_topic: &str) -> MqttSettings {
    validate_mqtt(
        &MqttInput {
            enabled: true,
            host,
            port: 1883,
            protocol: "5",
            client_id: "nova",
            user: "",
            password: "",
            base_topic: "nova/bench",
            tls: false,
            home_assistant: false,
            accept_commands: false,
            measurements: MqttMeasurementsInput {
                grid_power_topic: power_topic,
                grid_voltage_topic: "meter/volts",
                ..Default::default()
            },
        },
        [1, 2, 3],
    )
    .expect("valid")
}

/// The bytes the manager writes for one store of (one part of) the `stored` record over `before`.
fn staged(stored: RecordKey, before: &[u8], stage: impl FnOnce(&mut ConfigManager)) -> Vec<u8> {
    let mut manager = ConfigManager::load(&[(stored, before)], [1, 2, 3]);
    manager.image_confirmed();
    stage(&mut manager);
    match manager.poll_write(0) {
        Some(Step::Run(Op::Write { key, bytes })) if key == stored => bytes.to_vec(),
        other => panic!("a write of {stored:?}, not {other:?}"),
    }
}

/// The `stored` record a reboot on `image` reads.
fn reboot(stored: RecordKey, image: &[u8]) -> Vec<u8> {
    let mut map = map_on(image.to_vec());
    let mut seen = None;
    block_on(map.load(|k, b| {
        if k == stored {
            seen = Some(b.to_vec());
        }
    }))
    .expect("loads");
    assert!(!map.is_read_only(), "a power cut latched");
    seen.expect("the record is there")
}

/// Cuts the store of `after` over `image` at every byte offset.
fn cut_everywhere(key: RecordKey, image: &[u8], before: &[u8], after: &[u8]) {
    let (mut old, mut new) = (0, 0);
    for cut in 0.. {
        let mut map = map_on(image.to_vec());
        map.flash().cut_after = Some(cut);
        let stored = block_on(map.store(key, after)).is_ok();
        let read = reboot(key, map.flash().bytes());
        if read == before {
            old += 1;
        } else {
            assert_eq!(read, after, "cut after {cut} B");
            new += 1;
        }
        if stored {
            assert_eq!(read, after, "cut after {cut} B");
            break;
        }
    }
    assert!(old > 0 && new > 0);
}

/// Cuts the store of each of `afters` over `before` at every byte offset, on a fresh map and on one
/// whose store collects a page, so erases are cut too.
fn cut_on_fresh_and_collecting_maps(key: RecordKey, before: &[u8], afters: &[&[u8]]) {
    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(key, before)).unwrap();
    let fresh = map.flash().bytes().to_vec();
    let mut collecting = |after: &[u8]| loop {
        let image = map.flash().bytes().to_vec();
        let mut probe = map_on(image.clone());
        block_on(probe.store(key, after)).unwrap();
        if probe.flash().stats().erases > 0 {
            break image;
        }
        block_on(map.store(key, before)).unwrap();
    };
    for after in afters {
        cut_everywhere(key, &fresh, before, after);
        cut_everywhere(key, &collecting(after), before, after);
    }
}

#[test]
fn scenario_power_cut_during_a_store() {
    let before = encode(&Record::Mqtt(settings("old.lan", "meter/old")))
        .expect("fits")
        .to_vec();
    let next = settings("new.lan", "meter/new");
    let connection = staged(RecordKey::Mqtt, &before, |m| {
        m.stage_mqtt_connection(next.clone()).expect("staged")
    });
    let measurements = staged(RecordKey::Mqtt, &before, |m| {
        m.stage_mqtt_measurements(next.measurements.clone())
            .expect("staged")
    });
    let parts = |bytes: &[u8]| {
        let m = decode_mqtt(bytes).expect("decodes");
        (
            m.host.to_string(),
            m.measurements.grid_power_topic.to_string(),
        )
    };
    assert_eq!(parts(&connection), ("new.lan".into(), "meter/old".into()));
    assert_eq!(parts(&measurements), ("old.lan".into(), "meter/new".into()));

    cut_on_fresh_and_collecting_maps(RecordKey::Mqtt, &before, &[&connection, &measurements]);
}

fn vehicle(soc_topic: &str, range_topic: &str, range_unit: &str) -> VehicleSettings {
    validate_vehicle(&VehicleInput {
        soc_topic,
        range_topic,
        range_unit,
        charge_time_left_topic: "",
        charge_limit_topic: "",
    })
    .expect("valid")
}

/// Config spec "Power cut" (m3-vehicle-data): the topics and the unit of
/// before, or those of after, never a mix.
#[test]
fn scenario_power_cut_during_a_store_of_the_vehicle_topics() {
    let before = encode(&Record::Vehicle(vehicle("old/soc", "old/range", "km")))
        .expect("fits")
        .to_vec();
    let next = vehicle("new/car/soc", "new/car/range", "mi");
    let after = staged(RecordKey::Vehicle, &before, |m| {
        m.stage_vehicle(next.clone()).expect("staged")
    });
    assert_eq!(decode_vehicle(&after), Ok(next));
    cut_on_fresh_and_collecting_maps(RecordKey::Vehicle, &before, &[&after]);
}

/// Config spec "Interrupted switch" (m3-http-inputs): from a topic to HTTP and back, the record of
/// before or that of after, and never both sources for one reading.
#[test]
fn scenario_interrupted_switch() {
    let over_mqtt = settings("broker.lan", "meter/power");
    let mut over_http = over_mqtt.clone();
    over_http.measurements.grid_power_topic.clear();
    over_http.measurements.http_inputs = 0b1;
    let records = [&over_mqtt, &over_http].map(|s| encode(&Record::Mqtt(s.clone())).expect("fits"));
    for (from, to, settings) in [(0, 1, &over_http), (1, 0, &over_mqtt)] {
        let after = staged(RecordKey::Mqtt, &records[from], |m| {
            m.stage_mqtt_measurements(settings.measurements.clone())
                .expect("staged")
        });
        assert_eq!(after, records[to][..]);
        cut_on_fresh_and_collecting_maps(RecordKey::Mqtt, &records[from], &[&after]);
    }

    let over_mqtt = vehicle("car/soc", "car/range", "km");
    let mut over_http = over_mqtt.clone();
    over_http.soc_topic.clear();
    over_http.http_inputs = 0b1;
    let before = encode(&Record::Vehicle(over_mqtt)).expect("fits");
    let after = staged(RecordKey::Vehicle, &before, |m| {
        m.stage_vehicle(over_http.clone()).expect("staged")
    });
    assert_eq!(decode_vehicle(&after), Ok(over_http));
    cut_on_fresh_and_collecting_maps(RecordKey::Vehicle, &before, &[&after]);
}

/// Config spec "Power cut during the store" (m5-overrun-signal): storing the signal, a version of
/// its own, and clearing it, the record of before or that of after.
#[test]
fn scenario_power_cut_during_a_store_of_the_overrun_signal() {
    let without = settings("broker.lan", "meter/power");
    let mut with = without.clone();
    with.measurements.overrun.topic = "meter/overrun".try_into().expect("fits");
    with.measurements.overrun.delay_s = 20;
    let records = [&without, &with].map(|s| encode(&Record::Mqtt(s.clone())).expect("fits"));
    assert_eq!((records[0][1], records[1][1]), (0x80, 0x82));
    for (from, to, settings) in [(0, 1, &with), (1, 0, &without)] {
        let after = staged(RecordKey::Mqtt, &records[from], |m| {
            m.stage_mqtt_measurements(settings.measurements.clone())
                .expect("staged")
        });
        assert_eq!(after, records[to][..]);
        cut_on_fresh_and_collecting_maps(RecordKey::Mqtt, &records[from], &[&after]);
    }
}
