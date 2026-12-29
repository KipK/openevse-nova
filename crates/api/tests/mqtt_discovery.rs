//! The entities of Home Assistant (change `m3-mqtt-discovery`, task 4.1; spec
//! `home-assistant-discovery`).

mod discovery_rig;

use std::collections::{BTreeMap, BTreeSet};

use api::mqtt::announce::{Announced, Pass};
use api::mqtt::command::{COMMANDS, REFUSED_SUFFIX};
use api::mqtt::discovery::{config_topic, Choices, Component, Device, ENTITIES};
use api::mqtt::publish::{write_payload, Cond, Topic};
use discovery_rig::{config, device, drain, row, text, Unit, CHOICES, MAC, PASS_STEPS};
use evse_core::charger::{
    ChargeStatus, LimitValue, RfidAccess, SessionLimit, SessionLimitView, Value, BOOST_MAX_S,
    SESSION_LIMIT_MAX_RANGE, SESSION_LIMIT_MAX_S, SESSION_LIMIT_MAX_SOC_PCT, SESSION_LIMIT_MAX_WH,
};
use evse_core::constraints::CapSource;
use evse_core::measurement::RangeUnit;
use proptest::prelude::*;
use serde_json::{json, Value as Json};

const MILLI: &str = "{{ value if value == 'None' else value|int / 1000 }}";
const DECI: &str = "{{ value if value == 'None' else value|int / 10 }}";
const MINUTES: &str = "{{ value if value == 'None' else (value|int + 59) // 60 }}";
const CHARGING: &str =
    "{{ 'None' if value == 'unknown' else 'ON' if value == 'charging' else 'OFF' }}";
const PROBLEM: &str = "{{ 'None' if value == 'unknown' else 'ON' if value == 'fault' else 'OFF' }}";

const CHARGE: &[&str] = &[
    "status",
    "charging",
    "problem",
    "vehicle_connected",
    "pause_reason",
    "resume_in",
    "closed_gates",
    "fault_code",
    "controller_link",
    "warnings",
    "current",
    "power",
    "voltage",
    "temperature",
    "session_energy",
    "session_charge_time",
    "total_energy",
    "wifi_signal",
    "charge_enabled",
];
const LIMITS: &[&str] = &[
    "charging_mode",
    "current_limit",
    "temporary_limit",
    "temporary_limit_left",
    "permitted_current",
    "limited_by",
    "installer_max_current",
    "boost",
    "boost_time",
    "session_limit_kind",
    "session_limit_energy",
    "session_limit_energy_used",
    "session_limit_time",
    "session_limit_time_used",
    "session_limit_reached",
];
const SOLAR: &[&str] = &[
    "solar_state",
    "solar_reason",
    "solar_hold_left",
    "solar_current",
    "solar_power",
    "battery_power",
];
const SHEDDING: &[&str] = &[
    "shedding_state",
    "shedding_reason",
    "shedding_current",
    "shedding_power_limit",
];
const SCHEDULE: &[&str] = &[
    "schedule_in_slot",
    "schedule_goal_reached",
    "schedule_goal",
    "schedule_next_change",
    "schedule_slots",
];
const BADGES: &[&str] = &["rfid", "remote_start"];
const ACTIONS: &[&str] = &[
    "boost_until_unplugged",
    "stop_boost",
    "clear_session_limit",
    "temporary_limit_command",
    "command_refused",
];
const SETTINGS: &[&str] = &[
    "charging_mode",
    "current_limit",
    "boost_time",
    "session_limit_energy",
    "session_limit_time",
    "session_limit_soc",
    "session_limit_range",
];
const VEHICLE: &[&str] = &[
    "vehicle_soc",
    "vehicle_range",
    "vehicle_charge_time_left",
    "vehicle_charge_limit",
    "session_limit_soc",
    "session_limit_range",
];

/// The component of every key announced by a whole pass.
fn announced(unit: &mut Unit, commands: bool) -> BTreeMap<&'static str, Component> {
    let mut pass = Pass::new(true, commands);
    pass.subscriptions_answered();
    drain(&mut pass, &mut Announced::new(), unit, 0)
        .into_iter()
        .filter(|(step, _)| step.message)
        .map(|(step, _)| (step.row().key, step.component))
        .collect()
}

fn keys(groups: &[&[&'static str]]) -> BTreeSet<&'static str> {
    groups.concat().into_iter().collect()
}

#[test]
fn the_table_holds_the_keys_of_the_design_once_each() {
    let table: Vec<_> = ENTITIES.iter().map(|row| row.key).collect();
    assert_eq!(
        table.iter().copied().collect::<BTreeSet<_>>(),
        keys(&[
            CHARGE,
            LIMITS,
            SOLAR,
            SHEDDING,
            &["grid_power"],
            SCHEDULE,
            BADGES,
            VEHICLE,
            ACTIONS
        ])
    );
    assert_eq!(table.len(), 63);
}

#[test]
fn scenario_renamed_entity() {
    let other = Device {
        host: "garage",
        base_topic: "elsewhere",
        ..device()
    };
    for row in &ENTITIES {
        let component = row.component_for(true, 32_000).unwrap();
        let read = |device: &Device<'_>| -> Json {
            serde_json::from_str(&text(row, component, device, CHOICES)).unwrap()
        };
        let (before, after) = (read(&device()), read(&other));
        assert_eq!(before["uniq_id"], format!("nova_246f28a1b2c3_{}", row.key));
        assert_eq!(before["uniq_id"], after["uniq_id"]);
    }
}

#[test]
fn scenario_suggested_entity_id() {
    let energy = config("session_energy", false, CHOICES);
    assert_eq!(energy["uniq_id"], "nova_246f28a1b2c3_session_energy");
    assert_eq!(energy["def_ent_id"], "sensor.nova_a1b2c3_session_energy");
}

#[test]
fn scenario_french_home_assistant() {
    // Nova has one set of names, in English, and the states are the codes of the HTTP API.
    let energy = config("session_energy", false, CHOICES);
    assert_eq!(energy["name"], "Session energy");
    assert!(ENTITIES.iter().all(|row| row.name.is_ascii()));
    let mut unit = Unit::new(32_000);
    unit.snapshot.state.status = ChargeStatus::Charging;
    let mut status = String::new();
    write_payload(Topic::Status, &unit.observe(0), &mut status).unwrap();
    assert_eq!(status, "charging");
    assert_eq!(config("status", false, CHOICES).get("val_tpl"), None);
}

#[test]
fn scenario_two_chargers() {
    let other = Device {
        mac: [0x24, 0x6f, 0x28, 0xa1, 0xb2, 0xc4],
        base_topic: "nova/other",
        ..device()
    };
    let mut seen = BTreeSet::new();
    for device in [device(), other] {
        for row in &ENTITIES {
            let component = row.component_for(true, 32_000).unwrap();
            let doc: Json = serde_json::from_str(&text(row, component, &device, CHOICES)).unwrap();
            for id in [
                doc["uniq_id"].to_string(),
                format!("{} {}", row.key, doc["dev"]["ids"]),
                config_topic(row, component, device.mac).to_string(),
            ] {
                assert!(seen.insert(id.clone()), "shared: {id}");
            }
        }
    }
}

#[test]
fn every_entity_is_one_device_with_one_availability() {
    // Scenarios "Charger without power" and "Card configuration", the part L1 can see.
    let dev = json!({
        "ids": ["nova_246f28a1b2c3"],
        "mf": "OpenEVSE",
        "mdl": "Nova",
        "name": "openevse-b2c3",
        "sw": "1.2.3",
        "cu": "http://openevse-b2c3.local",
    });
    for row in &ENTITIES {
        for commands in [false, true] {
            let Some(component) = row.component_for(commands, 32_000) else {
                continue;
            };
            let doc: Json =
                serde_json::from_str(&text(row, component, &device(), CHOICES)).unwrap();
            assert_eq!(doc["dev"], dev, "{}", row.key);
            assert_eq!(doc["~"], "nova/garage");
            assert_eq!(doc["avty_t"], "~/availability");
        }
    }
}

#[test]
fn the_whole_message_of_a_setting() {
    let row = row("current_limit");
    assert_eq!(
        text(row, Component::Number, &device(), CHOICES),
        "{\"~\":\"nova/garage\",\"name\":\"Current limit\",\
         \"uniq_id\":\"nova_246f28a1b2c3_current_limit\",\
         \"def_ent_id\":\"number.nova_a1b2c3_current_limit\",\"avty_t\":\"~/availability\",\
         \"stat_t\":\"~/current_limit_ma\",\
         \"val_tpl\":\"{{ value if value == 'None' else value|int / 1000 }}\",\
         \"dev_cla\":\"current\",\"unit_of_meas\":\"A\",\"cmd_t\":\"~/set/current_limit_ma\",\
         \"cmd_tpl\":\"{{ (value * 1000)|round|int }}\",\"min\":6,\"max\":32,\"step\":1,\
         \"dev\":{\"ids\":[\"nova_246f28a1b2c3\"],\"mf\":\"OpenEVSE\",\"mdl\":\"Nova\",\
         \"name\":\"openevse-b2c3\",\"sw\":\"1.2.3\",\"cu\":\"http://openevse-b2c3.local\"}}"
    );
}

/// Unit, device class, state class and conversion of every value, as the design's tables.
#[test]
fn every_entity_has_its_unit_classes_and_conversion() {
    let measure = |keys: &[&'static str], unit, dev_cla, stat_cla, tpl| {
        keys.iter()
            .map(|key| (*key, [unit, dev_cla, stat_cla, tpl]))
            .collect::<Vec<_>>()
    };
    let expected: BTreeMap<&str, [&str; 4]> = [
        measure(&["charging"], "", "battery_charging", "", CHARGING),
        measure(&["problem"], "", "problem", "", PROBLEM),
        measure(&["vehicle_connected"], "", "plug", "", ""),
        measure(
            &["current", "solar_current", "shedding_current"],
            "A",
            "current",
            "measurement",
            MILLI,
        ),
        measure(
            &[
                "current_limit",
                "temporary_limit",
                "permitted_current",
                "installer_max_current",
            ],
            "A",
            "current",
            "",
            MILLI,
        ),
        measure(
            &["power", "solar_power", "battery_power", "grid_power"],
            "W",
            "power",
            "measurement",
            "",
        ),
        measure(&["shedding_power_limit"], "W", "power", "", ""),
        measure(&["voltage"], "V", "voltage", "measurement", MILLI),
        measure(&["temperature"], "°C", "temperature", "measurement", DECI),
        measure(
            &["session_energy", "total_energy"],
            "kWh",
            "energy",
            "total_increasing",
            MILLI,
        ),
        measure(
            &[
                "session_limit_energy",
                "session_limit_energy_used",
                "schedule_goal",
            ],
            "kWh",
            "energy",
            "",
            MILLI,
        ),
        measure(
            &[
                "resume_in",
                "session_charge_time",
                "temporary_limit_left",
                "solar_hold_left",
                "schedule_next_change",
                "vehicle_charge_time_left",
            ],
            "s",
            "duration",
            "",
            "",
        ),
        measure(
            &[
                "boost_time",
                "session_limit_time",
                "session_limit_time_used",
            ],
            "min",
            "duration",
            "",
            MINUTES,
        ),
        measure(
            &["wifi_signal"],
            "dBm",
            "signal_strength",
            "measurement",
            "",
        ),
        measure(&["vehicle_soc"], "%", "battery", "measurement", ""),
        measure(&["vehicle_range"], "km", "distance", "measurement", ""),
        measure(&["session_limit_range"], "km", "distance", "", ""),
        measure(
            &["vehicle_charge_limit", "session_limit_soc"],
            "%",
            "",
            "",
            "",
        ),
    ]
    .concat()
    .into_iter()
    .collect();
    for row in &ENTITIES {
        let [unit, dev_cla, stat_cla, tpl] = expected.get(row.key).copied().unwrap_or([""; 4]);
        for commands in [false, true] {
            let Some(component) = row.component_for(commands, 32_000) else {
                continue;
            };
            let doc = config(row.key, commands, CHOICES);
            let got = |name: &str| doc.get(name).map_or("", |v| v.as_str().unwrap()).to_owned();
            assert_eq!(got("unit_of_meas"), unit, "{}", row.key);
            assert_eq!(got("dev_cla"), dev_cla, "{}", row.key);
            assert_eq!(got("val_tpl"), tpl, "{}", row.key);
            let stat_cla = if component == Component::Sensor {
                stat_cla
            } else {
                ""
            };
            assert_eq!(got("stat_cla"), stat_cla, "{}", row.key);
        }
    }
}

#[test]
fn every_value_reads_the_topic_of_the_design() {
    let other_names = [
        ("charging", "status"),
        ("problem", "status"),
        ("resume_in", "resume_in_s"),
        ("controller_link", "link"),
        ("current", "current_ma"),
        ("power", "power_w"),
        ("voltage", "voltage_mv"),
        ("temperature", "temperature_ddegc"),
        ("session_energy", "session_wh"),
        ("session_charge_time", "session_charge_time_s"),
        ("total_energy", "total_wh"),
        ("wifi_signal", "wifi_rssi_dbm"),
        ("charging_mode", "mode"),
        ("current_limit", "current_limit_ma"),
        ("temporary_limit", "temporary_limit_ma"),
        ("temporary_limit_left", "temporary_limit_left_s"),
        ("permitted_current", "permitted_ma"),
        ("installer_max_current", "installer_max_ma"),
        ("boost_time", "boost_left_s"),
        ("session_limit_energy", "session_limit_wh"),
        ("session_limit_energy_used", "session_limit_used_wh"),
        ("session_limit_time", "session_limit_s"),
        ("session_limit_time_used", "session_limit_used_s"),
        ("solar_hold_left", "solar_hold_left_s"),
        ("solar_current", "solar_current_ma"),
        ("solar_power", "solar_power_w"),
        ("battery_power", "battery_power_w"),
        ("shedding_current", "shedding_current_ma"),
        ("shedding_power_limit", "shedding_power_limit_w"),
        ("grid_power", "grid_power_w"),
        ("schedule_goal", "schedule_goal_wh"),
        ("schedule_next_change", "schedule_next_change_s"),
        ("vehicle_soc", "vehicle_soc_pct"),
        ("vehicle_charge_time_left", "vehicle_charge_time_left_s"),
        ("vehicle_charge_limit", "vehicle_charge_limit_pct"),
        ("session_limit_soc", "session_limit_soc_pct"),
    ];
    let mut read = BTreeSet::new();
    for row in ENTITIES.iter().filter(|row| row.topic.is_some()) {
        let topic = other_names
            .iter()
            .find(|(key, _)| *key == row.key)
            .map_or(row.key, |(_, topic)| topic);
        for commands in [false, true] {
            let doc = config(row.key, commands, CHOICES);
            assert_eq!(doc["stat_t"], format!("~/{topic}"), "{}", row.key);
        }
        read.insert(topic.to_owned());
    }
    // Every state topic has its entity: 58 entities over 56 topics.
    let all: BTreeSet<_> = Topic::ALL.iter().map(|t| t.suffix().to_owned()).collect();
    assert_eq!(read, all);
}

#[test]
fn binary_sensors_and_their_states() {
    let binary: Vec<_> = ENTITIES
        .iter()
        .filter(|row| row.component == Component::BinarySensor)
        .map(|row| row.key)
        .collect();
    assert_eq!(
        binary,
        [
            "charging",
            "problem",
            "vehicle_connected",
            "boost",
            "session_limit_reached",
            "schedule_in_slot",
            "schedule_goal_reached",
            "remote_start"
        ]
    );
}

#[test]
fn scenario_energy_dashboard() {
    let total = config("total_energy", false, CHOICES);
    assert_eq!(total["dev_cla"], "energy");
    assert_eq!(total["stat_cla"], "total_increasing");
    assert_eq!(total["unit_of_meas"], "kWh");
}

#[test]
fn scenario_warning_without_a_fault() {
    let mut unit = Unit::new(32_000);
    unit.snapshot.state.status = ChargeStatus::Charging;
    unit.ctx.warnings.user_settings_lost = true;
    let o = unit.observe(0);
    let payload = |topic| {
        let mut s = String::new();
        write_payload(topic, &o, &mut s).unwrap();
        s
    };
    // `problem` is on for `fault` only, `charging` for `charging` only; `warnings` holds the code.
    assert_eq!(payload(Topic::Status), "charging");
    assert_eq!(config("problem", false, CHOICES)["val_tpl"], PROBLEM);
    assert_eq!(config("charging", false, CHOICES)["val_tpl"], CHARGING);
    assert_eq!(config("warnings", false, CHOICES)["stat_t"], "~/warnings");
    assert_ne!(payload(Topic::Warnings), "none");
}

#[test]
fn scenario_controller_link_lost() {
    let mut unit = Unit::new(32_000);
    unit.snapshot.state.status = ChargeStatus::Unknown;
    unit.snapshot.state.measured_current_ma = Some(Value {
        value: 16_000,
        observed_at_ms: 0,
        stale: false,
    });
    let o = unit.observe(0);
    for (topic, expected) in [
        (Topic::Status, "unknown"),
        (Topic::CurrentMa, "None"),
        (Topic::PowerW, "None"),
    ] {
        let mut s = String::new();
        write_payload(topic, &o, &mut s).unwrap();
        assert_eq!(s, expected, "{topic:?}");
    }
    // The templates keep `None`, and read the unknown status as unknown.
    assert!(MILLI.contains("if value == 'None' else"));
    assert_eq!(config("current", false, CHOICES)["val_tpl"], MILLI);
    assert!(CHARGING.starts_with("{{ 'None' if value == 'unknown'"));
}

#[test]
fn the_charge_and_limit_entities_are_always_announced() {
    // Requirements "Entities of the charge" and "Entities of the limits and modes".
    let mut unit = Unit::new(32_000);
    for commands in [false, true] {
        let got: BTreeSet<_> = announced(&mut unit, commands).into_keys().collect();
        let mut expected = keys(&[CHARGE, LIMITS]);
        if commands {
            expected.extend(ACTIONS);
        }
        assert_eq!(got, expected);
    }
}

#[test]
fn scenario_session_limit_in_progress() {
    let mut unit = Unit::new(32_000);
    unit.ctx.session_limit = Some(SessionLimitView {
        limit: SessionLimit {
            value: LimitValue::EnergyWh(10_000),
            from: 0,
            reached: false,
        },
        used: 4_000,
    });
    let o = unit.observe(0);
    for (key, topic, expected) in [
        ("session_limit_kind", Topic::SessionLimitKind, "energy"),
        ("session_limit_energy", Topic::SessionLimitWh, "10000"),
        (
            "session_limit_energy_used",
            Topic::SessionLimitUsedWh,
            "4000",
        ),
        ("session_limit_time", Topic::SessionLimitS, "0"),
    ] {
        let mut s = String::new();
        write_payload(topic, &o, &mut s).unwrap();
        assert_eq!(s, expected, "{key}");
        assert_eq!(row(key).topic, Some(topic));
    }
    assert_eq!(
        config("session_limit_energy", false, CHOICES)["val_tpl"],
        MILLI
    );
}

#[test]
fn scenario_what_limits_the_current() {
    let mut unit = Unit::new(32_000);
    unit.snapshot.state.settings.permanent_ma = 32_000;
    unit.snapshot.state.permitted_ma = 20_000;
    unit.snapshot.state.binding = CapSource::Cable;
    let o = unit.observe(0);
    for (key, topic, expected) in [
        ("current_limit", Topic::CurrentLimitMa, "32000"),
        ("permitted_current", Topic::PermittedMa, "20000"),
        ("limited_by", Topic::LimitedBy, "cable"),
    ] {
        let mut s = String::new();
        write_payload(topic, &o, &mut s).unwrap();
        assert_eq!(s, expected, "{key}");
        assert_eq!(row(key).topic, Some(topic));
    }
}

#[test]
fn scenario_solar_charging_off() {
    let mut unit = Unit::new(32_000);
    let got: BTreeSet<_> = announced(&mut unit, true).into_keys().collect();
    for key in keys(&[SOLAR, SHEDDING, &["grid_power"], SCHEDULE, BADGES, VEHICLE]) {
        assert!(!got.contains(key), "{key}");
    }
}

#[test]
fn the_options_bring_their_entities() {
    // Requirement "Entities of the options", every combination.
    for bits in 0..8u8 {
        let (solar, shedding, schedule) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
        let mut unit = Unit::new(32_000);
        unit.options(solar, shedding, schedule);
        let got: BTreeSet<_> = announced(&mut unit, false).into_keys().collect();
        let mut expected = keys(&[CHARGE, LIMITS]);
        if solar {
            expected.extend(SOLAR);
        }
        if shedding {
            expected.extend(SHEDDING);
        }
        if solar || shedding {
            expected.insert("grid_power");
        }
        if schedule {
            expected.extend(SCHEDULE);
        }
        assert_eq!(got, expected, "{bits}");
    }
}

/// `m4-mqtt-badge-access`, "Badge required" and "Access made free", in one session.
#[test]
fn a_required_badge_brings_its_entities_and_free_access_removes_them() {
    let mut unit = Unit::new(32_000);
    let (mut pass, mut seen) = (Pass::new(true, false), Announced::new());
    pass.subscriptions_answered();
    let mut left: Vec<(&str, Component)> = Vec::new();
    for (i, access) in [
        RfidAccess::Free,
        RfidAccess::Waiting,
        RfidAccess::Free,
        RfidAccess::ReaderError,
        RfidAccess::Free,
        RfidAccess::SettingsError,
    ]
    .into_iter()
    .enumerate()
    {
        unit.rfid(access);
        for (step, payload) in drain(&mut pass, &mut seen, &mut unit, i as u64 * 20_000) {
            if payload.is_empty() {
                left.retain(|shown| *shown != (step.row().key, step.component));
            } else {
                left.push((step.row().key, step.component));
            }
        }
        let mut expected = keys(&[CHARGE, LIMITS]);
        expected.extend(BADGES.iter().filter(|_| access != RfidAccess::Free));
        let shown: BTreeSet<_> = left.iter().map(|(key, _)| *key).collect();
        assert_eq!(shown, expected, "{access:?}");
    }
}

/// Requirement "Entities of the vehicle", every combination of the topics.
#[test]
fn each_topic_of_the_car_brings_its_entities() {
    for bits in 0..16u8 {
        let set = [0, 1, 2, 3].map(|i| bits & (1 << i) != 0);
        let mut expected = keys(&[CHARGE, LIMITS]);
        for (set, keys) in set.into_iter().zip([
            &["vehicle_soc", "session_limit_soc"][..],
            &["vehicle_range", "session_limit_range"],
            &["vehicle_charge_time_left"],
            &["vehicle_charge_limit"],
        ]) {
            expected.extend(keys.iter().filter(|_| set));
        }
        let mut unit = Unit::new(32_000);
        unit.vehicle(set, RangeUnit::Km);
        let got: BTreeSet<_> = announced(&mut unit, false).into_keys().collect();
        assert_eq!(got, expected, "{bits}");
    }
}

#[test]
fn scenario_state_of_charge_only() {
    let mut unit = Unit::new(32_000);
    unit.vehicle([true, false, false, false], RangeUnit::Km);
    let got = announced(&mut unit, true);
    let of_the_car: Vec<_> = VEHICLE
        .iter()
        .filter(|key| got.contains_key(*key))
        .collect();
    assert_eq!(of_the_car, [&"vehicle_soc", &"session_limit_soc"]);
    assert_eq!(got["session_limit_soc"], Component::Number);
}

/// The names that the user guides give (task 3.4).
#[test]
fn the_entities_of_the_car_have_the_names_of_the_guides() {
    for (key, name) in [
        ("vehicle_soc", "Vehicle battery"),
        ("vehicle_range", "Vehicle range"),
        ("vehicle_charge_time_left", "Vehicle charge time left"),
        ("vehicle_charge_limit", "Vehicle charge limit"),
        ("session_limit_soc", "Session battery limit"),
        ("session_limit_range", "Session range limit"),
    ] {
        assert_eq!(config(key, true, CHOICES)["name"], name);
    }
}

/// "Car silent": the value reads unknown, and the entity stays announced.
#[test]
fn scenario_car_silent() {
    let mut unit = Unit::new(32_000);
    unit.vehicle([true, false, false, false], RangeUnit::Km);
    let mut soc = String::new();
    write_payload(Topic::VehicleSocPct, &unit.observe(0), &mut soc).unwrap();
    // Home Assistant reads the payload `None` of a sensor as unknown.
    assert_eq!(soc, "None");
    assert_eq!(config("vehicle_soc", false, CHOICES).get("val_tpl"), None);
    assert!(announced(&mut unit, false).contains_key("vehicle_soc"));
}

/// The announcement's side: `scenario_eighty_percent` of `mqtt_commands.rs` has the command's.
#[test]
fn scenario_limit_set_from_a_dashboard() {
    let limit = config("session_limit_soc", true, CHOICES);
    assert_eq!(limit["def_ent_id"], "number.nova_a1b2c3_session_limit_soc");
    assert_eq!(limit["cmd_t"], "~/set/session_limit_soc_pct");
    assert_eq!(limit["stat_t"], "~/session_limit_soc_pct");
}

/// Home Assistant converts 200 mi into 321.87 km, a decimal number that the command refuses: the
/// template rounds it (its rendering is Home Assistant's, checked on the real one).
#[test]
fn scenario_range_shown_in_the_other_unit() {
    for unit in [RangeUnit::Km, RangeUnit::Mi] {
        let choices = Choices {
            range_unit: unit,
            ..CHOICES
        };
        let limit = config("session_limit_range", true, choices);
        assert_eq!(limit["cmd_tpl"], "{{ value|round|int }}");
        for key in ["session_limit_range", "vehicle_range"] {
            let doc = config(key, true, choices);
            assert_eq!(doc["unit_of_meas"], unit.as_str(), "{key}");
            assert_eq!(doc["dev_cla"], "distance", "{key}");
        }
    }
}

#[test]
fn scenario_current_limit_slider() {
    let choices = Choices {
        installer_max_ma: 16_000,
        ..CHOICES
    };
    let limit = config("current_limit", true, choices);
    assert_eq!(limit["def_ent_id"], "number.nova_a1b2c3_current_limit");
    assert_eq!(
        (&limit["min"], &limit["max"], &limit["step"]),
        (&json!(6), &json!(16), &json!(1))
    );
    // 10 on the slider is 10000 mA on the command topic.
    assert_eq!(limit["cmd_t"], "~/set/current_limit_ma");
    assert_eq!(limit["cmd_tpl"], "{{ (value * 1000)|round|int }}");
}

#[test]
fn an_installer_maximum_that_is_not_whole_is_given_whole() {
    let choices = Choices {
        installer_max_ma: 16_050,
        ..CHOICES
    };
    assert_eq!(config("current_limit", true, choices)["max"], json!(16.05));
}

#[test]
fn a_current_limit_below_6_a_of_maximum_stays_a_sensor() {
    let limit = row("current_limit");
    assert_eq!(limit.component_for(true, 0), Some(Component::Sensor));
    assert_eq!(limit.component_for(true, 5_999), Some(Component::Sensor));
    assert_eq!(limit.component_for(true, 6_000), Some(Component::Number));
    let mut unit = Unit::new(0);
    assert_eq!(
        announced(&mut unit, true)["current_limit"],
        Component::Sensor
    );
}

#[test]
fn every_number_has_the_range_and_the_template_of_the_design() {
    let times_1000 = "{{ (value * 1000)|round|int }}";
    let times_60 = "{{ (value * 60)|round|int }}";
    for (key, cmd, min, max, step, tpl) in [
        ("current_limit", "current_limit_ma", 6, 32, 1, times_1000),
        ("boost_time", "boost_s", 0, 1440, 5, times_60),
        (
            "session_limit_energy",
            "session_limit_wh",
            0,
            200,
            1,
            times_1000,
        ),
        (
            "session_limit_time",
            "session_limit_s",
            0,
            1440,
            5,
            times_60,
        ),
        (
            "session_limit_soc",
            "session_limit_soc_pct",
            0,
            100,
            1,
            "{{ value|round|int }}",
        ),
        (
            "session_limit_range",
            "session_limit_range",
            0,
            1_000,
            10,
            "{{ value|round|int }}",
        ),
    ] {
        let doc = config(key, true, CHOICES);
        assert_eq!(row(key).component, Component::Number);
        assert_eq!(doc["cmd_t"], format!("~/set/{cmd}"));
        assert_eq!(doc["cmd_tpl"], tpl, "{key}");
        assert_eq!(
            [&doc["min"], &doc["max"], &doc["step"]],
            [&json!(min), &json!(max), &json!(step)],
            "{key}"
        );
    }
    // The largest value a command accepts is the maximum of its number.
    assert_eq!(BOOST_MAX_S / 60, 1440);
    assert_eq!(SESSION_LIMIT_MAX_S / 60, 1440);
    assert_eq!(SESSION_LIMIT_MAX_WH / 1000, 200);
    assert_eq!(SESSION_LIMIT_MAX_SOC_PCT, 100);
    assert_eq!(SESSION_LIMIT_MAX_RANGE, 1_000);
}

#[test]
fn scenario_no_limit_set() {
    let mut unit = Unit::new(32_000);
    unit.vehicle([true; 4], RangeUnit::Km);
    let o = unit.observe(0);
    for key in [
        "boost_time",
        "session_limit_energy",
        "session_limit_time",
        "session_limit_soc",
        "session_limit_range",
    ] {
        let mut s = String::new();
        write_payload(row(key).topic.unwrap(), &o, &mut s).unwrap();
        assert_eq!(s, "0", "{key}");
        assert_eq!(config(key, true, CHOICES)["min"], 0);
    }
}

#[test]
fn scenario_choice_of_modes() {
    let mut unit = Unit::new(32_000);
    let offered = |unit: &mut Unit| {
        let mut pass = Pass::new(true, true);
        pass.subscriptions_answered();
        let steps = drain(&mut pass, &mut Announced::new(), unit, 0);
        let (_, payload) = steps
            .into_iter()
            .find(|(s, _)| s.message && s.row().key == "charging_mode")
            .unwrap();
        serde_json::from_str::<Json>(&payload).unwrap()["ops"].clone()
    };
    unit.options(true, false, false);
    assert_eq!(offered(&mut unit), json!(["normal", "off", "solar"]));
    unit.options(false, false, true);
    assert_eq!(offered(&mut unit), json!(["normal", "off", "scheduled"]));
    // As the web page, the mode in force is offered too.
    unit.options(false, false, false);
    unit.mode(evse_core::charger::Mode::Solar);
    assert_eq!(offered(&mut unit), json!(["normal", "off", "solar"]));
    unit.mode(evse_core::charger::Mode::Scheduled);
    assert_eq!(offered(&mut unit), json!(["normal", "off", "scheduled"]));
}

#[test]
fn scenario_commands_turned_off() {
    let mut unit = Unit::new(32_000);
    unit.vehicle([true; 4], RangeUnit::Km);
    let mut pass = Pass::new(true, false);
    pass.subscriptions_answered();
    let steps = drain(&mut pass, &mut Announced::new(), &mut unit, 0);
    for key in SETTINGS {
        let of_key: Vec<_> = steps.iter().filter(|(s, _)| s.row().key == *key).collect();
        assert_eq!(of_key.len(), 2, "{key}");
        for (step, payload) in of_key {
            assert_eq!(step.message, step.component == Component::Sensor, "{key}");
            assert_eq!(payload.is_empty(), !step.message, "{key}");
        }
    }
    for key in ACTIONS {
        assert!(
            steps.iter().any(|(s, _)| s.row().key == *key && !s.message),
            "{key}"
        );
    }
    let of_switch: Vec<_> = steps
        .iter()
        .filter(|(s, _)| s.row().key == "charge_enabled")
        .map(|(s, _)| (s.component, s.message))
        .collect();
    assert_eq!(of_switch.len(), 2);
    assert!(of_switch.contains(&(Component::BinarySensor, true)));
    assert!(of_switch.contains(&(Component::Switch, false)));
}

#[test]
fn every_command_has_one_entity() {
    let mut actions: Vec<_> = ENTITIES
        .iter()
        .filter(|row| !row.action.is_empty() && row.component != Component::Event)
        .map(|row| row.action)
        .collect();
    let mut commands: Vec<_> = COMMANDS.iter().map(|c| c.suffix).collect();
    actions.sort_unstable();
    commands.sort_unstable();
    assert_eq!(actions, commands);
}

/// Scenario "Pause from a dashboard", the announcement's side: a switch that reads its topic, so
/// Home Assistant is not optimistic, with its default payloads `ON` and `OFF`.
#[test]
fn scenario_pause_from_a_dashboard() {
    let switch = config("charge_enabled", true, CHOICES);
    assert_eq!(switch["cmd_t"], "~/set/charge_enabled");
    assert_eq!(switch["stat_t"], "~/charge_enabled");
    assert_eq!(switch["def_ent_id"], "switch.nova_a1b2c3_charge_enabled");
    for member in ["opt", "optimistic", "pl_on", "pl_off", "val_tpl"] {
        assert_eq!(switch.get(member), None, "{member}");
    }
}

#[test]
fn scenario_switch_without_commands() {
    let sensor = config("charge_enabled", false, CHOICES);
    assert_eq!(
        sensor["def_ent_id"],
        "binary_sensor.nova_a1b2c3_charge_enabled"
    );
    assert_eq!(sensor["stat_t"], "~/charge_enabled");
    assert_eq!(sensor.get("cmd_t"), None);
}

#[test]
fn scenario_temporary_limit_from_a_card() {
    let limit = config("temporary_limit_command", true, CHOICES);
    assert_eq!(limit["cmd_t"], "~/set/temporary_limit");
    assert_eq!(limit["ptrn"], "^(0|[0-9]{4,5} [0-9]{2,5})$");
    assert_eq!(limit.get("stat_t"), None);
    assert_eq!(
        limit["def_ent_id"],
        "text.nova_a1b2c3_temporary_limit_command"
    );
}

#[test]
fn scenario_refused_action() {
    let event = config("command_refused", true, CHOICES);
    assert_eq!(event["stat_t"], format!("~/{REFUSED_SUFFIX}"));
    assert_eq!(event["evt_typ"], json!(["refused"]));
    assert_eq!(event.get("val_tpl"), None);
    assert_eq!(row("command_refused").component, Component::Event);
}

/// The largest announcements: every text at its bound, a base topic of control characters
/// (6 B each in JSON), every mode offered.
#[test]
fn every_announcement_fits() {
    let base = "\u{1}".repeat(32);
    let host = "h".repeat(32);
    let version = "v".repeat(31);
    let device = Device {
        mac: [0xff; 6],
        host: &host,
        base_topic: &base,
        version: &version,
    };
    let choices = Choices {
        installer_max_ma: 79_999,
        solar: true,
        scheduled: true,
        range_unit: RangeUnit::Km,
    };
    let mut largest = (0, "");
    for row in &ENTITIES {
        for component in [row.read_component(), row.write_component()]
            .into_iter()
            .flatten()
        {
            let topic = config_topic(row, component, device.mac);
            assert_eq!(
                topic.as_str(),
                format!(
                    "homeassistant/{}/nova_ffffffffffff/{}/config",
                    component.name(),
                    row.key
                )
            );
            let payload = text(row, component, &device, choices);
            let doc: Json = serde_json::from_str(&payload).unwrap();
            assert_eq!(doc["~"], base);
            let size = topic.len() + payload.len();
            assert!(size <= 900, "{}: {size}", row.key);
            largest = largest.max((size, row.key));
        }
    }
    // The transmit arena, 1024 B: the two optional SUBSCRIBE left unanswered (topic and 10 B),
    // then the publish header (5 B reserved, the topic length, the MQTT 5 properties). Four vehicle
    // topics left unanswered too take up to 248 B more: with every text at its bound, an
    // announcement may then not fit; the firmware skips it, and the session goes on.
    let unanswered = (32 + "/set/+".len() + 10) + ("homeassistant/status".len() + 10);
    assert!(unanswered + 8 + largest.0 <= 1024, "{largest:?}");
    println!("largest announcement: {} B, {}", largest.0, largest.1);
}

#[test]
fn a_buffer_too_small_is_an_error() {
    let mut buf = [0; 100];
    let mut w = api::mqtt::publish::SliceWriter::new(&mut buf);
    let row = row("status");
    let written =
        api::mqtt::discovery::write_config(row, Component::Sensor, &device(), CHOICES, &mut w);
    assert!(written.is_err());
}

fn any_unit() -> impl Strategy<Value = (bool, bool, bool, bool, bool, [bool; 4], u32, u8)> {
    (
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<[bool; 4]>(),
        prop_oneof![Just(0u32), 6_000..=80_000u32],
        0..4u8,
    )
}

proptest! {
    /// INV4: each key is announced by at most one component, and every other component of it is
    /// emptied in the same pass.
    #[test]
    fn inv4_one_component_per_key(
        (commands, solar, shedding, schedule, badge, car, max, mode) in any_unit(),
    ) {
        use evse_core::charger::Mode;
        let mut unit = Unit::new(max);
        unit.options(solar, shedding, schedule);
        unit.vehicle(car, RangeUnit::Km);
        if badge {
            unit.rfid(RfidAccess::Waiting);
        }
        unit.mode([Mode::Normal, Mode::Off, Mode::Solar, Mode::Scheduled][usize::from(mode)]);
        let mut pass = Pass::new(true, commands);
        pass.subscriptions_answered();
        let steps = drain(&mut pass, &mut Announced::new(), &mut unit, 0);
        prop_assert_eq!(steps.len(), PASS_STEPS);
        let mut seen = BTreeSet::new();
        for row in &ENTITIES {
            let of_key: Vec<_> = steps.iter().filter(|(s, _)| s.row().key == row.key).collect();
            prop_assert!(of_key.iter().filter(|(s, _)| s.message).count() <= 1);
            for component in [row.read_component(), row.write_component()]
                .into_iter()
                .flatten()
            {
                prop_assert!(of_key.iter().any(|(s, _)| s.component == component));
                prop_assert!(seen.insert(config_topic(row, component, MAC).to_string()));
            }
        }
        // What does not apply is emptied, never announced.
        for (step, payload) in &steps {
            let applies = match step.row().cond {
                Cond::Always => true,
                Cond::Solar => solar,
                Cond::Shedding => shedding,
                Cond::Schedule => schedule,
                Cond::SolarOrShedding => solar || shedding,
                Cond::Rfid => badge,
                Cond::VehicleSoc => car[0],
                Cond::VehicleRange => car[1],
                Cond::VehicleChargeTimeLeft => car[2],
                Cond::VehicleChargeLimit => car[3],
            };
            prop_assert!(applies || !step.message);
            prop_assert_eq!(step.message, !payload.is_empty());
        }
    }

    /// INV5: every announcement is valid JSON within its bound, whatever the host name and the
    /// base topic.
    #[test]
    fn inv5_every_announcement_is_bounded_json(
        base in "[^+#]{1,32}".prop_map(|mut s| {
            // Validation bounds the base topic in bytes.
            while s.len() > 32 {
                s.pop();
            }
            s
        }),
        host in "[a-zA-Z0-9-]{1,32}",
        version in "[a-zA-Z0-9.+-]{1,31}",
        mac in any::<[u8; 6]>(),
        max in 6_000..=80_000u32,
        solar in any::<bool>(),
        scheduled in any::<bool>(),
        miles in any::<bool>(),
        index in 0..ENTITIES.len(),
        commands in any::<bool>(),
    ) {
        let row = &ENTITIES[index];
        let Some(component) = row.component_for(commands, max) else {
            return Ok(());
        };
        let device = Device { mac, host: &host, base_topic: &base, version: &version };
        let range_unit = if miles { RangeUnit::Mi } else { RangeUnit::Km };
        let choices = Choices { installer_max_ma: max, solar, scheduled, range_unit };
        let payload = text(row, component, &device, choices);
        let doc: Json = serde_json::from_str(&payload).unwrap();
        prop_assert_eq!(doc["~"].as_str(), Some(base.as_str()));
        prop_assert_eq!(doc["dev"]["name"].as_str(), Some(host.as_str()));
        prop_assert_eq!(doc["dev"]["sw"].as_str(), Some(version.as_str()));
        let size = config_topic(row, component, mac).len() + payload.len();
        prop_assert!(size <= 900, "{}", size);
    }
}

#[test]
fn every_text_from_outside_is_escaped() {
    let device = Device {
        mac: MAC,
        host: "a\"b",
        base_topic: "c\\d\n",
        version: "1\"",
    };
    let payload = text(row("status"), Component::Sensor, &device, CHOICES);
    let doc: Json = serde_json::from_str(&payload).unwrap();
    assert_eq!(doc["~"], "c\\d\n");
    assert_eq!(doc["dev"]["name"], "a\"b");
    assert_eq!(doc["dev"]["sw"], "1\"");
}
