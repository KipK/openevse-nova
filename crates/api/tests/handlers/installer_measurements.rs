//! `m2-measurements-page` task 2.2: `installer/measurements` (topics, `use_retained`, readings),
//! L1, through the [`Rig`] of `installer` and the helpers of `installer_mqtt`.
use api::auth::Access;
use api::error::ApiError;
use api::mqtt::dispatch::{configured_bits, dispatch, ReadingCells, SessionRx};
use api::mqtt::resource::{
    render_measurements, render_put_measurements, stage_measurements, stage_mqtt, ConnectionState,
    MqttView, SessionStatus,
};
use api::route::{Call, InstallerCall};
use config::RecordKey;
use evse_core::charger::{Command, Mode};
use evse_core::measurement::Quantity;

use crate::contract::assert_declared;
use crate::installer::Rig;
use crate::installer_mqtt::{apply, rig, stored, DEVICE_ID};
use crate::samples::{error_exchange, exchange, sample, Exchange};

const PATH: &str = "/api/v1/installer/measurements";

/// Field name, quantity and a topic of each measurement with a number, all distinct.
const EIGHT: [(&str, Quantity, &str); 8] = [
    ("grid_power_topic", Quantity::GridPower, "meter/power"),
    ("grid_current_l1_topic", Quantity::GridCurrentL1, "meter/l1"),
    ("grid_current_l2_topic", Quantity::GridCurrentL2, "meter/l2"),
    ("grid_current_l3_topic", Quantity::GridCurrentL3, "meter/l3"),
    ("grid_voltage_topic", Quantity::GridVoltage, "meter/volts"),
    (
        "grid_power_limit_topic",
        Quantity::GridPowerLimit,
        "meter/limit",
    ),
    (
        "battery_power_topic",
        Quantity::BatteryPower,
        "meter/battery",
    ),
    ("solar_power_topic", Quantity::SolarPower, "meter/solar"),
];

/// A PUT document with these topics; the other required ones are empty.
pub fn topics<const N: usize>(set: [(&str, &str); N]) -> String {
    let mut fields: Vec<(&str, &str)> = EIGHT[..5].iter().map(|(f, _, _)| (*f, "")).collect();
    for (field, topic) in set {
        match fields.iter_mut().find(|(f, _)| *f == field) {
            Some(slot) => slot.1 = topic,
            None => fields.push((field, topic)),
        }
    }
    let body: Vec<String> = fields
        .iter()
        .map(|(f, t)| format!(r#""{f}":"{t}""#))
        .collect();
    format!("{{{}}}", body.join(","))
}

fn eight() -> String {
    topics(EIGHT.map(|(field, _, topic)| (field, topic)))
}

/// `doc` with `extra` fields appended (each part starts with a comma).
fn with(doc: &str, extra: &str) -> String {
    format!("{}{extra}}}", doc.strip_suffix('}').expect("an object"))
}

/// A message on `meter/l1` of a session with the option `use_retained`, received at `at_ms`.
fn receive(cells: &ReadingCells, use_retained: bool, value: &str, retain: bool, at_ms: u64) {
    let l1 = [("meter/l1", Quantity::GridCurrentL1)];
    let mut rx = SessionRx::new(cells.rev(), use_retained);
    dispatch(
        cells,
        &mut rx,
        &l1,
        "meter/l1",
        value.as_bytes(),
        retain,
        at_ms,
    );
}

/// The stored topics paired with their quantities, as the firmware builds its subscribe list.
fn subscribed(settings: &config::MqttSettings) -> Vec<(&str, Quantity)> {
    settings
        .topics()
        .into_iter()
        .map(|(_, t)| t)
        .zip(Quantity::ALL)
        .collect()
}

fn view_of<'a>(
    rig: &'a Rig,
    session: SessionStatus,
    cells: &'a ReadingCells,
    now_ms: u64,
) -> MqttView<'a> {
    MqttView {
        settings: rig.config.mqtt(),
        session,
        cells,
        now_ms,
        certificate_set: false,
    }
}

fn get_with(rig: &mut Rig, session: SessionStatus, cells: &ReadingCells, now_ms: u64) -> Exchange {
    let ex = rig
        .installer_call("GET", PATH, "", |rig, call, authorized| {
            let Call::Installer(InstallerCall::GetMeasurements(gated), _) = call else {
                panic!("not the measurements GET")
            };
            gated.open(authorized)?;
            let view = view_of(rig, session, cells, now_ms);
            Ok(exchange(|b| render_measurements(&view, b)))
        })
        .unwrap_or_else(error_exchange);
    assert_declared("GET", PATH, &ex);
    ex
}

pub fn get(rig: &mut Rig, cells: &ReadingCells, now_ms: u64) -> Exchange {
    get_with(rig, SessionStatus::new(), cells, now_ms)
}

pub fn stage(rig: &mut Rig, body: &str) -> Result<(), ApiError> {
    rig.installer_call("PUT", PATH, body, |rig, call, authorized| {
        let Call::Installer(InstallerCall::PutMeasurements(gated), _) = call else {
            panic!("not the measurements PUT")
        };
        let update = gated.open(authorized)?;
        rig.mqtt_results.clear();
        stage_measurements(&mut rig.config, rig.slots, update)
    })
}

/// `PUT installer/measurements` as the glue runs it: router, session, stage, flash writer, the
/// applier, then the stored document with the same `cells`.
pub fn put_with(rig: &mut Rig, body: &str, flash_ok: bool, cells: &ReadingCells) -> Exchange {
    let result = stage(rig, body).and_then(|()| {
        rig.flash_all(flash_ok);
        rig.mqtt_results.pop().expect("one verdict")
    });
    apply(rig, cells, &result);
    let view = view_of(rig, SessionStatus::new(), cells, 0);
    let ex = exchange(|b| render_put_measurements(result, &view, b));
    assert_declared("PUT", PATH, &ex);
    ex
}

pub fn put(rig: &mut Rig, body: &str) -> Exchange {
    put_with(rig, body, true, &ReadingCells::new())
}

/// A PUT that must be stored.
pub fn store(rig: &mut Rig, body: &str) -> Exchange {
    let ex = put(rig, body);
    assert_eq!(ex.status, 200, "{}", ex.body);
    ex
}

pub fn assert_field(ex: &Exchange, field: &str) {
    let want = format!(r#"{{"error":{{"code":"invalid_field","field":"{field}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (422, want.as_str()));
}

#[test]
fn scenario_reading_shown_with_its_age() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    receive(&cells, false, "12", false, 10_000);
    let ex = get(&mut rig, &cells, 13_000);
    sample("InstallerMeasurements", "reading_with_age", &ex);
    assert!(
        ex.body
            .contains(r#""grid_current_l1":{"value_milli":12000,"age_ms":3000,"retained":false}"#),
        "{}",
        ex.body
    );
    // Quantities nothing arrived for are null.
    assert!(ex.body.contains(r#""grid_power":null"#), "{}", ex.body);
}

#[test]
fn scenario_retained_reading_marked() {
    let mut rig = rig();
    store(&mut rig, &with(&eight(), r#","use_retained":true"#));
    let cells = ReadingCells::new();
    receive(&cells, true, "12", true, 10_000);
    let ex = get(&mut rig, &cells, 13_000);
    sample("InstallerMeasurements", "retained_reading", &ex);
    assert!(ex.body.contains(r#""use_retained":true"#), "{}", ex.body);
    // `age_ms` is the age of the receipt; the mark says it is not the age of the measurement.
    assert!(
        ex.body
            .contains(r#""grid_current_l1":{"value_milli":12000,"age_ms":3000,"retained":true}"#),
        "{}",
        ex.body
    );
    // A live message replaces it and clears the mark.
    receive(&cells, true, "13", false, 14_000);
    let ex = get(&mut rig, &cells, 15_000);
    assert!(
        ex.body
            .contains(r#""grid_current_l1":{"value_milli":13000,"age_ms":1000,"retained":false}"#),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_dynamic_power_limit_reading() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    let mut rx = SessionRx::new(cells.rev(), true);
    let topic = [("meter/limit", Quantity::GridPowerLimit)];
    dispatch(
        &cells,
        &mut rx,
        &topic,
        "meter/limit",
        b"4000",
        true,
        10_000,
    );
    let ex = get(&mut rig, &cells, 15_000);
    sample("InstallerMeasurements", "power_limit_reading", &ex);
    assert!(
        ex.body.contains(
            r#""grid_power_limit":{"value_milli":4000000,"age_ms":5000,"retained":true}"#
        ),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_measurements_during_an_upload() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    receive(&cells, false, "12", false, 1_000);
    let session = SessionStatus {
        state: ConnectionState::Yielded,
        ..SessionStatus::new()
    };
    let ex = get_with(&mut rig, session, &cells, 21_000);
    sample("InstallerMeasurements", "yielded", &ex);
    assert!(ex.body.contains(r#""mqtt_state":"yielded""#), "{}", ex.body);
    assert!(
        ex.body.contains(r#""value_milli":12000,"age_ms":20000"#),
        "{}",
        ex.body
    );
}

#[test]
fn a_refused_payload_shows_its_error_and_never_the_old_value() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    receive(&cells, false, "12", false, 1_000);
    receive(&cells, false, "unavailable", false, 2_000);
    let ex = get(&mut rig, &cells, 2_500);
    sample("InstallerMeasurements", "reading_error", &ex);
    assert!(
        ex.body.contains(
            r#""grid_current_l1":{"error":"not_a_number","age_ms":500,"retained":false}"#
        ),
        "{}",
        ex.body
    );
    assert!(!ex.body.contains("value_milli"), "{}", ex.body);
}

#[test]
fn a_reading_from_the_future_has_age_zero() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    receive(&cells, false, "1", false, 5_000);
    let ex = get(&mut rig, &cells, 4_000);
    assert!(ex.body.contains(r#""age_ms":0"#), "{}", ex.body);
}

/// INV2: eight distinct topics and eight distinct readings come back under their own names.
#[test]
fn each_topic_and_reading_comes_back_under_its_own_name() {
    let mut rig = rig();
    let cells = ReadingCells::new();
    let ex = put_with(&mut rig, &eight(), true, &cells);
    assert_eq!(ex.status, 200, "{}", ex.body);
    let settings = stored(&rig);
    let mut rx = SessionRx::new(cells.rev(), false);
    // A distinct payload on each topic: 1 to 8.
    for (n, (_, _, topic)) in EIGHT.iter().enumerate() {
        let payload = (n + 1).to_string();
        let list = subscribed(&settings);
        dispatch(&cells, &mut rx, &list, topic, payload.as_bytes(), false, 0);
    }
    let ex = get(&mut rig, &cells, 0);
    for (n, (field, _, topic)) in EIGHT.iter().enumerate() {
        let reading = field.strip_suffix("_topic").expect("a topic field");
        let value = (n + 1) * 1000;
        for want in [
            format!(r#""{field}":"{topic}""#),
            format!(r#""{reading}":{{"value_milli":{value},"#),
        ] {
            assert!(ex.body.contains(&want), "{want}: {}", ex.body);
        }
    }
}

/// INV4: the 200 of either PUT reports no reading received before it, and the session of before
/// cannot bring one back.
#[test]
fn no_earlier_reading_is_reported_after_the_200_of_either_put() {
    let mut rig = rig();
    store(&mut rig, &eight());
    let cells = ReadingCells::new();
    let empty = r#""readings":{"grid_power":null,"grid_current_l1":null,"grid_current_l2":null,"grid_current_l3":null,"grid_voltage":null,"grid_power_limit":null,"battery_power":null,"solar_power":null,"grid_overrun":null}"#;
    for connection in [false, true] {
        let mut old = SessionRx::new(cells.rev(), false);
        let l1 = [("meter/l1", Quantity::GridCurrentL1)];
        dispatch(&cells, &mut old, &l1, "meter/l1", b"12", false, 0);
        assert!(!get(&mut rig, &cells, 0).body.contains(empty));
        if connection {
            let body = r#"{"enabled":false,"host":"","port":1883,"protocol":"5","client_id":"","user":"","base_topic":"nova/x"}"#;
            let result = rig
                .installer_call("PUT", "/api/v1/installer/mqtt", body, |rig, call, auth| {
                    let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
                        panic!("not the MQTT PUT")
                    };
                    let update = gated.open(auth)?;
                    rig.mqtt_results.clear();
                    stage_mqtt(&mut rig.config, rig.slots, update, DEVICE_ID)
                })
                .and_then(|()| {
                    rig.flash_all(true);
                    rig.mqtt_results.pop().expect("one verdict")
                });
            assert_eq!(result, Ok(()));
            apply(&rig, &cells, &result);
        } else {
            let ex = put_with(&mut rig, &eight(), true, &cells);
            assert_eq!(ex.status, 200, "{}", ex.body);
            assert!(ex.body.contains(empty), "{}", ex.body);
        }
        dispatch(&cells, &mut old, &l1, "meter/l1", b"13", false, 1);
        let ex = get(&mut rig, &cells, 1);
        assert!(ex.body.contains(empty), "{}", ex.body);
    }
}

#[test]
fn scenario_measurements_without_an_installer_session() {
    let mut rig = rig();
    store(&mut rig, &eight());
    for (method, body) in [("GET", String::new()), ("PUT", eight())] {
        let req = crate::samples::request(method, PATH, &body);
        let call = crate::samples::route(&req).expect("routed");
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
            assert!(!ex.body.contains("meter/"), "no topic");
        }
    }
    // An unclaimed unit: 409 pin_not_set.
    let mut unclaimed = Rig::boot(Default::default());
    let e = unclaimed
        .auth
        .authorize(Access::SESSION, None, unclaimed.now())
        .expect_err("refused");
    let ex = error_exchange(e);
    assert_declared("GET", PATH, &ex);
    assert_eq!(ex.status, 409);
}

#[test]
fn scenario_topic_stored() {
    let mut rig = rig();
    store(&mut rig, &eight());
    let before = stored(&rig);
    let cells = ReadingCells::new();
    receive(&cells, false, "12", false, 0);
    let body = eight().replace("meter/power", "home/meter/power");
    let ex = put_with(&mut rig, &body, true, &cells);
    sample("InstallerMeasurements", "topic_stored", &ex);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""grid_power_topic":"home/meter/power""#));
    assert!(!ex.body.contains("value_milli"), "{}", ex.body);
    // The connection is unchanged.
    let mut expected = before;
    expected.measurements.grid_power_topic = "home/meter/power".try_into().expect("fits");
    assert_eq!(stored(&rig), expected);
}

#[test]
fn scenario_invalid_topic() {
    let mut rig = rig();
    store(&mut rig, &eight());
    let before = stored(&rig);
    let ex = put(&mut rig, &eight().replace("meter/l1", "meter/#"));
    sample("InstallerMeasurements", "invalid_topic", &ex);
    assert_field(&ex, "grid_current_l1_topic");
    // Over its bound: 422 with the length bounds; far beyond the bound: 400.
    let ex = put(&mut rig, &eight().replace("meter/l1", &"a".repeat(53)));
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (
            422,
            r#"{"error":{"code":"invalid_field","field":"grid_current_l1_topic","min":0,"max":52}}"#
        )
    );
    let ex = put(&mut rig, &eight().replace("meter/l1", &"a".repeat(200)));
    assert_eq!(ex.status, 400);
    // Under the stored base topic: the topic is the refused field.
    let under = format!("{}/volts", before.base_topic);
    let ex = put(&mut rig, &eight().replace("meter/volts", &under));
    assert_field(&ex, "grid_voltage_topic");
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), before);
}

#[test]
fn a_malformed_body_is_refused() {
    let mut rig = rig();
    let cases = [
        "not json".to_string(),
        "{}".to_string(),
        with(&eight(), r#","enabled":true"#),
        with(&topics([]), r#","use_retained":"yes""#),
        eight().replace(r#""grid_voltage_topic":"meter/volts","#, ""),
        eight().replace(r#""meter/limit""#, "null"),
    ];
    for body in cases {
        let ex = put(&mut rig, &body);
        sample("InstallerMeasurements", "invalid_body", &ex);
        assert_eq!(
            (ex.status, ex.body.as_str()),
            (400, r#"{"error":{"code":"invalid_body"}}"#),
            "{body}"
        );
    }
    assert!(!rig.flash(true), "nothing stored");
}

#[test]
fn scenario_topic_omitted_in_a_put() {
    let mut rig = rig();
    store(&mut rig, &eight());
    // Another topic changes, so the write is not a no-op.
    let omitted = eight()
        .replace(r#","grid_power_limit_topic":"meter/limit""#, "")
        .replace("meter/power", "meter/other");
    let ex = store(&mut rig, &omitted);
    sample("InstallerMeasurements", "power_limit_topic_kept", &ex);
    assert_eq!(
        stored(&rig).measurements.grid_power_limit_topic.as_str(),
        "meter/limit"
    );
    // A kept topic that a new one now collides with is refused, and nothing is stored.
    let ex = put(&mut rig, &omitted.replace("meter/volts", "meter/limit"));
    assert_field(&ex, "grid_power_limit_topic");
    assert_eq!(
        stored(&rig).measurements.grid_voltage_topic.as_str(),
        "meter/volts"
    );
    // `""` clears it.
    store(&mut rig, &with(&omitted, r#","grid_power_limit_topic":"""#));
    assert!(stored(&rig).measurements.grid_power_limit_topic.is_empty());
}

#[test]
fn scenario_retained_option_omitted() {
    let mut rig = rig();
    let ex = store(&mut rig, &with(&eight(), r#","use_retained":true"#));
    sample("InstallerMeasurements", "retained_option_on", &ex);
    assert!(stored(&rig).measurements.use_retained);
    // A client that does not know the option turns it off rather than keeping it silently.
    let ex = store(&mut rig, &eight());
    sample("InstallerMeasurements", "retained_option_omitted", &ex);
    assert!(ex.body.contains(r#""use_retained":false"#), "{}", ex.body);
    assert!(!stored(&rig).measurements.use_retained);
}

#[test]
fn scenario_measurements_before_the_image_mark() {
    let mut rig = Rig::bare(Some(32_000), None);
    let ex = put(&mut rig, &eight());
    sample("InstallerMeasurements", "image_not_confirmed", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (409, r#"{"error":{"code":"image_not_confirmed"}}"#)
    );
    assert!(!rig.config.writes_wait_for_mark(), "nothing queued");
    assert!(!rig.flash(true), "nothing stored");
    assert!(!rig.flash.contains_key(&(RecordKey::Mqtt as u8)));
}

#[test]
fn scenario_write_failed() {
    let mut rig = rig();
    store(&mut rig, &eight());
    let before = stored(&rig);
    let cells = ReadingCells::new();
    receive(&cells, false, "12", false, 0);
    let body = eight().replace("meter/power", "meter/other");
    let ex = put_with(&mut rig, &body, false, &cells);
    sample("InstallerMeasurements", "storage_error", &ex);
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"storage_error"}}"#)
    );
    assert_eq!(rig.config.mqtt(), &before, "the running topics");
    let ex = get(&mut rig, &cells, 0);
    assert!(ex.body.contains(r#""value_milli":12000"#), "{}", ex.body);
}

#[test]
fn a_put_while_busy_or_resetting_is_503() {
    let mut rig = rig();
    // A job still staged: 503 busy, nothing queued behind it.
    assert_eq!(stage(&mut rig, &eight()), Ok(()));
    let ex = put(&mut rig, &eight());
    assert_eq!(
        (ex.status, ex.body.as_str()),
        (503, r#"{"error":{"code":"busy"}}"#)
    );
    rig.flash_all(true);
    let hold = rig
        .slots
        .submit_exclusive(Command::SetMode(Mode::Off), rig.now())
        .expect("latched");
    assert_eq!(put(&mut rig, &eight()).status, 503);
    drop(hold);
    rig.config.factory_reset(rig.now());
    assert_eq!(put(&mut rig, &eight()).status, 503);
}

#[test]
fn the_widest_document_fits_its_buffer() {
    // What a PUT can store: `MAX_BODY` bounds its escaped bytes, and the four optional topics,
    // each stored by an earlier PUT, come on top. Every reading at its widest.
    let mut rig = rig();
    let optional = EIGHT[5..].iter().map(|(field, _, _)| *field);
    // Characters that JSON has no short escape for.
    for (n, field) in [5, 6, 7, 14]
        .into_iter()
        .zip(optional.chain(["grid_overrun_topic"]))
    {
        let kept = format!(r"\u{n:04x}").repeat(52);
        store(&mut rig, &topics([(field, kept.as_str())]));
    }
    // Five distinct topics of 52 bytes, filling the body: 23 bytes of 6 characters each.
    let five: Vec<String> = (1..=5)
        .map(|n| format!("{}{}", format!(r"\u000{n}").repeat(23), "x".repeat(29)))
        .collect();
    let body = topics(core::array::from_fn::<_, 5, _>(|i| {
        (EIGHT[i].0, five[i].as_str())
    }));
    let mut body = with(&body, r#","use_retained":false,"grid_overrun_delay_s":60"#);
    // The rest of the body in more 6-character bytes.
    while body.len() + 5 <= api::guard::MAX_BODY {
        body = body.replacen('x', r"\u0006", 1);
    }
    // And the last few in 2-character ones.
    while body.len() < api::guard::MAX_BODY {
        body = body.replacen('x', r#"\""#, 1);
    }
    store(&mut rig, &body);
    let cells = ReadingCells::new();
    let settings = stored(&rig);
    let mut list = subscribed(&settings);
    list.push((&settings.measurements.overrun.topic, Quantity::GridOverrun));
    // The longest of its two forms is the error, which this payload is.
    for (t, _) in &list {
        // The widest number (longer than any error), live: `false` is wider than `true`.
        let mut rx = SessionRx::new(cells.rev(), false);
        dispatch(&cells, &mut rx, &list, t, b"-2147483.648", false, 0);
    }
    let session = SessionStatus {
        state: ConnectionState::WaitingNetwork,
        ..SessionStatus::new()
    };
    // `exchange` renders into `STATE_BUF` bytes and panics if the body does not fit.
    let ex = get_with(&mut rig, session, &cells, u64::MAX);
    assert_eq!(ex.status, 200);
    assert_eq!(ex.body.matches("-2147483648").count(), 8);
    assert_eq!(ex.body.matches(r#""retained":false"#).count(), 9);
    assert!(ex
        .body
        .contains(r#""grid_overrun":{"error":"not_a_number""#));
    assert_eq!(ex.body.matches(r"\u00").count(), {
        body.matches(r"\u00").count() + 4 * 52
    });
    assert_eq!(ex.body.len(), 3_251);
}

// ---- m2-solar-divert 4.1, 4.2 ----

#[test]
fn scenario_battery_power_not_configured() {
    let mut rig = rig();
    store(&mut rig, &topics([("grid_power_topic", "meter/power")]));
    let mut settings = stored(&rig);
    settings.enabled = true;
    // Only the grid power is subscribed to; the two others are never received.
    assert_eq!(configured_bits(&settings), 1 << Quantity::GridPower.index());
    let cells = ReadingCells::new();
    let ex = get(&mut rig, &cells, 0);
    for want in [
        r#""battery_power_topic":"""#,
        r#""solar_power_topic":"""#,
        r#""battery_power":null"#,
        r#""solar_power":null"#,
    ] {
        assert!(ex.body.contains(want), "{want}: {}", ex.body);
    }
}

/// `mqtt` spec: "Battery power" and "Solar power for the car".
#[test]
fn scenario_battery_power_and_solar_power_payloads() {
    let mut rig = rig();
    store(&mut rig, &eight());
    let settings = stored(&rig);
    let list = subscribed(&settings);
    let cells = ReadingCells::new();
    let mut rx = SessionRx::new(cells.rev(), false);
    dispatch(&cells, &mut rx, &list, "meter/battery", b"-800", false, 0);
    dispatch(&cells, &mut rx, &list, "meter/solar", b"3120.5", false, 0);
    let ex = get(&mut rig, &cells, 0);
    sample("InstallerMeasurements", "solar_readings", &ex);
    for want in [
        r#""battery_power":{"value_milli":-800000,"#,
        r#""solar_power":{"value_milli":3120500,"#,
    ] {
        assert!(ex.body.contains(want), "{want}: {}", ex.body);
    }
}

#[test]
fn scenario_client_that_does_not_know_them() {
    let mut rig = rig();
    store(&mut rig, &eight());
    let known = topics(core::array::from_fn::<_, 5, _>(|i| {
        (EIGHT[i].0, EIGHT[i].2)
    }))
    .replace("meter/power", "meter/other");
    let ex = store(&mut rig, &known);
    sample("InstallerMeasurements", "solar_topics_kept", &ex);
    let m = stored(&rig).measurements;
    assert_eq!(m.battery_power_topic.as_str(), "meter/battery");
    assert_eq!(m.solar_power_topic.as_str(), "meter/solar");
    // A new topic that collides with a kept one is refused; `""` clears.
    let ex = put(&mut rig, &known.replace("meter/volts", "meter/battery"));
    assert_field(&ex, "battery_power_topic");
    store(
        &mut rig,
        &with(
            &known,
            r#","battery_power_topic":"","solar_power_topic":"""#,
        ),
    );
    let m = stored(&rig).measurements;
    assert!(m.battery_power_topic.is_empty() && m.solar_power_topic.is_empty());
}

// ---- m3-http-inputs 2.3 ----

fn select(rig: &Rig) -> u8 {
    stored(rig).measurements.http_inputs
}

#[test]
fn scenario_different_sources() {
    let mut rig = rig();
    let volts = topics([("grid_voltage_topic", "meter/v")]);
    // In any order; answered in the order of `readings`.
    let body = with(&volts, r#","http_inputs":["grid_current_l1","grid_power"]"#);
    let ex = store(&mut rig, &body);
    sample("InstallerMeasurements", "http_inputs", &ex);
    let shown = r#""http_inputs":["grid_power","grid_current_l1"],"mqtt_state""#;
    assert!(ex.body.contains(shown), "{}", ex.body);
    let cells = ReadingCells::new();
    assert!(get(&mut rig, &cells, 0).body.contains(shown), "read back");
    assert_eq!(select(&rig), 0b11);
    assert_eq!(
        stored(&rig).measurements.grid_voltage_topic.as_str(),
        "meter/v"
    );
}

/// Each name is the bit of its own reading.
#[test]
fn each_http_input_is_stored_under_its_own_bit() {
    for (n, (field, _, _)) in EIGHT.iter().enumerate() {
        let mut rig = rig();
        let name = field.strip_suffix("_topic").expect("a topic field");
        let list = format!(r#","http_inputs":["{name}"]"#);
        let ex = store(&mut rig, &with(&topics([]), &list));
        assert_eq!(select(&rig), 1 << n, "{name}");
        assert!(ex.body.contains(&list[1..]), "{}", ex.body);
    }
}

#[test]
fn scenario_existing_client_keeps_the_http_inputs() {
    let mut rig = rig();
    let chosen = r#","http_inputs":["grid_power","solar_power"]"#;
    store(&mut rig, &with(&topics([]), chosen));
    // Neither the list nor the optional topic of one of them.
    let ex = store(&mut rig, &topics([("grid_voltage_topic", "meter/v")]));
    sample("InstallerMeasurements", "http_inputs_kept", &ex);
    assert_eq!(select(&rig), 0b1000_0001);
    assert!(ex.body.contains(&chosen[1..]), "{}", ex.body);
    // An empty list is a choice.
    store(&mut rig, &with(&topics([]), r#","http_inputs":[]"#));
    assert_eq!(select(&rig), 0);
}

#[test]
fn a_measurement_moves_back_to_mqtt() {
    let mut rig = rig();
    store(
        &mut rig,
        &with(
            &topics([]),
            r#","http_inputs":["grid_power","solar_power"]"#,
        ),
    );
    let moved = topics([("grid_power_topic", "meter/power")]);
    let ex = store(&mut rig, &with(&moved, r#","http_inputs":["solar_power"]"#));
    assert_eq!(select(&rig), 0b1000_0000);
    assert!(ex.body.contains(r#""grid_power_topic":"meter/power""#));
}

#[test]
fn scenario_invalid_list() {
    let mut rig = rig();
    store(&mut rig, &topics([("solar_power_topic", "meter/solar")]));
    let before = stored(&rig);
    let empty = topics([]);
    for (body, list) in [
        (&empty, r#"["grid_power","power"]"#),
        (&empty, r#"["power","grid_power"]"#),
        (&empty, r#"[""]"#),
        (&empty, r#"["grid_power","grid_power"]"#),
        // Of the other resource, a topic field, and another spelling.
        (&empty, r#"["soc"]"#),
        (&empty, r#"["grid_power_topic"]"#),
        (&empty, r#"["Grid_power"]"#),
        // Longer than any list that is right.
        (&empty, &format!("[{}]", [r#""x""#; 60].join(","))),
        // A topic given here, then one kept.
        (
            &topics([("grid_power_topic", "meter/p")]),
            r#"["grid_power"]"#,
        ),
        (&empty, r#"["solar_power"]"#),
    ] {
        let ex = put(&mut rig, &with(body, &format!(r#","http_inputs":{list}"#)));
        sample("InstallerMeasurements", "invalid_http_inputs", &ex);
        assert_field(&ex, "http_inputs");
    }
    for list in [
        "null",
        r#""grid_power""#,
        "1",
        "[1]",
        "[null]",
        r#"[["grid_power"]]"#,
    ] {
        let ex = put(
            &mut rig,
            &with(&empty, &format!(r#","http_inputs":{list}"#)),
        );
        assert_eq!(ex.status, 400, "{list}");
    }
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(stored(&rig), before);

    // The other way: a topic for a measurement that is kept on HTTP.
    store(
        &mut rig,
        &with(
            &empty,
            r#","solar_power_topic":"","http_inputs":["grid_power"]"#,
        ),
    );
    let ex = put(&mut rig, &topics([("grid_power_topic", "meter/power")]));
    assert_field(&ex, "http_inputs");
}

/// Eight topics of 52 bytes.
fn long_topics() -> (Vec<String>, String) {
    let long: Vec<String> = (0..8).map(|n| format!("m{n}/{}", "x".repeat(49))).collect();
    let body = topics(core::array::from_fn::<_, 8, _>(|i| {
        (EIGHT[i].0, long[i].as_str())
    }));
    (long, with(&body, r#","use_retained":false"#))
}

/// `PUT installer/mqtt` with every connection text at its longest, as far as the stage.
fn put_longest_connection(rig: &mut Rig) -> Result<(), ApiError> {
    let body = format!(
        r#"{{"enabled":true,"host":"{}.{}","port":65535,"protocol":"3.1.1","client_id":"{}","user":"{}","password":"{}","base_topic":"{}"}}"#,
        "a".repeat(32),
        "b".repeat(31),
        "c".repeat(23),
        "u".repeat(32),
        "p".repeat(64),
        "b".repeat(32),
    );
    rig.installer_call("PUT", "/api/v1/installer/mqtt", &body, |rig, call, auth| {
        let Call::Installer(InstallerCall::PutMqtt(gated), _) = call else {
            panic!("not the MQTT PUT")
        };
        let update = gated.open(auth)?;
        rig.mqtt_results.clear();
        stage_mqtt(&mut rig.config, rig.slots, update, DEVICE_ID)
    })
    .and_then(|()| {
        rig.flash_all(true);
        rig.mqtt_results.pop().expect("one verdict")
    })
}

fn texts_too_long(over_bytes: u16) -> String {
    format!(r#"{{"error":{{"code":"texts_too_long","over_bytes":{over_bytes}}}}}"#)
}

#[test]
fn a_put_of_eight_long_topics_fits_a_request() {
    let (long, body) = long_topics();
    assert!(body.len() <= api::guard::MAX_BODY, "{} B", body.len());
    let mut rig = rig();
    store(&mut rig, &body);
    let settings = stored(&rig);
    let stored: Vec<&str> = subscribed(&settings).iter().map(|(t, _)| *t).collect();
    assert_eq!(stored, long);
}

#[test]
fn scenario_topics_too_long_together() {
    let mut rig = rig();
    put_longest_connection(&mut rig).expect("stored");
    store(&mut rig, &topics([("grid_power_topic", "meter/power")]));
    let before = stored(&rig);
    let cells = ReadingCells::new();
    receive(&cells, false, "12", false, 0);
    let ex = put_with(&mut rig, &long_topics().1, true, &cells);
    sample("InstallerMeasurements", "texts_too_long", &ex);
    assert_eq!((ex.status, ex.body), (422, texts_too_long(98)));
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(rig.config.mqtt(), &before);
    let ex = get(&mut rig, &cells, 0);
    assert!(ex.body.contains(r#""value_milli":12000"#), "{}", ex.body);
}

#[test]
fn scenario_connection_texts_too_long_for_the_stored_topics() {
    let mut rig = rig();
    store(&mut rig, &long_topics().1);
    let before = stored(&rig);
    let e = put_longest_connection(&mut rig).expect_err("refused");
    let ex = error_exchange(e);
    assert_declared("PUT", "/api/v1/installer/mqtt", &ex);
    sample("InstallerMqtt", "texts_too_long", &ex);
    assert_eq!(ex.status, 422);
    assert!(ex
        .body
        .starts_with(r#"{"error":{"code":"texts_too_long","over_bytes":"#));
    assert!(!rig.flash(true), "nothing stored");
    assert_eq!(rig.config.mqtt(), &before);
}
