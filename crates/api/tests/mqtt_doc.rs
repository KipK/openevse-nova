//! `api/mqtt.md` says the same as the topic table, the command table and the announcements of the
//! entity table (change `m3-mqtt-discovery`, design D3).

use api::mqtt::announce::PASS_INTERVAL_MS;
use api::mqtt::command::{
    Accepts, COMMANDS, FILTER_SUFFIX, PAYLOAD_MAX, PER_WINDOW, REFUSED_SUFFIX, WINDOW_MS,
};
use api::mqtt::discovery::{
    config_topic, write_config, Choices, Component, Device, EntityRow, ENTITIES,
};
use api::mqtt::publish::{Cond, Kind, Topic, TOPICS};
use evse_core::measurement::RangeUnit;
use serde_json::Value;

const DOC: &str = include_str!("../../../api/mqtt.md");
const OPENAPI: &str = include_str!("../../../api/openapi.yaml");

/// The unit chosen for the range.
const EITHER_UNIT: &str = "km or mi";

/// The unit a topic name ends with; empty for a name without one.
fn unit(suffix: &str) -> &'static str {
    match suffix.rsplit('_').next() {
        Some("ma") => "mA",
        Some("mv") => "mV",
        Some("w") => "W",
        Some("wh") => "Wh",
        Some("s") => "s",
        Some("ddegc") => "0.1 °C",
        Some("dbm") => "dBm",
        Some("pct") => "%",
        Some("range") => EITHER_UNIT,
        _ => "",
    }
}

/// The text of a `##` part of the document.
fn part(title: &str) -> &'static str {
    DOC.split(&format!("\n## {title}\n"))
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .unwrap_or_else(|| panic!("no part {title}"))
}

/// The cells of the table rows whose first cell is a code.
fn rows(part: &'static str) -> impl Iterator<Item = Vec<&'static str>> {
    part.lines()
        .filter(|line| line.starts_with("| `"))
        .map(|line| line.split('|').map(str::trim).collect())
}

fn condition(cond: Cond) -> &'static str {
    match cond {
        Cond::Always => "always",
        Cond::Solar => "solar charging",
        Cond::Shedding => "load shedding",
        Cond::Schedule => "schedule",
        Cond::SolarOrShedding => "solar charging or load shedding",
        Cond::Rfid => "badge required",
        Cond::VehicleSoc => "state of charge source set",
        Cond::VehicleRange => "range source set",
        Cond::VehicleChargeTimeLeft => "charge time left source set",
        Cond::VehicleChargeLimit => "charge limit source set",
    }
}

#[test]
fn the_topics_of_the_document_are_those_of_the_table() {
    let documented: Vec<String> = rows(part("Topics"))
        .map(|cells| {
            // Every column but "Values".
            format!(
                "{} unit={} while={} update={} setting={}",
                cells[1].trim_matches('`'),
                cells[2],
                cells[4],
                cells[5],
                cells[6]
            )
        })
        .collect();
    let table: Vec<String> = Topic::ALL
        .into_iter()
        .map(|topic| {
            let row = TOPICS[topic as usize];
            let cond = condition(row.cond);
            let kind = match row.kind {
                Kind::Plain => "value",
                Kind::Remaining => "remaining time",
                Kind::ChargingTime => "charging time",
            };
            assert_eq!(topic.retained(), row.suffix == "status");
            format!(
                "{} unit={} while={cond} update={kind} setting={}",
                row.suffix,
                unit(row.suffix),
                if row.setting { "yes" } else { "" }
            )
        })
        .collect();
    assert_eq!(documented, table);
}

#[test]
fn the_commands_of_the_document_are_those_of_the_table() {
    let commands = part("Commands");
    let documented: Vec<String> = rows(commands)
        .map(|cells| {
            // Without what follows the payload of an action.
            let payload = cells[2].split(':').next().unwrap();
            for route in cells[3].split(", ").map(|r| r.trim_matches('`')) {
                let path = format!("\n  /api/v1/commands/{route}:\n");
                assert!(OPENAPI.contains(&path), "no route {route} in openapi.yaml");
            }
            let zero = !cells[4].is_empty();
            format!("{} payload={payload} zero={zero}", cells[1])
        })
        .collect();
    let table: Vec<String> = COMMANDS
        .iter()
        .map(|row| {
            let (payload, zero) = match row.accepts {
                Accepts::Press(_) => ("`PRESS`", false),
                Accepts::ChargeEnabled => ("`ON`, `OFF`", false),
                Accepts::Mode => ("code", false),
                Accepts::CurrentLimitMa => ("number, mA", false),
                Accepts::TemporaryLimit => ("number, mA, one space, number, s", true),
                Accepts::BoostS | Accepts::SessionLimitS => ("number, s", true),
                Accepts::SessionLimitWh => ("number, Wh", true),
                Accepts::SessionLimitSocPct => ("number, %", true),
                Accepts::SessionLimitRange => ("number, km or mi", true),
            };
            format!("`{}` payload={payload} zero={zero}", row.suffix)
        })
        .collect();
    assert_eq!(documented, table);

    assert_eq!(WINDOW_MS, 1_000);
    for text in [
        format!("`<base>/{FILTER_SUFFIX}`"),
        format!("`<base>/{REFUSED_SUFFIX}`"),
        format!("at most {PAYLOAD_MAX} bytes"),
        format!("at most {PER_WINDOW} stops"),
        format!("at most {PER_WINDOW} other commands"),
    ] {
        assert!(commands.contains(&text), "not in the document: {text}");
    }
}

#[test]
fn every_schema_the_document_names_is_in_openapi() {
    let mut named = 0;
    for part in DOC.split("`components.schemas.").skip(1) {
        let schema = part.split('`').next().unwrap();
        assert!(
            OPENAPI.contains(&format!("\n    {schema}:\n")),
            "no schema {schema} in openapi.yaml"
        );
        named += 1;
    }
    assert!(named > 5);
}

/// An installer maximum that no other range of the table holds: the document says "the installer
/// maximum" for it.
const INSTALLER_MAX_A: u32 = 77;

fn announcement(row: &EntityRow, component: Component, range_unit: RangeUnit) -> Value {
    let device = Device {
        mac: [0; 6],
        host: "host",
        base_topic: "base",
        version: "0",
    };
    let choices = Choices {
        installer_max_ma: INSTALLER_MAX_A * 1000,
        solar: true,
        scheduled: true,
        range_unit,
    };
    let mut s = String::new();
    write_config(row, component, &device, choices, &mut s).unwrap();
    serde_json::from_str(&s).unwrap()
}

/// The row of the document that the announcements of `row` amount to.
fn documented_as(row: &EntityRow) -> String {
    let write = row
        .component_for(true, INSTALLER_MAX_A * 1000)
        .expect("every entity exists with commands");
    let read = row.read_component();
    let doc = announcement(row, write, RangeUnit::Km);
    // What does not depend on commands is read from the announcement without them.
    let plain = announcement(row, read.unwrap_or(write), RangeUnit::Km);
    let in_miles = announcement(row, read.unwrap_or(write), RangeUnit::Mi);
    let name = |c: Component| c.name().replace('_', " ");
    let component = match read {
        Some(read) if read != write => format!("{}, {}", name(read), name(write)),
        _ => name(write),
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let code = |v: String| if v.is_empty() { v } else { format!("`{v}`") };
    let conversion = match text(&plain["val_tpl"]).as_str() {
        "" => "",
        "{{ value if value == 'None' else value|int / 1000 }}" => "÷1000",
        "{{ value if value == 'None' else value|int / 10 }}" => "÷10",
        "{{ value if value == 'None' else (value|int + 59) // 60 }}" => "÷60, rounded up",
        "{{ 'None' if value == 'unknown' else 'ON' if value == 'charging' else 'OFF' }}" => {
            "on: `charging`"
        }
        "{{ 'None' if value == 'unknown' else 'ON' if value == 'fault' else 'OFF' }}" => {
            "on: `fault`"
        }
        other => panic!("unknown template {other}"),
    };
    let range = match write {
        Component::Number => {
            let max = if doc["max"] == INSTALLER_MAX_A {
                "the installer maximum".to_owned()
            } else {
                doc["max"].to_string()
            };
            format!("{} to {max}, step {}", doc["min"], doc["step"])
        }
        Component::Select => "the modes offered".to_owned(),
        Component::Button => code(text(&doc["pl_prs"])),
        Component::Text => {
            assert_eq!(doc["ptrn"], "^(0|[0-9]{4,5} [0-9]{2,5})$");
            "`0`, or mA, one space, s".to_owned()
        }
        Component::Event => code(text(&doc["evt_typ"][0])),
        Component::Switch => "`ON`, `OFF`".to_owned(),
        Component::Sensor | Component::BinarySensor => String::new(),
    };
    let units = [&plain, &in_miles].map(|doc| text(&doc["unit_of_meas"]));
    let unit = if units == ["km", "mi"] {
        EITHER_UNIT.to_owned()
    } else {
        assert_eq!(units[0], units[1], "{}", row.key);
        units[0].clone()
    };
    let strip = |topic: String, prefix: &str| {
        topic
            .strip_prefix(prefix)
            .map_or(String::new(), str::to_owned)
    };
    [
        code(row.key.to_owned()),
        text(&doc["name"]),
        component,
        code(strip(text(&plain["stat_t"]), "~/")),
        unit,
        conversion.to_owned(),
        code(text(&plain["dev_cla"])),
        code(text(&plain["stat_cla"])),
        code(strip(text(&doc["cmd_t"]), "~/set/")),
        range,
        condition(row.cond).to_owned(),
    ]
    .join(" | ")
}

#[test]
fn the_entities_of_the_document_are_those_of_the_table() {
    let documented: Vec<String> = rows(part("Entities"))
        .map(|cells| cells[1..cells.len() - 1].join(" | "))
        .collect();
    let table: Vec<String> = ENTITIES.iter().map(documented_as).collect();
    assert_eq!(documented, table);
}

#[test]
fn the_document_has_the_lookup_and_the_identifiers() {
    let entities = part("Entities");
    assert_eq!(PASS_INTERVAL_MS, 10_000);
    let topic = config_topic(&ENTITIES[0], Component::Sensor, [0; 6]);
    assert_eq!(
        topic.as_str(),
        "homeassistant/sensor/nova_000000000000/status/config"
    );
    for text in [
        "`homeassistant/<component>/nova_<mac>/<key>/config`",
        "`nova_<mac>_<key>`",
        "manufacturer `OpenEVSE` and model `Nova`",
        "`config/entity_registry/get_entries`",
        "Never parse a name or an entity id",
        "once\n  every 10 seconds",
        "`homeassistant/status`",
        "read it from\nthe entity",
    ] {
        assert!(entities.contains(text), "not in the document: {text}");
    }
}
