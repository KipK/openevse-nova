//! `api/mqtt.md` and the topic table say the same (change `m3-mqtt-discovery`, design D3).

use api::mqtt::publish::{Cond, Kind, Topic, TOPICS};

const DOC: &str = include_str!("../../../api/mqtt.md");
const OPENAPI: &str = include_str!("../../../api/openapi.yaml");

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
        _ => "",
    }
}

#[test]
fn the_topics_of_the_document_are_those_of_the_table() {
    let section = DOC
        .split("\n## Topics\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("a Topics section");
    let documented: Vec<String> = section
        .lines()
        .filter(|line| line.starts_with("| `"))
        .map(|line| {
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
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
            let cond = match row.cond {
                Cond::Always => "always",
                Cond::Solar => "solar charging",
                Cond::Shedding => "load shedding",
                Cond::Schedule => "schedule",
                Cond::SolarOrShedding => "solar charging or load shedding",
            };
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
