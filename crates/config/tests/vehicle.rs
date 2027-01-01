//! The vehicle record and the session limit by what the car says (change `m3-vehicle-data`, spec
//! `config`, design D5). L1.
//!
//! Oracles: records are built by the independent builders of `common`; the manager is driven over a
//! `BTreeMap` flash, and for a limit against a real `Charger` told by the messages of its car.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
mod common;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{flash::Stored, ChargerHarness};
use common::rig::{damaged, load, unit, Flash, Rig};
use common::*;
use config::{
    decode, decode_user_record, decode_vehicle, encode, validate_mqtt, validate_vehicle,
    Completion, DecodeError, FieldError, MqttInput, MqttMeasurements, MqttMeasurementsInput,
    MqttSettings, MqttTopic, Op, OpResult, Record, RecordKey, RecordStatus, StageError, Step,
    UserRecord, VehicleInput, VehicleSettings, LIMIT_WRITE_DELAY_MS, RESET_ORDER,
};
use evse_core::charger::{Command, LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings};
use evse_core::constraints::Gate;
use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::schedule::{Schedule, Slot, Slots};
use link_support::FakeController;
use proptest::prelude::*;

const TOPICS: [&str; 4] = [
    "home/car/soc",
    "home/car/range",
    "home/car/time_left",
    "home/car/charge_limit",
];

fn vehicle(topics: [&str; 4], unit: &str) -> VehicleSettings {
    let [soc, range, time_left, limit] = topics;
    validate_vehicle(&VehicleInput {
        soc_topic: soc,
        range_topic: range,
        range_unit: unit,
        charge_time_left_topic: time_left,
        charge_limit_topic: limit,
    })
    .expect("valid")
}

/// Only the topic of the state of charge.
fn soc_on(topic: &str) -> VehicleSettings {
    vehicle([topic, "", "", ""], "km")
}

fn installed() -> Flash {
    let mut flash = unit(&installer_bytes(32_000));
    flash.insert(7, mqtt_bytes(&MqttFields::BASIC));
    flash
}

fn with_vehicle(topics: [&str; 4]) -> Flash {
    let mut flash = installed();
    flash.insert(8, vehicle_bytes(topics, 0));
    flash
}

/// The connection of another broker, under `base_topic`.
fn connection(base_topic: &str) -> MqttSettings {
    validate_mqtt(
        &MqttInput {
            enabled: true,
            host: "192.168.1.9",
            port: 1883,
            protocol: "5",
            client_id: "garage",
            user: "",
            password: "",
            base_topic,
            tls: false,
            home_assistant: false,
            accept_commands: false,
            measurements: MqttMeasurementsInput::default(),
        },
        common::rig::DEVICE_ID,
    )
    .expect("valid")
}

fn topic(t: &str) -> MqttTopic {
    t.try_into().expect("fits")
}

/// One measurement, on this topic.
fn measured(solar_power: &str) -> MqttMeasurements {
    MqttMeasurements {
        solar_power_topic: topic(solar_power),
        ..MqttMeasurements::default()
    }
}

fn refused_field(refusal: Result<(), StageError>) -> &'static str {
    match refusal {
        Err(StageError::Invalid(FieldError { field, .. })) => field,
        other => panic!("not refused for a field: {other:?}"),
    }
}

// ---- 2.1 the record ----

#[test]
fn the_vehicle_record_has_the_expected_bytes() {
    for (unit, name) in [(0, "km"), (1, "mi")] {
        let settings = vehicle(TOPICS, name);
        let bytes = encode(&Record::Vehicle(settings.clone())).expect("fits");
        assert_eq!(bytes.as_slice(), vehicle_bytes(TOPICS, unit));
        assert_eq!(decode_vehicle(&bytes), Ok(settings));
    }
    let golden = decode_vehicle(&golden("vehicle_80.bin")).expect("readable");
    assert_eq!(golden, vehicle(TOPICS, "mi"));
    // Without a topic, in km: what an absent record gives.
    let none = encode(&Record::Vehicle(VehicleSettings::default())).expect("fits");
    assert_eq!(none.as_slice(), vehicle_bytes([""; 4], 0));
}

#[test]
fn the_topics_are_in_the_order_of_the_quantities() {
    let v = vehicle(TOPICS, "km");
    assert_eq!(v.topics().map(|(_, topic)| topic), TOPICS);
    let quantities = [
        ("soc_topic", Quantity::VehicleSoc),
        ("range_topic", Quantity::VehicleRange),
        ("charge_time_left_topic", Quantity::VehicleChargeTimeLeft),
        ("charge_limit_topic", Quantity::VehicleChargeLimit),
    ];
    assert_eq!(v.topics().map(|(name, _)| name), quantities.map(|q| q.0));
    assert_eq!(Quantity::VEHICLE, quantities.map(|q| q.1));
}

#[test]
fn a_topic_follows_the_rules_of_a_measurement_topic() {
    let ok = VehicleInput {
        soc_topic: "car/soc",
        range_unit: "km",
        ..VehicleInput::default()
    };
    let long = "t".repeat(53);
    for topic in ["a/+", "a/#", "$SYS/soc", "/soc", "soc/", "a\0", &long] {
        let refused = VehicleInput {
            charge_limit_topic: topic,
            ..ok
        };
        let field = validate_vehicle(&refused).expect_err("refused").field;
        assert_eq!(field, "charge_limit_topic", "{topic:?}");
    }
    let twice = VehicleInput {
        range_topic: "car/soc",
        ..ok
    };
    assert_eq!(validate_vehicle(&twice).unwrap_err().field, "range_topic");
    for unit in ["", "Km", "miles"] {
        let refused = VehicleInput {
            range_unit: unit,
            ..ok
        };
        assert_eq!(validate_vehicle(&refused).unwrap_err().field, "range_unit");
    }
}

#[test]
fn scenario_longest_topics() {
    let topics = ["a", "b", "c", "d"].map(|t| t.repeat(52));
    let settings = vehicle(topics.each_ref().map(String::as_str), "mi");
    let mut r = Rig::marked(installed());
    r.m.stage_vehicle(settings.clone()).expect("staged");
    r.flush();
    assert_eq!(r.completions, [Completion::VehicleStored]);
    let after = load(&r.flash);
    assert_eq!(after.vehicle(), &settings);
    assert_eq!(after.boot_status(RecordKey::Vehicle), RecordStatus::Loaded);
}

#[test]
fn scenario_unreadable_record() {
    let stored = load(&with_vehicle(TOPICS));
    let good = vehicle_bytes(TOPICS, 0);
    for bytes in [
        damaged(good.clone()),
        vehicle_bytes(TOPICS, 2),
        vehicle_bytes(["car/#", "", "", ""], 0),
        envelope(8, 0x82, payload_of(&good)),
    ] {
        let mut flash = installed();
        flash.insert(8, bytes);
        let m = load(&flash);
        assert!(matches!(
            m.boot_status(RecordKey::Vehicle),
            RecordStatus::Unreadable(_)
        ));
        assert_eq!(m.vehicle(), &VehicleSettings::default());
        // The rest is as with the record, and nothing is told but a line of the log.
        assert_eq!(m.mqtt(), stored.mqtt());
        assert_eq!(m.boot_settings(), stored.boot_settings());
        assert_eq!(m.warnings(), stored.warnings());
    }
    assert!(!RecordKey::Vehicle.gates_image_mark());
    let absent = load(&installed());
    assert_eq!(absent.boot_status(RecordKey::Vehicle), RecordStatus::Absent);
    assert_eq!(absent.vehicle(), &VehicleSettings::default());
}

// ---- 2.1 the limit ----

fn user_with(mode: Mode, limit: Option<SessionLimit>) -> UserRecord {
    UserRecord {
        settings: UserSettings {
            mode,
            permanent_ma: 16_000,
            temporary: None,
        },
        limit,
        schedule: Schedule::default(),
        start_given: false,
    }
}

#[test]
fn a_vehicle_limit_is_the_entry_1_of_the_user_record() {
    for (kind, value, target) in [
        (0, LimitValue::SocPct(80), 80),
        (1, LimitValue::RangeKm(300), 300),
        (2, LimitValue::RangeMi(1_000), 1_000),
    ] {
        for (reached, with_car) in [(false, false), (true, true), (false, true), (true, false)] {
            let record = user_with(
                Mode::Off,
                Some(SessionLimit {
                    value,
                    from: u32::from(with_car),
                    reached,
                }),
            );
            let bytes = encode(&Record::User(record)).expect("valid");
            let entry = car_limit_entry((kind, target, reached, with_car));
            let expected = with_entries(&user_bytes(true, 16_000, None), &entry);
            assert_eq!(bytes.as_slice(), expected);
            assert_eq!(decode_user_record(&bytes), Ok(record));
        }
    }
}

#[test]
fn an_invalid_vehicle_limit_makes_the_user_record_unreadable() {
    for fixed in [false, true] {
        let user = if fixed {
            user_limit_bytes(1, 16_000, (1, 10_000, 0, false))
        } else {
            user_bytes(true, 16_000, None)
        };
        for (kind, target) in [(0, 0), (0, 101), (1, 9), (1, 1_001), (2, 9), (2, 1_001)] {
            let bytes = with_entries(&user, &car_limit_entry((kind, target, false, false)));
            assert!(
                matches!(decode_user_record(&bytes), Err(DecodeError::Invalid(_))),
                "{kind} {target}"
            );
        }
        // An unknown kind, a byte too many.
        let unknown = with_entries(&user, &car_limit_entry((3, 80, false, false)));
        let longer = with_entries(&user, &entry(1, &[1, 0, 80, 0, 0, 0]));
        for bytes in [unknown, longer] {
            assert_eq!(decode_user_record(&bytes), Err(DecodeError::Payload));
        }
    }
}

/// The encoder itself, whoever calls it: without the options, never without the Off.
#[test]
fn an_invalid_vehicle_limit_does_not_block_an_off() {
    for value in [
        LimitValue::SocPct(0),
        LimitValue::SocPct(101),
        LimitValue::RangeKm(1_001),
        LimitValue::RangeMi(9),
    ] {
        let invalid = SessionLimit {
            value,
            from: 1,
            reached: false,
        };
        let bytes = encode(&Record::User(user_with(Mode::Off, Some(invalid)))).expect("the Off");
        assert_eq!(
            bytes.as_slice(),
            user_bytes(true, 16_000, None),
            "{value:?}"
        );
        assert_eq!(decode_user_record(&bytes), Ok(user_with(Mode::Off, None)));
    }
    // What is wrong in the fixed part is still refused: nothing else could be stored of it.
    let invalid = SessionLimit {
        value: LimitValue::EnergyWh(0),
        from: 0,
        reached: false,
    };
    assert!(encode(&Record::User(user_with(Mode::Off, Some(invalid)))).is_err());
}

/// The fixed one is the later: an older image may have added it, and keeps no entry when it writes.
#[test]
fn with_two_valid_limits_the_fixed_one_is_read() {
    let user = user_limit_bytes(1, 16_000, (1, 10_000, 500, true));
    let both = with_entries(&user, &car_limit_entry((0, 80, false, true)));
    let read = decode_user_record(&both).expect("readable");
    let fixed = SessionLimit {
        value: LimitValue::EnergyWh(10_000),
        from: 500,
        reached: true,
    };
    assert_eq!(read, user_with(Mode::Off, Some(fixed)));
    assert_eq!(encode(&Record::User(read)).expect("valid").as_slice(), user);
}

/// An image that does not know the entry reads the record without it, and its next write drops it:
/// the charge goes on without a limit, and nothing else is lost.
#[test]
fn an_older_image_drops_the_vehicle_limit_only() {
    let user = user_bytes(true, 16_000, None);
    let bytes = with_entries(&user, &car_limit_entry((0, 80, true, true)));
    // The fixed part is the one of a record without a limit.
    assert!(payload_of(&bytes).starts_with(payload_of(&user)));
    let after = decode_user_record(&user).expect("readable");
    assert_eq!(after, user_with(Mode::Off, None));
    // An entry that this image does not know shows the same rule here.
    let unknown = [car_limit_entry((0, 80, true, true)), entry(4, &[1])].concat();
    let read = decode(RecordKey::User, &with_entries(&user, &unknown)).expect("readable");
    assert_eq!(encode(&read).expect("valid").as_slice(), bytes);
}

// ---- 2.3 the manager ----

#[test]
fn scenario_topics_too_early() {
    for flash in [installed(), with_vehicle(TOPICS)] {
        let mut r = Rig::boot(flash.clone());
        assert_eq!(
            r.m.stage_vehicle(soc_on("car/soc")),
            Err(StageError::ImageNotConfirmed)
        );
        r.flush();
        r.m.image_confirmed();
        r.flush();
        assert!(r.ops.is_empty() && r.m.next_deadline_ms().is_none());
        assert_eq!(r.flash, flash);
    }
}

#[test]
fn stored_topics_apply_when_the_store_ends() {
    let mut r = Rig::marked(installed());
    let next = vehicle(TOPICS, "mi");
    r.m.stage_vehicle(next.clone()).expect("staged");
    assert_eq!(r.m.next_deadline_ms(), Some(0));
    let op = r.start();
    assert_eq!(op.key(), RecordKey::Vehicle);
    assert_eq!(r.m.vehicle(), &VehicleSettings::default());
    let mqtt = r.m.mqtt().clone();
    r.complete(&op);
    assert_eq!(r.completions, [Completion::VehicleStored]);
    assert_eq!(r.m.vehicle(), &next);
    assert_eq!(r.m.mqtt(), &mqtt);
}

#[test]
fn a_failed_store_changes_nothing_and_is_not_retried() {
    let mut r = Rig::marked(with_vehicle(TOPICS));
    r.m.stage_vehicle(soc_on("car/other")).expect("staged");
    let op = r.start();
    assert_eq!(
        r.m.done(0, op.key(), OpResult::unlatched(false)),
        Some(Completion::VehicleRefused)
    );
    assert_eq!(r.m.vehicle(), &vehicle(TOPICS, "km"));
    assert!(r.m.poll_write(1_000_000).is_none());
    assert!(r.m.next_deadline_ms().is_none());
    r.m.stage_vehicle(soc_on("car/other")).expect("free again");
}

#[test]
fn scenario_topic_already_used_by_a_measurement() {
    let mut r = Rig::marked(installed());
    r.m.stage_mqtt_measurements(measured("home/solar"))
        .expect("staged");
    r.flush();
    let writes = r.ops.len();
    let refusal = r.m.stage_vehicle(soc_on("home/solar"));
    assert_eq!(refused_field(refusal), "soc_topic");
    let last = vehicle(["car/soc", "", "", "home/solar"], "km");
    assert_eq!(refused_field(r.m.stage_vehicle(last)), "charge_limit_topic");
    r.flush();
    assert_eq!(r.ops.len(), writes);
}

#[test]
fn scenario_measurement_on_a_vehicle_topic() {
    let mut r = Rig::marked(with_vehicle(TOPICS));
    let refusal = r.m.stage_mqtt_measurements(measured(TOPICS[1]));
    assert_eq!(refused_field(refusal), "solar_power_topic");
    r.flush();
    assert!(r.ops.is_empty());
}

#[test]
fn scenario_novas_own_topic() {
    // The base topic of the stored connection is `nova/010203`.
    let mut r = Rig::marked(installed());
    let refusal = r.m.stage_vehicle(soc_on("nova/010203/vehicle_soc_pct"));
    assert_eq!(refused_field(refusal), "soc_topic");
    let own = "nova/a/vehicle_soc_pct";
    r.m.stage_vehicle(soc_on(own)).expect("another charger");
    r.flush();
    let writes = r.ops.len();
    let refusal = r.m.stage_mqtt_connection(connection("nova/a"));
    assert_eq!(refused_field(refusal), "base_topic");
    // Not under it: only the same first letters.
    r.m.stage_mqtt_connection(connection("nova/a/vehicle"))
        .expect("staged");
    r.flush();
    assert_eq!(r.ops.len(), writes + 1);
}

/// The settings that a store asks for, in either record.
type StageOne = fn(&mut Rig) -> Result<(), StageError>;

#[test]
fn scenario_two_stores_at_once() {
    let vehicle_store: StageOne = |r| r.m.stage_vehicle(soc_on("home/new"));
    let stores: [(StageOne, StageOne); 4] = [
        (vehicle_store, |r| {
            r.m.stage_mqtt_measurements(measured("home/new"))
        }),
        (
            |r| r.m.stage_mqtt_measurements(measured("home/new")),
            vehicle_store,
        ),
        (vehicle_store, |r| {
            r.m.stage_mqtt_connection(connection("home"))
        }),
        (
            |r| r.m.stage_mqtt_connection(connection("home")),
            vehicle_store,
        ),
    ];
    for (n, (first, second)) in stores.into_iter().enumerate() {
        let mut r = Rig::marked(installed());
        first(&mut r).expect("staged");
        assert_eq!(second(&mut r), Err(StageError::Busy), "{n}: queued");
        let op = r.start();
        assert_eq!(second(&mut r), Err(StageError::Busy), "{n}: in flight");
        r.complete(&op);
        // Then the topic of the first is known, and the second is refused for good.
        refused_field(second(&mut r));
        r.flush();
        assert_eq!(r.ops.len(), 1, "{n}");
    }
}

#[test]
fn the_reset_erases_the_vehicle_topics_after_mqtt() {
    let mut r = Rig::marked(with_vehicle(TOPICS));
    r.m.factory_reset(0);
    r.flush();
    assert!(r.m.reset_complete());
    let pos = |k| RESET_ORDER.iter().position(|r| *r == k).expect("listed");
    assert_eq!(pos(RecordKey::Vehicle), pos(RecordKey::Mqtt) + 1);
    assert_eq!(r.ops[1..], RESET_ORDER);
    assert!(r.flash.is_empty());
    assert_eq!(load(&r.flash).vehicle(), &VehicleSettings::default());
}

#[test]
fn a_reset_refuses_a_vehicle_store_that_waits_and_drops_one_being_written() {
    for in_flight in [false, true] {
        let mut r = Rig::marked(with_vehicle(TOPICS));
        r.m.stage_vehicle(soc_on("car/other")).expect("staged");
        let op = in_flight.then(|| r.start());
        r.m.factory_reset(0);
        assert_eq!(
            r.m.stage_vehicle(soc_on("car/other")),
            Err(StageError::Resetting)
        );
        if let Some(op) = op {
            r.complete(&op);
        }
        r.flush();
        let ended =
            |c: &&Completion| matches!(c, Completion::VehicleStored | Completion::VehicleRefused);
        let ends: Vec<_> = r.completions.iter().filter(ended).collect();
        assert_eq!(ends, [&Completion::VehicleRefused], "{in_flight}");
        assert_eq!(r.m.vehicle(), &vehicle(TOPICS, "km"), "never applied");
        assert!(r.m.reset_complete() && r.flash.is_empty());
        let written = r.ops.iter().filter(|k| **k == RecordKey::Vehicle).count();
        assert_eq!(written, 1 + usize::from(in_flight), "the erase last");
    }
}

/// One store, of either record: from a few topics that meet each other and the base topics.
#[derive(Clone, Debug)]
enum Store {
    Vehicle([usize; 4]),
    Measurements([usize; 3]),
    Connection(usize),
    Restart,
}

const MET: [&str; 7] = [
    "",
    "home/a",
    "home/b",
    "home/car/a",
    "nova/a/soc",
    "nova/ab",
    "nova/010203/x",
];
const BASES: [&str; 5] = ["home", "home/car", "nova/a", "nova/010203", "nova/ab"];

fn store() -> impl Strategy<Value = Store> {
    let which = || 0..MET.len();
    prop_oneof![
        3 => [which(), which(), which(), which()].prop_map(Store::Vehicle),
        3 => [which(), which(), which()].prop_map(Store::Measurements),
        2 => (0..BASES.len()).prop_map(Store::Connection),
        1 => Just(Store::Restart),
    ]
}

/// I5, stated on what is read: set topics of both records, and the base topic.
fn own_or_twice(m: &MqttSettings, v: &VehicleSettings) -> bool {
    let measurements = m.topics();
    let read: Vec<&str> = (measurements.iter().map(|(_, t)| *t))
        .chain(v.topics().map(|(_, t)| t))
        .filter(|t| !t.is_empty())
        .collect();
    let base = format!("{}/", m.base_topic);
    let twice = |t: &&str| read.iter().filter(|o| *o == t).count() > 1;
    read.iter().any(|t| t.starts_with(&base) || twice(t))
}

proptest! {
    /// I5, whatever the order of the stores; and a store is refused only when it would break it.
    #[test]
    fn i5_no_topic_is_novas_own_or_read_twice(
        stores in prop::collection::vec(store(), 1..12),
    ) {
        let mut r = Rig::marked(installed());
        for store in stores {
            let (mut mqtt, mut car) = (r.m.mqtt().clone(), r.m.vehicle().clone());
            let staged = match store {
                Store::Vehicle(topics) => {
                    let [soc, range, time_left, limit] = topics.map(|t| MET[t]);
                    car = VehicleSettings {
                        soc_topic: topic(soc),
                        range_topic: topic(range),
                        range_unit: RangeUnit::Km,
                        charge_time_left_topic: topic(time_left),
                        charge_limit_topic: topic(limit),
                        http_inputs: 0,
                    };
                    r.m.stage_vehicle(car.clone())
                }
                Store::Measurements(topics) => {
                    let [power, voltage, battery] = topics.map(|t| MET[t]);
                    mqtt.measurements = MqttMeasurements {
                        grid_power_topic: topic(power),
                        grid_voltage_topic: topic(voltage),
                        battery_power_topic: topic(battery),
                        ..MqttMeasurements::default()
                    };
                    r.m.stage_mqtt_measurements(mqtt.measurements.clone())
                }
                Store::Connection(base) => {
                    mqtt = MqttSettings {
                        measurements: mqtt.measurements,
                        ..connection(BASES[base])
                    };
                    r.m.stage_mqtt_connection(connection(BASES[base]))
                }
                Store::Restart => {
                    r = Rig::marked(r.flash);
                    Ok(())
                }
            };
            prop_assert_eq!(staged.is_err(), own_or_twice(&mqtt, &car), "{:?}", staged);
            r.flush();
            prop_assert!(!own_or_twice(r.m.mqtt(), r.m.vehicle()));
            if staged.is_ok() {
                prop_assert_eq!((r.m.mqtt(), r.m.vehicle()), (&mqtt, &car));
            }
        }
    }
}

// ---- a limit, against the charger ----

/// Nova and its charger, a car charging; the flash writer runs after each step.
struct Nova {
    rig: Rig,
    h: ChargerHarness,
    /// Times of the user writes.
    writes: Vec<u64>,
}

impl Nova {
    fn boot(flash: Flash, mut ctl: FakeController, now: u64) -> Nova {
        let rig = Rig::marked(flash);
        ctl.tick(now);
        let mut h = ChargerHarness::new(rig.m.charger_config(), rig.m.boot_settings(), ctl);
        h.now = now;
        h.stored = Stored {
            meter: rig.m.boot_session(),
            limit: rig.m.boot_session_limit(),
        };
        h.restart_nova(rig.m.boot_settings());
        h.start();
        let mut n = Nova {
            rig,
            h,
            writes: Vec::new(),
        };
        n.flush();
        n
    }

    fn charging() -> Nova {
        let mut ctl = FakeController::charging_v9();
        ctl.ev_flag = true;
        let mut n = Nova::boot(installed(), ctl, 0);
        n.advance(10_000);
        n
    }

    fn power_cut(self) -> Nova {
        Nova::boot(self.rig.flash, self.h.ctl, self.h.now)
    }

    fn limit(&self) -> Option<SessionLimit> {
        self.h.ch.session_limit().map(|v| v.limit)
    }

    fn flush(&mut self) {
        let now = self.h.now;
        let state = self.h.ch.state(now);
        let m = &mut self.rig.m;
        m.observe_user(
            now,
            &state.settings,
            self.h.ch.session_limit().map(|v| v.limit),
            false,
        );
        let _ = m.observe_energy(now, now, &state.energy, None);
        self.rig.now = now;
        let before = self.rig.ops.len();
        self.rig.flush();
        let users = |k: &&RecordKey| **k == RecordKey::User;
        let stored = self.rig.ops[before..].iter().filter(users).count();
        self.writes.extend(std::iter::repeat_n(now, stored));
    }

    fn advance(&mut self, ms: u64) {
        let end = self.h.now + ms;
        while self.h.now < end {
            let step = (end - self.h.now).min(100);
            self.h.advance(step);
            self.flush();
        }
    }

    fn command(&mut self, cmd: Command) {
        self.h.command(cmd).expect("command accepted");
        self.flush();
    }

    /// A live message of the car, taken by the next turn.
    fn car_tells(&mut self, quantity: Quantity, payload: &str) {
        self.advance(1);
        let now = self.h.now;
        self.h.vehicle.tells(quantity, payload, false, now);
        self.advance(1_000);
    }

    fn unplug(&mut self) {
        self.h.ctl.awake_state = 0x01;
        let at = self.h.ctl.wake_by_itself(self.h.now);
        self.h.inject(&at);
        self.advance(15_000);
    }

    fn stopped_by_the_limit(&self) -> bool {
        self.h
            .ch
            .state(self.h.now)
            .closed
            .contains(Gate::SessionLimit)
    }
}

#[test]
fn scenario_whole_life_of_a_limit() {
    let mut n = Nova::charging();
    n.car_tells(Quantity::VehicleSoc, "30");
    n.command(Command::SetSessionLimit(LimitValue::SocPct(80)));
    let set = n.h.now;
    for i in 0..500 {
        n.car_tells(Quantity::VehicleSoc, &format!("{}.{}", 31 + i / 11, i % 10));
    }
    assert_eq!(n.writes.len(), 1, "{:?}", n.writes);
    assert!(n.writes[0] <= set + LIMIT_WRITE_DELAY_MS + 100);
    n.car_tells(Quantity::VehicleSoc, "80");
    assert!(n.stopped_by_the_limit());
    assert_eq!(n.writes.len(), 2, "reached: at once");
    n.unplug();
    assert_eq!(n.limit(), None);
    n.advance(60_000);
    assert_eq!(n.writes.len(), 3, "{:?}", n.writes);
}

#[test]
fn scenario_restart_with_the_limit_reached() {
    let mut n = Nova::charging();
    n.car_tells(Quantity::VehicleSoc, "79");
    n.command(Command::SetSessionLimit(LimitValue::SocPct(80)));
    n.car_tells(Quantity::VehicleSoc, "80");
    n.advance(60_000);
    assert!(n.stopped_by_the_limit());
    let mut n = n.power_cut();
    n.advance(60_000);
    let limit = n.limit().expect("kept");
    assert_eq!((limit.value, limit.reached), (LimitValue::SocPct(80), true));
    assert!(n.stopped_by_the_limit());
    assert_ne!(n.h.ctl.state, 0x03, "charging again");
}

#[test]
fn scenario_off_with_a_limit() {
    let mut n = Nova::charging();
    n.car_tells(Quantity::VehicleRange, "250");
    n.command(Command::SetSessionLimit(LimitValue::RangeKm(300)));
    n.advance(100);
    assert!(n.writes.is_empty(), "a limit alone waits");
    n.command(Command::SetMode(Mode::Off));
    assert_eq!(n.writes, [n.h.now], "at once");
    let stored = decode_user_record(&n.rig.flash[&1]).expect("readable");
    assert_eq!(stored.settings.mode, Mode::Off);
    assert_eq!(stored.limit, n.limit());
    assert!(stored.limit.is_some());
}

/// A charger gives no limit out of range. Were one given, it would cost neither the Off nor another
/// option of the record, and would not pass for stored.
#[test]
fn an_invalid_vehicle_limit_is_left_out_alone_and_is_not_said_to_be_stored() {
    let settings = UserSettings {
        mode: Mode::Off,
        permanent_ma: 16_000,
        temporary: Some(TemporarySetting {
            limit_ma: 10_000,
            set_at_unix_s: 1_800_000_000,
            until_unix_s: 1_800_007_200,
        }),
    };
    let slot = Slot {
        days: 0b001_1111,
        start_minute: 22 * 60,
        end_minute: 6 * 60,
    };
    let schedule = Schedule {
        slots: Slots::new(&[slot]).expect("one slot"),
        goal_wh: Some(5_000),
        ..Schedule::default()
    };
    let limit = |value| SessionLimit {
        value,
        from: 1,
        reached: false,
    };
    for invalid in [
        LimitValue::SocPct(0),
        LimitValue::SocPct(101),
        LimitValue::RangeKm(9),
        LimitValue::RangeKm(1_001),
        LimitValue::RangeMi(9),
        LimitValue::RangeMi(1_001),
    ] {
        let mut rig = Rig::marked(installed());
        rig.m.set_schedule(rig.now, &schedule).expect("valid");
        rig.m
            .observe_user(rig.now, &settings, Some(limit(invalid)), false);
        rig.flush();
        assert_eq!(rig.ops, [RecordKey::User], "the Off, at once: {invalid:?}");
        let mut expected = UserRecord {
            settings,
            limit: None,
            schedule,
            start_given: false,
        };
        let read = |rig: &Rig| decode_user_record(&rig.flash[&1]);
        assert_eq!(read(&rig), Ok(expected), "{invalid:?}");
        assert!(rig.m.warnings().settings_not_saved, "{invalid:?}");

        // It is not written over and over.
        rig.now += 600_000;
        rig.m
            .observe_user(rig.now, &settings, Some(limit(invalid)), false);
        rig.flush();
        assert_eq!(rig.ops.len(), 1, "{invalid:?}");

        // A valid one is stored like any other, and the warning ends.
        let valid = Some(limit(LimitValue::SocPct(80)));
        rig.m.observe_user(rig.now, &settings, valid, false);
        assert!(rig.m.user_write_pending());
        rig.now += LIMIT_WRITE_DELAY_MS;
        rig.flush();
        expected.limit = valid;
        assert_eq!(read(&rig), Ok(expected), "{invalid:?}");
        assert!(!rig.m.warnings().settings_not_saved, "{invalid:?}");
    }
}

/// The first write of the reset: the Off, without the limit.
#[test]
fn the_off_of_a_factory_reset_carries_no_vehicle_limit() {
    let mut n = Nova::charging();
    n.car_tells(Quantity::VehicleSoc, "30");
    n.command(Command::SetSessionLimit(LimitValue::SocPct(80)));
    n.advance(31_000);
    n.rig.m.factory_reset(n.h.now);
    let Some(Step::Run(Op::Write { key, bytes })) = n.rig.m.poll_write(n.h.now) else {
        panic!("no write");
    };
    assert_eq!(key, RecordKey::User);
    assert_eq!(bytes.as_slice(), user_bytes(true, 16_000, None));
}
