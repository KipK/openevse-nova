//! `api/mqtt.md` says the same as the topic table and the command table (change
//! `m3-mqtt-discovery`, design D3).

use api::mqtt::command::{
    Accepts, COMMANDS, FILTER_SUFFIX, PAYLOAD_MAX, PER_WINDOW, REFUSED_SUFFIX, WINDOW_MS,
};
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
fn the_commands_of_the_document_are_those_of_the_table() {
    let commands = part("Commands");
    let documented: Vec<String> = rows(commands)
        .map(|cells| {
            // Without what follows the payload of an action.
            let payload = cells[2].split(':').next().unwrap();
            let route = cells[3].trim_matches('`');
            let path = format!("\n  /api/v1/commands/{route}:\n");
            assert!(OPENAPI.contains(&path), "no route {route} in openapi.yaml");
            let zero = !cells[4].is_empty();
            format!("{} payload={payload} zero={zero}", cells[1])
        })
        .collect();
    let table: Vec<String> = COMMANDS
        .iter()
        .map(|row| {
            let (payload, zero) = match row.accepts {
                Accepts::Press(_) => ("`PRESS`", false),
                Accepts::Mode => ("code", false),
                Accepts::CurrentLimitMa => ("number, mA", false),
                Accepts::TemporaryLimit => ("number, mA, one space, number, s", true),
                Accepts::BoostS | Accepts::SessionLimitS => ("number, s", true),
                Accepts::SessionLimitWh => ("number, Wh", true),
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
