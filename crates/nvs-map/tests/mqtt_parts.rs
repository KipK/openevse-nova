//! The two parts of the MQTT record through the map (change `m2-measurements-page`, task 1.3): a
//! power cut during a store of either leaves both parts of before, or both of after. L1, on
//! `RamFlash`.
use core::future::Future;
use core::pin::pin;
use core::task::{Context, Poll, Waker};

use config::{
    decode_mqtt, encode, validate_mqtt, ConfigManager, MqttInput, MqttMeasurementsInput,
    MqttSettings, Op, Record, RecordKey, Step, NVS_SECTOR_SIZE,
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

/// The bytes the manager writes for one store of one part over `before`.
fn staged(before: &[u8], stage: impl FnOnce(&mut ConfigManager)) -> Vec<u8> {
    let mut manager = ConfigManager::load(&[(RecordKey::Mqtt, before)], [1, 2, 3]);
    manager.image_confirmed();
    stage(&mut manager);
    match manager.poll_write(0) {
        Some(Step::Run(Op::Write {
            key: RecordKey::Mqtt,
            bytes,
        })) => bytes.to_vec(),
        other => panic!("an MQTT write, not {other:?}"),
    }
}

/// The MQTT record a reboot on `image` reads.
fn reboot(image: &[u8]) -> Vec<u8> {
    let mut map = map_on(image.to_vec());
    let mut seen = None;
    block_on(map.load(|k, b| {
        if k == RecordKey::Mqtt {
            seen = Some(b.to_vec());
        }
    }))
    .expect("loads");
    assert!(!map.is_read_only(), "a power cut latched");
    seen.expect("the MQTT record is there")
}

/// Cuts the store of `after` over `image` at every byte offset.
fn cut_everywhere(image: &[u8], before: &[u8], after: &[u8]) {
    let (mut old, mut new) = (0, 0);
    for cut in 0.. {
        let mut map = map_on(image.to_vec());
        map.flash().cut_after = Some(cut);
        let stored = block_on(map.store(RecordKey::Mqtt, after)).is_ok();
        let read = reboot(map.flash().bytes());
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

#[test]
fn scenario_power_cut_during_a_store() {
    let before = encode(&Record::Mqtt(settings("old.lan", "meter/old")))
        .expect("fits")
        .to_vec();
    let next = settings("new.lan", "meter/new");
    let connection = staged(&before, |m| {
        m.stage_mqtt_connection(next.clone()).expect("staged")
    });
    let measurements = staged(&before, |m| {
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

    let mut map = map_on(vec![0xFF; LEN]);
    block_on(map.store(RecordKey::Mqtt, &before)).unwrap();
    let fresh = map.flash().bytes().to_vec();
    // A map whose next store of `after` collects a page, so erases are cut too.
    let mut collecting = |after: &[u8]| loop {
        let image = map.flash().bytes().to_vec();
        let mut probe = map_on(image.clone());
        block_on(probe.store(RecordKey::Mqtt, after)).unwrap();
        if probe.flash().stats().erases > 0 {
            break image;
        }
        block_on(map.store(RecordKey::Mqtt, &before)).unwrap();
    };
    for after in [&connection, &measurements] {
        cut_everywhere(&fresh, &before, after);
        cut_everywhere(&collecting(after), &before, after);
    }
}
