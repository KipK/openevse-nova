//! What a report may hold (`m3-http-inputs` task 3.1). The checks around it, the commit and what the
//! charger makes of the readings are in `tests/handlers/input_reports.rs`.

use std::{format, string::String, vec, vec::Vec};

use evse_core::measurement::parse_raw;
use proptest::prelude::*;
use Quantity::*;

use super::*;

const ALL: u16 = u16::MAX;

/// Member, quantity, least and most value, in thousandths. The range is in km.
const FIELDS: [(&str, Quantity, i64, i64); 12] = [
    ("grid_power_w", GridPower, -500_000_000, 500_000_000),
    ("grid_current_l1_a", GridCurrentL1, -1_000_000, 1_000_000),
    ("grid_current_l2_a", GridCurrentL2, -1_000_000, 1_000_000),
    ("grid_current_l3_a", GridCurrentL3, -1_000_000, 1_000_000),
    ("grid_voltage_v", GridVoltage, 80_000, 480_000),
    ("grid_power_limit_w", GridPowerLimit, 0, 500_000_000),
    ("battery_power_w", BatteryPower, -500_000_000, 500_000_000),
    ("solar_power_w", SolarPower, -500_000_000, 500_000_000),
    ("soc_pct", VehicleSoc, 0, 100_000),
    ("range_km", VehicleRange, 0, 2_000_000),
    ("charge_time_left_s", VehicleChargeTimeLeft, 0, 604_800_000),
    ("charge_limit_pct", VehicleChargeLimit, 0, 100_000),
];

type List = Vec<(Quantity, Option<i32>)>;

fn listed(values: Result<Values, ApiError>) -> Result<List, ApiError> {
    values.map(|v| v.list.into_iter().collect())
}

fn meter_values(body: &[u8], selected: u16) -> Result<Values, ApiError> {
    parse(body).and_then(|report| measurements(report, selected))
}

fn car_values(body: &[u8], selected: u16, unit: RangeUnit) -> Result<Values, ApiError> {
    parse(body).and_then(|report| car(report, selected, unit))
}

fn meter(body: &str) -> Result<List, ApiError> {
    listed(meter_values(body.as_bytes(), ALL))
}

fn vehicle(body: &str, unit: RangeUnit) -> Result<List, ApiError> {
    listed(car_values(body.as_bytes(), ALL, unit))
}

/// One member alone, on its route.
fn alone(member: &str, quantity: Quantity, value: &str) -> Result<List, ApiError> {
    let body = format!(r#"{{"{member}":{value}}}"#);
    if Quantity::VEHICLE.contains(&quantity) {
        vehicle(&body, RangeUnit::Km)
    } else {
        meter(&body)
    }
}

/// A number of thousandths as JSON writes it.
fn decimal(milli: i64) -> String {
    let sign = if milli < 0 { "-" } else { "" };
    format!("{sign}{}.{:03}", milli.abs() / 1_000, milli.abs() % 1_000)
}

fn names(member: &'static str) -> Result<List, ApiError> {
    Err(refused(member))
}

#[test]
fn every_bound_is_inclusive() {
    for (member, quantity, min, max) in FIELDS {
        for milli in [min, max] {
            let value = Some(i32::try_from(milli).unwrap());
            let got = alone(member, quantity, &decimal(milli));
            assert_eq!(got, Ok(vec![(quantity, value)]), "{member} {milli}");
        }
        for milli in [min - 1, max + 1, -3_000_000_000, 3_000_000_000] {
            let got = alone(member, quantity, &decimal(milli));
            assert_eq!(got, names(member), "{member} {milli}");
        }
        assert_eq!(
            alone(member, quantity, "null"),
            Ok(vec![(quantity, None)]),
            "{member}"
        );
    }
}

/// The bounds are those of the value kept, so of the truncated one.
#[test]
fn decimals_beyond_the_thousandths_are_dropped_first() {
    for (text, milli) in [
        ("-1234.5678", -1_234_567),
        ("500000.0009", 500_000_000),
        ("-500000.0009", -500_000_000),
        ("-0.0004", 0),
        ("-0", 0),
    ] {
        let got = alone("grid_power_w", GridPower, text);
        assert_eq!(got, Ok(vec![(GridPower, Some(milli))]), "{text}");
    }
    let got = alone("soc_pct", VehicleSoc, "-0.0004");
    assert_eq!(got, Ok(vec![(VehicleSoc, Some(0))]));
}

#[test]
fn a_value_that_is_not_such_a_number_is_a_malformed_body() {
    let digits = |n: usize| format!("0.{}", "1".repeat(n - 2));
    let got = alone("grid_power_w", GridPower, &digits(32));
    assert_eq!(got, Ok(vec![(GridPower, Some(111))]));
    for value in [
        &digits(33),
        "1e3",
        "1E3",
        "1.5e-1",
        "0e0",
        "+1",
        ".5",
        "5.",
        "-",
        "-.5",
        "01",
        "-01",
        "1.2.3",
        "1-2",
        "- 1",
        "\"1\"",
        "true",
        "[1]",
        "{}",
        "NaN",
        "nul",
        "",
    ] {
        for (member, quantity, ..) in FIELDS {
            let got = alone(member, quantity, value);
            assert_eq!(got, Err(ApiError::InvalidBody), "{member} {value}");
        }
    }
}

/// The shape of the whole body comes before any of its values.
#[test]
fn the_shape_is_checked_before_the_values() {
    for body in [
        "",
        "{}",
        "null",
        "[]",
        r#"{"grid_power_w":1"#,
        r#"{"grid_power_w":1}x"#,
        r#"{"grid_power_w":1,}"#,
        r#"{"grid_power_w":1,"grid_power_w":1}"#,
        r#"{"grid_power_w":null,"grid_power_w":null}"#,
        r#"{"grid_power_w":1,"\u0067rid_power_w":1}"#,
        r#"{"\u0067rid_power_w":1}"#,
        r#"{"grid_power_w":1,"time":1767000000}"#,
        r#"{"grid_power_w":1,"soc_pct":50}"#,
        r#"{"Grid_power_w":1}"#,
        r#"{"grid_voltage_v":9999,"grid_power_w":1e3}"#,
    ] {
        assert_eq!(meter(body), Err(ApiError::InvalidBody), "{body}");
    }
    for body in [
        "{}",
        r#"{"range_km":1,"range_mi":1}"#,
        r#"{"range_km":null,"range_mi":null}"#,
        r#"{"range_km":null,"range_mi":1}"#,
        r#"{"soc_pct":101,"range_km":1,"range_mi":1}"#,
        r#"{"soc_pct":50,"grid_power_w":1}"#,
    ] {
        let got = vehicle(body, RangeUnit::Km);
        assert_eq!(got, Err(ApiError::InvalidBody), "{body}");
    }
}

/// Whatever the order of the body.
#[test]
fn the_first_bad_value_in_the_order_of_the_quantities_is_named() {
    let body = r#"{"solar_power_w":500001,"grid_voltage_v":0,"grid_power_w":1}"#;
    assert_eq!(meter(body), names("grid_voltage_v"));
    let body = r#"{"charge_limit_pct":101,"range_mi":1,"soc_pct":1}"#;
    assert_eq!(vehicle(body, RangeUnit::Km), names("range_mi"));
}

#[test]
fn an_input_with_another_source_is_named_even_for_null() {
    for (member, quantity, min, _) in FIELDS {
        let others = ALL & !(1 << quantity.index());
        for value in ["null", &decimal(min), "9999999999"] {
            let body = format!(r#"{{"{member}":{value}}}"#);
            let got = if Quantity::VEHICLE.contains(&quantity) {
                car_values(body.as_bytes(), others, RangeUnit::Km)
            } else {
                meter_values(body.as_bytes(), others)
            };
            assert_eq!(listed(got), names(member), "{body}");
        }
    }
}

#[test]
fn the_range_is_taken_in_the_unit_that_is_set_and_no_other() {
    let wrong = r#"{"soc_pct":65,"range_km":280}"#;
    assert_eq!(vehicle(wrong, RangeUnit::Mi), names("range_km"));
    let wrong = r#"{"range_mi":null}"#;
    assert_eq!(vehicle(wrong, RangeUnit::Km), names("range_mi"));
    let right = r#"{"range_mi":187.5}"#;
    let miles = Ok(vec![(VehicleRange, Some(187_500))]);
    assert_eq!(vehicle(right, RangeUnit::Mi), miles);
}

#[test]
fn scenario_zero_limit() {
    let zero = meter(r#"{"grid_power_limit_w":0}"#);
    assert_eq!(zero, Ok(vec![(GridPowerLimit, Some(0))]));
    let missing = meter(r#"{"grid_power_limit_w":null}"#);
    assert_eq!(missing, Ok(vec![(GridPowerLimit, None)]));
}

proptest! {
    /// A number of JSON without an exponent and of 32 characters at most is read as [`parse_raw`] reads
    /// the same text over MQTT; any other text is a malformed body. `serde_json` says what JSON is.
    #[test]
    fn a_number_is_what_the_same_text_is_over_mqtt(text in "-?[0-9.eE+-]{0,12}|-?[0-9]{1,20}(\\.[0-9]{1,16})?") {
        let json = serde_json::from_str::<f64>(&text).is_ok();
        let taken = json && !text.contains(['e', 'E']) && text.len() <= 32;
        let expected = match parse_raw(text.as_bytes()) {
            _ if !taken => Err(ApiError::InvalidBody),
            Ok(milli) if (-500_000_000..=500_000_000).contains(&milli) => {
                Ok(vec![(GridPower, Some(milli))])
            }
            _ => Err(refused("grid_power_w")),
        };
        prop_assert_eq!(alone("grid_power_w", GridPower, &text), expected);
    }

    /// Any body is refused or gives values of the inputs that are selected, once each and in their
    /// bounds.
    #[test]
    fn any_body_gives_good_values_or_none(
        members in prop::collection::vec(
            ("[a-z0-9_]{0,3}|grid_power_w|grid_voltage_v|soc_pct|range_km|range_mi", "-?[0-9]{1,7}|null|\\PC{0,4}"),
            0..4,
        ),
        noise in prop::collection::vec(any::<u8>(), 0..40),
        selected in any::<u16>(),
        miles in any::<bool>(),
    ) {
        let members: Vec<String> = members.iter().map(|(k, v)| format!(r#""{k}":{v}"#)).collect();
        let object = format!("{{{}}}", members.join(","));
        let unit = if miles { RangeUnit::Mi } else { RangeUnit::Km };
        for body in [object.as_bytes(), &noise] {
            for got in [meter_values(body, selected), car_values(body, selected, unit)] {
                match listed(got) {
                    Ok(list) => {
                        prop_assert!(!list.is_empty());
                        prop_assert!(list.windows(2).all(|w| w[0].0.index() < w[1].0.index()));
                        for (quantity, value) in list {
                            prop_assert!(selected & (1 << quantity.index()) != 0);
                            let (.., min, max) = FIELDS[quantity.index()];
                            prop_assert!(value.is_none_or(|v| (min..=max).contains(&i64::from(v))));
                        }
                    }
                    Err(ApiError::InvalidBody) => {}
                    Err(ApiError::InvalidField { min: None, max: None, .. }) => {}
                    Err(e) => prop_assert!(false, "{e:?}"),
                }
            }
        }
    }
}

/// `m5-overrun-signal`: a boolean or `null`, nothing else, from a sender that has it.
#[test]
fn the_overrun_signal_is_true_false_or_null() {
    for (value, milli) in [("true", Some(1_000)), ("false", Some(0)), ("null", None)] {
        let body = format!(r#"{{"grid_overrun":{value}}}"#);
        assert_eq!(meter(&body), Ok(vec![(GridOverrun, milli)]), "{body}");
    }
    for value in ["1", "0", "1000", r#""on""#, r#""true""#, "{}", "[]"] {
        let body = format!(r#"{{"grid_overrun":{value}}}"#);
        assert_eq!(meter(&body), Err(ApiError::InvalidBody), "{body}");
    }
    let without = ALL & !(1 << GridOverrun.index());
    let body = br#"{"grid_overrun":true,"grid_power_w":1}"#;
    assert_eq!(
        listed(meter_values(body, without)),
        Err(refused("grid_overrun"))
    );
}

/// Every measurement in one report.
#[test]
fn nine_members_fit_in_one_report() {
    let numbers = FIELDS[..8]
        .iter()
        .map(|(member, _, least, _)| format!(r#""{member}":{}"#, decimal((*least).max(0))));
    let members: Vec<String> = numbers
        .chain([String::from(r#""grid_overrun":true"#)])
        .collect();
    let values = meter(&format!("{{{}}}", members.join(","))).unwrap();
    assert_eq!(values.len(), 9);
}
