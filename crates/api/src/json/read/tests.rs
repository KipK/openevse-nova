//! The reader gives what `serde-json-core` gave, which [`reference`] stands for: the same verdict and
//! the same values, on each body type.

use std::{format, string::String, vec, vec::Vec};

use evse_core::measurement::Quantity;
use proptest::prelude::*;
use serde::{de::DeserializeOwned, Serialize, Serializer};
use serde_json::Value;

use super::{read, reference, Read};
use crate::dto::{self, SecretText, Text};
use crate::mqtt::resource::reading_name;

impl<const N: usize> Serialize for Text<N> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self)
    }
}

impl<const N: usize> Serialize for SecretText<N> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self)
    }
}

impl Serialize for dto::PageNames {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.0.into_iter().flat_map(config::Pages::names))
    }
}

impl Serialize for dto::ReadingNames {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let quantities =
            |set: u16| (Quantity::ALL.into_iter()).filter(move |q| set >> q.index() & 1 == 1);
        let names = self
            .0
            .map(|set| quantities(set).map(reading_name).collect::<Vec<_>>());
        names.serialize(s)
    }
}

/// The values as `serde_json` shows them: `Debug` hides the texts.
fn ours<T: Read + Default + Serialize>(body: &[u8]) -> Option<Value> {
    let value: T = crate::route::parse(body).ok()?;
    Some(serde_json::to_value(value).unwrap())
}

fn theirs<T: DeserializeOwned + Serialize>(body: &[u8]) -> Option<Value> {
    let (value, _) = serde_json_core::from_slice::<T>(body).ok()?;
    Some(serde_json::to_value(value).unwrap())
}

macro_rules! bodies {
    ($($name:ident $full:literal)*) => {
        /// A body of each type with all its fields.
        const FULL: &[&str] = &[$($full),*];

        /// What `body` is as each type: the name of the type, ours, theirs.
        fn read_as_each(body: &[u8]) -> Vec<(&'static str, Option<Value>, Option<Value>)> {
            vec![$((
                stringify!($name),
                ours::<dto::$name>(body),
                theirs::<reference::$name>(body),
            )),*]
        }
    };
}

bodies! {
    Empty r#"{}"#
    ModeCommand r#"{"mode":"off"}"#
    PermanentLimitCommand r#"{"limit_ma":16000}"#
    TemporaryLimitCommand r#"{"limit_ma":16000,"duration_s":60}"#
    SessionLimitCommand r#"{"duration_s":60,"energy_wh":4294967295,"soc_pct":80,"range_km":300,"range_mi":190}"#
    BoostCommand r#"{"duration_s":3600}"#
    ScheduleUpdate r#"{"enabled":true,"slots":[{"days":31,"start_minute":0,"end_minute":360},{"days":1,"start_minute":5,"end_minute":6}],"sun_outside":false,"goal_wh":7000,"random_start_min":0,"time_zone":{"name":"Europe/Paris","offset_min":60,"summer":{"offset_min":-120,"start":{"month":3,"week":5,"weekday":7,"minute":120},"end":{"month":10,"week":4,"weekday":1,"minute":180}}}}"#
    LoginRequest r#"{"pin":"482916~"}"#
    PinRequest r#"{"new_pin":"739105","current_pin":"\u0034\"\\"}"#
    InstallerLimitsUpdate r#"{"max_current_ma":32000,"phases":3}"#
    InstallerSheddingUpdate r#"{"enabled":true,"power_limit_w":9000,"current_limit_ma":25000,"refresh_delay_s":30,"fallback":"stop","rise_filter_s":60}"#
    InstallerSolarUpdate r#"{"enabled":true,"reference":"grid","accepted_grid_power_w":200,"hold_s":300,"battery":"none","refresh_delay_s":30}"#
    EnergyImportRequest r#"{"controller_total_wh":18446744073709551615}"#
    EnergyResetRequest r#"{"confirm":"energy-reset"}"#
    InstallerSystemUpdate r#"{"hostname":"nova","sntp_server":"pool.ntp.org"}"#
    InstallerVoltageUpdate r#"{"nominal_voltage_mv":230000}"#
    InstallerWakeUpdate r#"{"wake_vehicle":true,"short_charge":false,"manual_start":true}"#
    InstallerDisplayTextUpdate r#"{"display_text":"controller","off_at_rest":true}"#
    InstallerHostNamesUpdate r#"{"extra_host_names":["nova.lan","évse"]}"#
    InstallerLedUpdate r#"{"brightness_pct":40,"rest_brightness_pct":0,"rest_delay_s":4294967295}"#
    InstallerMqttUpdate r#"{"enabled":true,"host":"broker","port":1883,"protocol":"5","client_id":"nova","user":"me","password":"~\"\\\ud83d\ude00","base_topic":"n","tls":true,"home_assistant":true,"accept_commands":false}"#
    InstallerMeasurementsUpdate r#"{"grid_power_topic":"p","grid_current_l1_topic":"1","grid_current_l2_topic":"2","grid_current_l3_topic":"3","grid_voltage_topic":"v","grid_power_limit_topic":"m","battery_power_topic":"b","solar_power_topic":"s","grid_overrun_topic":"o","grid_overrun_delay_s":20,"use_retained":true,"http_inputs":["grid_current_l1","solar_power"]}"#
    InstallerVehicleUpdate r#"{"soc_topic":"a","range_topic":"b","range_unit":"km","charge_time_left_topic":"c","charge_limit_topic":"d","http_inputs":["soc"]}"#
    WifiJoinRequest r#"{"wifi_ssid":"home","wifi_psk":"hunter2~hunter2"}"#
    InstallerApPasswordUpdate r#"{"ap_psk":"hunter2~hunter2"}"#
    FactoryResetRequest r#"{"confirm":"factory-reset","current_pin":"1"}"#
    ConsoleToggle r#"{"rapi_console":true}"#
    ConsoleRapiRequest r#"{"command":"$GE"}"#
}

/// The two texts that the reference takes and that the contract does not have: a list that starts
/// with a comma, and a mode written as an object. What a string holds does not count.
fn refused_on_purpose(body: &[u8]) -> bool {
    let mut outline = Vec::new();
    let (mut in_string, mut escaped) = (false, false);
    for &b in body {
        let quote = b == b'"' && !escaped;
        escaped = in_string && b == b'\\' && !escaped;
        in_string ^= quote;
        if !in_string || quote || b.is_ascii_alphanumeric() {
            outline.push(b);
        } else {
            outline.push(b'_');
        }
    }
    outline.retain(|b| !b" \n\t\r".contains(b));
    let has = |text: &[u8]| outline.windows(text.len()).any(|w| w == text);
    has(b"[,") || has(br#""mode":{"#)
}

#[test]
fn a_text_never_excuses_a_refusal() {
    for body in [r#"{"extra_host_names":[ ,"a"]}"#, r#"{"mode" : {"off":1}}"#] {
        assert!(refused_on_purpose(body.as_bytes()), "{body}");
    }
    for body in [
        r#"{"pin":"[,"}"#,
        r#"{"pin":"\"[,"}"#,
        r#"{"pin":"\"mode\":{"}"#,
        r#"{"x\"mode":{}}"#,
    ] {
        assert!(!refused_on_purpose(body.as_bytes()), "{body}");
    }
}

fn assert_read_as_by_the_reference(body: &[u8]) {
    for (name, ours, theirs) in read_as_each(body) {
        assert!(
            ours == theirs || (ours.is_none() && refused_on_purpose(body)),
            "{name} from {}: {ours:?}, the reference {theirs:?}",
            String::from_utf8_lossy(body),
        );
    }
}

/// Each type takes its body of [`FULL`] with the values that `serde_json` reads there. None is
/// `null`: a field that is missing from the table of samples would show as one.
#[test]
fn each_type_reads_all_its_fields() {
    for (i, body) in FULL.iter().enumerate() {
        let (name, ours, _) = read_as_each(body.as_bytes()).swap_remove(i);
        assert_eq!(ours, serde_json::from_str(body).ok(), "{name}");
    }
}

/// `body` against the reference, and whether at least one type takes it.
fn is_taken(body: &str) -> bool {
    assert_read_as_by_the_reference(body.as_bytes());
    let mut verdicts = read_as_each(body.as_bytes()).into_iter();
    verdicts.any(|(_, ours, _)| ours.is_some())
}

/// Each rule of the text by itself: a random test meets some of them too rarely to hold them.
#[test]
fn each_rule_of_the_text_is_held() {
    for body in [
        // Between the items.
        r#"{"mode":"off",}"#,
        r#"{"limit_ma":1 "duration_s":2}"#,
        r#"{"limit_ma" 16000}"#,
        // White space is these four bytes only.
        "{\"limit_ma\":\x0c16000}",
        "{\"limit_ma\":\x0b16000}",
        // Values.
        r#"{"rapi_console":}"#,
        r#"{"limit_ma":016000}"#,
        r#"{"limit_ma":00}"#,
        r#"{"limit_ma":4294967296}"#,
        r#"{"controller_total_wh":18446744073709551616}"#,
    ] {
        assert!(!is_taken(body), "{body:?}");
    }
    for body in [
        "\r\n\t {\r\n\t \"limit_ma\"\r\n\t :\r\n\t 16000\r\n\t }\r\n\t ",
        r#"{"limit_ma":0}"#,
        r#"{"limit_ma":4294967295}"#,
        r#"{"controller_total_wh":18446744073709551615}"#,
        r#"{"rapi_console":false}"#,
        r#"{"pin":"[,"}"#,
    ] {
        assert!(is_taken(body), "{body:?}");
    }

    let system = |names: &str| format!(r#"{{"extra_host_names":{names}}}"#);
    for names in [r#"["a" "b"]"#, r#"["a",]"#, r#"["a",,"b"]"#, "[,]"] {
        assert!(!is_taken(&system(names)), "{names}");
    }
    for names in ["[]", r#"["a"]"#, r#"[ "a" , "b" ]"#] {
        assert!(is_taken(&system(names)), "{names}");
    }

    let schedule = |offset: &str| {
        let schedule = r#"{"enabled":true,"slots":[],"sun_outside":false,"goal_wh":null,"random_start_min":0,"time_zone":{"name":"UTC","offset_min":_,"summer":null}}"#;
        schedule.replace(":_", &format!(":{offset}"))
    };
    for offset in ["2147483648", "-2147483649", "- 1", "-", "-01", "00"] {
        assert!(!is_taken(&schedule(offset)), "{offset}");
    }
    for offset in ["2147483647", "-2147483648", "-0", " -1"] {
        assert!(is_taken(&schedule(offset)), "{offset}");
    }
}

const OTHER_VALUES: [&str; 9] = [
    "null", "true", "7", "-7", "1.5", r#""x""#, r#""off""#, "[]", "{}",
];

/// `value` with one change each time: a member removed, repeated, renamed or given another value, or
/// such a change inside a member or an item.
fn one_change(value: &Value) -> Vec<String> {
    let (open, close, parts): (_, _, Vec<(String, &Value)>) = match value {
        Value::Object(members) => {
            let parts = members.iter().map(|(name, v)| (format!("{name:?}:"), v));
            ('{', '}', parts.collect())
        }
        Value::Array(items) => {
            let parts = items.iter().map(|v| (String::new(), v));
            ('[', ']', parts.collect())
        }
        _ => return Vec::new(),
    };
    let mut changed = Vec::new();
    for (i, (name, value)) in parts.iter().enumerate() {
        let mut replacements = vec![
            vec![],
            vec![format!("{name}{value}"), format!("{name}{value}")],
            vec![format!("{}{value}", name.replacen('"', "\"x", 1))],
        ];
        let others = OTHER_VALUES.map(String::from).into_iter();
        for other in others.chain(one_change(value)) {
            replacements.push(vec![format!("{name}{other}")]);
        }
        for replacement in replacements {
            let mut all: Vec<String> = parts.iter().map(|(n, v)| format!("{n}{v}")).collect();
            all.splice(i..=i, replacement);
            changed.push(format!("{open}{}{close}", all.join(",")));
        }
    }
    changed
}

/// Finds a field that is not declared as it was: required, nullable, optional or with a default.
#[test]
fn one_member_changed_gives_what_the_reference_gives() {
    for body in FULL {
        for changed in one_change(&serde_json::from_str(body).unwrap()) {
            assert_read_as_by_the_reference(changed.as_bytes());
        }
    }
}

const PIECES: &[&str] = &[
    "",
    " ",
    "\n",
    ",",
    ":",
    "{",
    "}",
    "[",
    "]",
    "\"",
    "\\",
    "\\\"",
    "null",
    "true",
    "false",
    "0",
    "-0",
    "-",
    "- 1",
    "01",
    "1.0",
    "1e3",
    "4294967295",
    "4294967296",
    "-2147483648",
    "-2147483649",
    "2147483648",
    "18446744073709551616",
    "{}",
    "[]",
    "~",
    "é",
    "\u{7f}",
    r#""\u00e9""#,
    r#""\ud800""#,
];

fn piece() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::sample::select(PIECES).prop_map(|piece| piece.as_bytes().to_vec()),
        // Around every bound of a text.
        (0usize..140).prop_map(|len| format!("\"{}\"", "x".repeat(len)).into_bytes()),
        prop::collection::vec(any::<u8>(), 1..4),
    ]
}

/// A body of [`FULL`] after up to two changes, each of some bytes or of a whole token.
fn edited() -> impl Strategy<Value = Vec<u8>> {
    let edit = (
        any::<prop::sample::Index>(),
        0usize..6,
        any::<bool>(),
        piece(),
    );
    let edits = prop::collection::vec(edit, 0..3);
    (prop::sample::select(FULL), edits).prop_map(|(body, edits)| {
        let mut body = body.as_bytes().to_vec();
        for (at, cut, whole_token, piece) in edits {
            let mut at = at.index(body.len() + 1);
            let mut end = (at + cut).min(body.len());
            if whole_token {
                let edge = |b: &u8| b",:[]{}".contains(b);
                at = body[..at].iter().rposition(edge).map_or(0, |p| p + 1);
                end = body[at..]
                    .iter()
                    .position(edge)
                    .map_or(body.len(), |p| at + p);
            }
            body.splice(at..end, piece);
        }
        body
    })
}

proptest! {
    #[test]
    fn edited_bodies_give_what_the_reference_gives(body in edited()) {
        assert_read_as_by_the_reference(&body);
    }

    #[test]
    fn arbitrary_bytes_give_what_the_reference_gives(
        body in prop::collection::vec(any::<u8>(), 0..64)
    ) {
        assert_read_as_by_the_reference(&body);
    }
}

/// The overwrite of the bytes themselves cannot be seen from here: it relies on `SecretText::wipe`,
/// which `Drop` calls too, and is checked by reading.
#[test]
fn a_password_that_fails_half_way_is_emptied() {
    for body in [r#""hunter2\q""#, r#""hunter2hunter2""#] {
        let mut password = SecretText::<8>::default();
        assert_eq!(read(body.as_bytes(), &mut password), None);
        assert_eq!(&*password, "", "{body}");
    }
}
