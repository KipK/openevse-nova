//! `m3-vehicle-data` task 3.3: `installer/vehicle` (the four topics, the unit, the readings and the
//! refused topics), L1, through the [`Rig`] of `installer` and the helpers of `installer_mqtt`.
use api::auth::Access;
use api::error::ApiError;
use api::mqtt::dispatch::{dispatch, vehicle_bits, ReadingCells, SessionRx};
use api::mqtt::resource::{
    render_put_vehicle, render_vehicle, stage_vehicle, ConnectionState, SessionStatus,
    VehicleResource,
};
use api::route::{Call, InstallerCall};
use config::{decode_vehicle, validate_vehicle, RecordKey, VehicleInput, VehicleSettings};
use evse_core::charger::{Command, Mode};
use evse_core::measurement::{Quantity, RangeUnit};

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::installer_measurements;
use crate::installer_mqtt::rig;
use crate::samples::{error_exchange, exchange, request, route, sample, Exchange};

const PATH: &str = "/api/v1/installer/vehicle";
const SCHEMA: &str = "InstallerVehicle";

/// A PUT document: the topics in [`Quantity::VEHICLE`] order.
fn doc([soc, range, time_left, limit]: [&str; 4], unit: &str) -> String {
    format!(
        r#"{{"soc_topic":"{soc}","range_topic":"{range}","range_unit":"{unit}","charge_time_left_topic":"{time_left}","charge_limit_topic":"{limit}"}}"#
    )
}

const FOUR: [&str; 4] = ["car/soc", "car/range", "car/time_left", "car/limit"];

fn four() -> String {
    doc(FOUR, "km")
}

fn stored(rig: &Rig) -> VehicleSettings {
    decode_vehicle(&rig.flash[&(RecordKey::Vehicle as u8)]).expect("a readable vehicle record")
}

fn topics_of(settings: &VehicleSettings) -> [&str; 4] {
    settings.topics().map(|(_, topic)| topic)
}

fn get_with(rig: &mut Rig, session: SessionStatus, cells: &ReadingCells, now_ms: u64) -> Exchange {
    let ex = rig
        .installer_call("GET", PATH, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetVehicle(gated), _) = call else {
                panic!("not the vehicle GET")
            };
            gated.open(authorized)?;
            let view = VehicleResource {
                settings: rig.config.vehicle(),
                session,
                cells,
                now_ms,
            };
            Ok(exchange(|b| render_vehicle(&view, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", PATH, &ex);
    ex
}

fn get(rig: &mut Rig, cells: &ReadingCells, now_ms: u64) -> Exchange {
    get_with(rig, SessionStatus::new(), cells, now_ms)
}

fn stage(rig: &mut Rig, body: &str) -> Result<(), ApiError> {
    rig.installer_call("PUT", PATH, body, |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutVehicle(gated), _) = call else {
            panic!("not the vehicle PUT")
        };
        let update = gated.open(authorized)?;
        rig.mqtt_results.clear();
        stage_vehicle(&mut rig.config, rig.slots, update)
    })
}

/// The verdict of a staged PUT, and what the firmware's applier does before the answer.
fn finish(rig: &mut Rig, flash_ok: bool, cells: &ReadingCells) -> Result<(), ApiError> {
    rig.flash_all(flash_ok);
    let result = rig.mqtt_results.pop().expect("one verdict");
    if result.is_ok() {
        let settings = rig.config.vehicle();
        cells.vehicle_changed(vehicle_bits(topics_of(settings)), settings.range_unit);
    }
    result
}

/// `PUT installer/vehicle` as the glue runs it: router, session, stage, flash writer, the applier,
/// then the stored document with the same `cells`.
fn put_with(rig: &mut Rig, body: &str, flash_ok: bool, cells: &ReadingCells) -> Exchange {
    let result = stage(rig, body).and_then(|()| finish(rig, flash_ok, cells));
    let view = VehicleResource {
        settings: rig.config.vehicle(),
        session: SessionStatus::new(),
        cells,
        now_ms: 0,
    };
    let ex = exchange(|b| render_put_vehicle(result, &view, b));
    assert_declared("PUT", PATH, &ex);
    ex
}

fn put(rig: &mut Rig, body: &str) -> Exchange {
    put_with(rig, body, true, &ReadingCells::new())
}

/// A PUT that must be stored.
fn store(rig: &mut Rig, body: &str) -> Exchange {
    let ex = put(rig, body);
    assert_eq!(ex.status, 200, "{}", ex.body);
    ex
}

fn assert_error(ex: &Exchange, status: u16, code: &str) {
    let want = format!(r#"{{"error":{{"code":"{code}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (status, want.as_str()));
}

fn assert_field(ex: &Exchange, field: &str) {
    let want = format!(r#"{{"error":{{"code":"invalid_field","field":"{field}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (422, want.as_str()));
}

/// One message on a vehicle topic, by its index in [`FOUR`].
fn receive(cells: &ReadingCells, topic: usize, payload: &str, retain: bool, at_ms: u64) {
    let list: Vec<(&str, Quantity)> = FOUR.into_iter().zip(Quantity::VEHICLE).collect();
    let mut rx = SessionRx::new(cells.rev(), false);
    let payload = payload.as_bytes();
    dispatch(cells, &mut rx, &list, FOUR[topic], payload, retain, at_ms);
}

#[test]
fn a_unit_without_the_record_shows_no_topic() {
    let mut rig = rig();
    let ex = get(&mut rig, &ReadingCells::new(), 0);
    sample(SCHEMA, "nothing_set", &ex);
    let want = r#"{"soc_topic":"","range_topic":"","range_unit":"km","charge_time_left_topic":"","charge_limit_topic":"","http_inputs":[],"mqtt_state":"disabled","readings":{"soc":null,"range":null,"charge_time_left":null,"charge_limit":null},"refused":[]}"#;
    assert_eq!(ex.body, want);
}

#[test]
fn scenario_topics_stored() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    let ex = put_with(
        &mut rig,
        &doc(["car/soc", "car/range", "", ""], "mi"),
        true,
        &cells,
    );
    sample(SCHEMA, "topics_stored", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    let settings = stored(&rig);
    assert_eq!(topics_of(&settings), ["car/soc", "car/range", "", ""]);
    assert_eq!(settings.range_unit, RangeUnit::Mi);
    assert_eq!(rig.config.vehicle(), &settings);
    assert_eq!(get(&mut rig, &cells, 0).body, ex.body, "read back");
    // The four under their own names.
    let ex = store(&mut rig, &four());
    for want in [
        r#""soc_topic":"car/soc""#,
        r#""range_topic":"car/range""#,
        r#""range_unit":"km""#,
        r#""charge_time_left_topic":"car/time_left""#,
        r#""charge_limit_topic":"car/limit""#,
    ] {
        assert!(ex.body.contains(want), "{want}: {}", ex.body);
    }
}

#[test]
fn scenario_unreadable_value() {
    let mut rig = rig();
    store(&mut rig, &four());
    let cells = ReadingCells::new();
    receive(&cells, 0, "unavailable", false, 2_000);
    receive(&cells, 1, "312.5", true, 1_000);
    let ex = get(&mut rig, &cells, 2_500);
    sample(SCHEMA, "unreadable_value", &ex);
    let want = r#""readings":{"soc":{"error":"not_a_number","age_ms":500,"retained":false},"range":{"value_milli":312500,"age_ms":1500,"retained":true},"charge_time_left":null,"charge_limit":null}"#;
    assert!(ex.body.contains(want), "{}", ex.body);
}

/// A distinct value on each topic comes back under its own name.
#[test]
fn each_reading_comes_back_under_its_own_name() {
    let mut rig = rig();
    store(&mut rig, &four());
    let cells = ReadingCells::new();
    for (topic, payload) in ["1", "2", "3", "4"].into_iter().enumerate() {
        receive(&cells, topic, payload, false, 0);
    }
    let ex = get(&mut rig, &cells, 0);
    for (name, value) in [
        ("soc", 1_000),
        ("range", 2_000),
        ("charge_time_left", 3_000),
        ("charge_limit", 4_000),
    ] {
        let want = format!(r#""{name}":{{"value_milli":{value},"#);
        assert!(ex.body.contains(&want), "{want}: {}", ex.body);
    }
}

#[test]
fn scenario_without_a_session() {
    let mut rig = rig();
    store(&mut rig, &four());
    for (method, body) in [("GET", String::new()), ("PUT", four())] {
        let req = request(method, PATH, &body);
        let call = route(&req).expect("routed");
        let Call::Installer(_, access) = call else {
            panic!("not an installer route")
        };
        for header in [None, Some(&b"Bearer nope"[..])] {
            let e = rig
                .auth
                .authorize(access, header, rig.now())
                .expect_err("refused");
            let ex = error_exchange(e);
            assert_declared(method, PATH, &ex);
            assert_eq!(ex.status, 401);
            assert!(!ex.body.contains("car/"), "no topic");
        }
    }
    let mut unclaimed = Rig::boot(Default::default());
    let e = unclaimed
        .auth
        .authorize(Access::SESSION, None, unclaimed.now())
        .expect_err("refused");
    let ex = error_exchange(e);
    assert_declared("GET", PATH, &ex);
    assert_error(&ex, 409, "pin_not_set");
}

#[test]
fn scenario_topic_not_valid() {
    let mut rig = rig();
    installer_measurements::store(
        &mut rig,
        &installer_measurements::topics([("grid_power_topic", "meter/power")]),
    );
    store(&mut rig, &four());
    let before = stored(&rig);
    let ex = put(&mut rig, &doc(["car/soc", "car/#", "", ""], "km"));
    sample(SCHEMA, "invalid_topic", &ex);
    assert_field(&ex, "range_topic");
    let ex = put(&mut rig, &doc(["", "", "car/#", ""], "km"));
    assert_field(&ex, "charge_time_left_topic");
    // The same topic twice: the later of the two.
    let ex = put(&mut rig, &doc(["car/x", "", "", "car/x"], "km"));
    assert_field(&ex, "charge_limit_topic");
    // A measurement topic, and one under the stored base topic.
    let ex = put(&mut rig, &doc(["", "meter/power", "", ""], "km"));
    assert_field(&ex, "range_topic");
    let under = format!("{}/soc", rig.config.mqtt().base_topic);
    let ex = put(&mut rig, &doc([&under, "", "", ""], "km"));
    assert_field(&ex, "soc_topic");
    let ex = put(&mut rig, &doc(FOUR, "m"));
    assert_field(&ex, "range_unit");
    // Over its bound: 422 with the length bounds; far beyond it: 400.
    let ex = put(&mut rig, &doc([&"a".repeat(53), "", "", ""], "km"));
    let want = r#"{"error":{"code":"invalid_field","field":"soc_topic","min":0,"max":52}}"#;
    assert_eq!((ex.status, ex.body.as_str()), (422, want));
    let ex = put(&mut rig, &doc([&"a".repeat(200), "", "", ""], "km"));
    assert_error(&ex, 400, "invalid_body");
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), before);
}

/// The other direction: a measurement PUT cannot take a vehicle topic.
#[test]
fn a_measurement_put_cannot_take_a_vehicle_topic() {
    let mut rig = rig();
    store(&mut rig, &four());
    let body = installer_measurements::topics([("grid_voltage_topic", "car/range")]);
    let ex = installer_measurements::put(&mut rig, &body);
    assert_field(&ex, "grid_voltage_topic");
}

#[test]
fn a_malformed_body_is_refused() {
    let mut rig = rig();
    for body in [
        "not json".to_owned(),
        "{}".to_owned(),
        four().replace(r#""range_unit":"km","#, ""),
        four().replace(r#""car/limit""#, "null"),
        four().replace(r#""km""#, "1"),
        four().replace(r#"{"soc"#, r#"{"use_retained":true,"soc"#),
    ] {
        let ex = put(&mut rig, &body);
        assert_error(&ex, 400, "invalid_body");
    }
    assert!(!rig.flash(true), "nothing stored");
}

#[test]
fn scenario_refused_by_the_broker() {
    let mut rig = rig();
    store(&mut rig, &four());
    let session = SessionStatus {
        state: ConnectionState::Connected,
        vehicle_refused: 1 << Quantity::VehicleRange.index()
            | 1 << Quantity::VehicleChargeLimit.index(),
        ..SessionStatus::new()
    };
    let cells = ReadingCells::new();
    receive(&cells, 0, "62.4", false, 0);
    let ex = get_with(&mut rig, session, &cells, 3_000);
    sample(SCHEMA, "refused_by_the_broker", &ex);
    for want in [
        r#""mqtt_state":"connected""#,
        r#""soc":{"value_milli":62400,"age_ms":3000,"retained":false}"#,
        r#""refused":["range_topic","charge_limit_topic"]"#,
    ] {
        assert!(ex.body.contains(want), "{want}: {}", ex.body);
    }
    // They are those of the session: none once it ended.
    let ended = SessionStatus {
        state: ConnectionState::Backoff,
        ..session
    };
    let ex = get_with(&mut rig, ended, &cells, 3_000);
    assert!(ex.body.contains(r#""refused":[]"#), "{}", ex.body);
}

#[test]
fn scenario_too_early_or_busy() {
    let mut early = Rig::bare(Some(32_000), None);
    let ex = put(&mut early, &four());
    sample(SCHEMA, "image_not_confirmed", &ex);
    assert_error(&ex, 409, "image_not_confirmed");
    assert!(!early.config.writes_wait_for_mark(), "nothing queued");
    assert!(!early.flash(true), "nothing stored");

    // One job for the three resources, in both orders.
    let mut rig = rig();
    let measurements = installer_measurements::topics([("grid_power_topic", "meter/power")]);
    assert_eq!(stage(&mut rig, &four()), Ok(()));
    assert_error(&put(&mut rig, &four()), 503, "busy");
    let ex = installer_measurements::put(&mut rig, &measurements);
    assert_error(&ex, 503, "busy");
    rig.flash_all(true);
    assert_eq!(rig.mqtt_results, [Ok(())]);
    let staged = installer_measurements::stage(&mut rig, &measurements);
    assert_eq!(staged, Ok(()));
    assert_error(&put(&mut rig, &four()), 503, "busy");
    rig.flash_all(true);

    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    assert_error(&put(&mut rig, &four()), 503, "busy");
    drop(hold);
    rig.config.factory_reset(rig.now());
    assert_error(&put(&mut rig, &four()), 503, "busy");
}

#[test]
fn scenario_write_failed() {
    let mut rig = rig();
    store(&mut rig, &four());
    let before = stored(&rig);
    let cells = ReadingCells::new();
    receive(&cells, 0, "62", false, 0);
    let body = four().replace("car/soc", "car/other");
    let ex = put_with(&mut rig, &body, false, &cells);
    sample(SCHEMA, "storage_error", &ex);
    assert_error(&ex, 503, "storage_error");
    assert_eq!(rig.config.vehicle(), &before, "the running topics");
    let ex = get(&mut rig, &cells, 0);
    assert!(ex.body.contains(r#""value_milli":62000"#), "{}", ex.body);
}

/// The 200 reports no value received before it; the meter readings stay (I8).
#[test]
fn a_put_clears_the_values_of_the_car_only() {
    let mut rig = rig();
    store(&mut rig, &four());
    let cells = ReadingCells::new();
    receive(&cells, 0, "62", false, 0);
    let power = [("meter/power", Quantity::GridPower)];
    let mut rx = SessionRx::new(cells.rev(), false);
    dispatch(&cells, &mut rx, &power, "meter/power", b"5000", false, 0);
    let ex = put_with(&mut rig, &doc(FOUR, "mi"), true, &cells);
    assert!(!ex.body.contains("value_milli"), "{}", ex.body);
    let readings = cells.snapshot().readings;
    assert!(readings[Quantity::GridPower.index()].is_some());
}

// ---- m3-http-inputs 2.3 ----

/// The four topics empty, and this list.
fn over_http(list: &str) -> String {
    let empty = doc([""; 4], "km");
    format!(
        r#"{},"http_inputs":{list}}}"#,
        empty.strip_suffix('}').expect("an object")
    )
}

#[test]
fn http_inputs_are_stored_kept_and_replaced() {
    for (n, name) in ["soc", "range", "charge_time_left", "charge_limit"]
        .into_iter()
        .enumerate()
    {
        let mut rig = rig();
        let ex = store(&mut rig, &over_http(&format!(r#"["{name}"]"#)));
        sample(SCHEMA, "http_inputs", &ex);
        assert_eq!(stored(&rig).http_inputs, 1 << n, "{name}");
        let shown = format!(r#""http_inputs":["{name}"],"mqtt_state""#);
        assert!(ex.body.contains(&shown), "{}", ex.body);
        // A client that does not know the field.
        store(&mut rig, &doc([""; 4], "mi"));
        assert_eq!(stored(&rig).http_inputs, 1 << n, "{name} kept");
        assert_eq!(get(&mut rig, &ReadingCells::new(), 0).status, 200);
        // It cannot take it back to MQTT without saying so; one that knows it can.
        assert_field(&put(&mut rig, &four()), "http_inputs");
        let four = four();
        let four = format!("{},{}", &four[..four.len() - 1], r#""http_inputs":[]}"#);
        store(&mut rig, &four);
        assert_eq!(stored(&rig).http_inputs, 0);
    }
}

#[test]
fn an_invalid_list_of_http_inputs_stores_nothing() {
    let mut rig = rig();
    for list in [
        r#"["soc","soc"]"#,
        r#"["soc","speed"]"#,
        r#"["grid_power"]"#,
        r#"["soc","solar_power"]"#,
    ] {
        assert_field(&put(&mut rig, &over_http(list)), "http_inputs");
    }
    for list in ["null", "{}", "[0]"] {
        assert_error(&put(&mut rig, &over_http(list)), 400, "invalid_body");
    }
    assert!(!rig.flash(true), "nothing stored");
}

/// I5: the choice for the car touches neither the choice nor the readings of the meter.
#[test]
fn a_store_of_the_car_keeps_the_meter() {
    let mut rig = rig();
    let volts = installer_measurements::topics([("grid_voltage_topic", "meter/v")]);
    let over_http_too = volts.replace('}', r#","http_inputs":["grid_power"]}"#);
    installer_measurements::store(&mut rig, &over_http_too);
    let mqtt = rig.config.mqtt().clone();
    let cells = ReadingCells::new();
    let list = [("meter/v", Quantity::GridVoltage)];
    let mut rx = SessionRx::new(cells.rev(), false);
    dispatch(&cells, &mut rx, &list, "meter/v", b"231", false, 0);
    let before = cells.snapshot().readings;
    let body = over_http(r#"["soc","range"]"#);
    assert_eq!(put_with(&mut rig, &body, true, &cells).status, 200);
    assert_eq!(rig.config.mqtt(), &mqtt);
    assert_eq!(cells.snapshot().readings, before);
}

#[test]
fn the_widest_document_fits_its_buffer() {
    // Four topics of 52 bytes that take 6 characters each in JSON.
    let wide = ["\u{1}", "\u{2}", "\u{3}", "\u{4}"].map(|c| c.repeat(52));
    let settings = validate_vehicle(&VehicleInput {
        soc_topic: &wide[0],
        range_topic: &wide[1],
        range_unit: "km",
        charge_time_left_topic: &wide[2],
        charge_limit_topic: &wide[3],
    })
    .expect("valid topics");
    let cells = ReadingCells::new();
    for topic in 0..4 {
        receive(&cells, topic, "-2147483.648", false, 0);
    }
    let view = VehicleResource {
        settings: &settings,
        session: SessionStatus {
            state: ConnectionState::Connected,
            vehicle_refused: Quantity::VEHICLE_BITS,
            ..SessionStatus::new()
        },
        cells: &cells,
        now_ms: u64::MAX,
    };
    // `exchange` renders into `STATE_BUF` bytes and panics if the body does not fit.
    let ex = exchange(|b| render_vehicle(&view, b));
    assert_eq!(ex.body.matches("-2147483648").count(), 4);
    assert_eq!(ex.body.len(), 1_838);
}
