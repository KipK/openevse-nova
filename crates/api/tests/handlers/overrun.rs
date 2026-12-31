//! `m5-overrun-signal` group 3, L1: the overrun signal through the hand-off over MQTT and HTTP, the
//! measurements resource and the reason shown. Its two steps are tested in `evse-core`.
use api::guard::MAX_BODY;
use api::mqtt::dispatch::{Dispatched, SessionRx};
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::{Fallback, Settings as Shedding};
use Quantity::{GridOverrun, GridPower};

use crate::input_reports::{assert_field, live, Unit, ACCEPTED, METER};
use crate::installer_measurements::{self, get, put, store, topics};
use crate::installer_mqtt::{rig, stored};
use crate::samples::sample;

const SHEDDING: Shedding = Shedding {
    enabled: true,
    power_limit_w: 9_000,
    rise_filter_s: 7,
    refresh_delay_s: 60,
    ..Shedding::DISABLED
};

/// `{"grid_power_topic":...}` with these members appended.
fn body(extra: &str) -> String {
    let doc = topics([("grid_power_topic", "meter/power")]);
    format!("{},{extra}}}", doc.strip_suffix('}').expect("an object"))
}

fn signal(unit: &Unit) -> Option<Result<i32, PayloadError>> {
    unit.reading(GridOverrun).map(|r| r.value_milli())
}

/// S6: a replay has no age, so it says neither on nor off, whatever the option.
#[test]
fn scenario_retained_overrun_signal() {
    for use_retained in [false, true] {
        let unit = Unit::new(&[], &[GridOverrun]);
        let mut rx = SessionRx::new(unit.cells.rev(), use_retained);
        let replay = |rx: &mut SessionRx, payload| unit.receive_in(rx, GridOverrun, payload, true);
        assert_eq!(replay(&mut rx, "ON"), Dispatched::RetainedDropped);
        assert_eq!(signal(&unit), None);
        assert_eq!(unit.cells.counters().retained_dropped, 1);
        unit.receive_in(&mut rx, GridOverrun, "ON", false);
        let on = unit.reading(GridOverrun);
        for payload in ["OFF", "ON", "unavailable"] {
            assert_eq!(replay(&mut rx, payload), Dispatched::RetainedDropped);
        }
        assert_eq!(unit.reading(GridOverrun), on, "{use_retained}");
        assert_eq!(unit.cells.counters().retained_dropped, 4);
    }
}

#[test]
fn the_signal_topic_is_read_as_on_or_off() {
    let unit = Unit::new(&[], &[GridOverrun]);
    for (payload, value) in [("ON", 1_000), ("off", 0), ("True", 1_000), (" 1\n", 1_000)] {
        unit.receive(GridOverrun, payload, false);
        assert_eq!(signal(&unit), Some(Ok(value)), "{payload:?}");
    }
    for payload in ["unavailable", "2", "1.0", "", r#"{"state":"ON"}"#] {
        unit.receive(GridOverrun, payload, false);
        assert_eq!(
            signal(&unit),
            Some(Err(PayloadError::NotANumber)),
            "{payload:?}"
        );
    }
}

/// The delay travels with the readings, in the snapshot that core 1 takes.
#[test]
fn the_delay_is_in_the_snapshot_of_the_readings() {
    let mut unit = Unit::new(&[GridOverrun], &[]);
    assert_eq!(unit.cells.snapshot().overrun_delay_s, 15);
    let delayed = body(r#""grid_overrun_delay_s":20"#);
    installer_measurements::put_with(&mut unit.rig, &delayed, true, &unit.cells);
    assert_eq!(unit.cells.snapshot().overrun_delay_s, 20);
    unit.select_car(0, 0, "km");
    assert_eq!(unit.cells.snapshot().overrun_delay_s, 20);
}

#[test]
fn scenario_signal_with_a_reading() {
    let unit = Unit::new(&[GridPower, GridOverrun], &[]);
    unit.send(METER, r#"{"grid_overrun":true,"grid_power_w":9400}"#);
    let now = unit.rig.now();
    assert_eq!(unit.reading(GridOverrun), live(1_000, now));
    assert_eq!(unit.reading(GridPower), live(9_400_000, now));
    let before = unit.cells.snapshot();
    for (refused, status) in [
        (r#"{"grid_overrun":"on"}"#, 400),
        (r#"{"grid_overrun":1}"#, 400),
        (r#"{"grid_overrun":false,"grid_power_w":"high"}"#, 400),
    ] {
        assert_eq!(unit.post(METER, refused).status, status, "{refused}");
    }
    assert_eq!(unit.cells.snapshot(), before);
    let ex = unit.post(METER, r#"{"grid_overrun":null}"#);
    assert_eq!(ex.body, ACCEPTED);
    assert_eq!(
        unit.reading(GridOverrun),
        Some(RawReading::live(Err(PayloadError::Unavailable), now))
    );
}

#[test]
fn scenario_signal_over_mqtt_refuses_a_report() {
    let unit = Unit::new(&[GridPower], &[GridOverrun]);
    let ex = unit.post(METER, r#"{"grid_overrun":true}"#);
    sample("InputAccepted", "signal_over_mqtt", &ex);
    assert_field(&ex, "grid_overrun");
    assert_eq!(unit.reading(GridOverrun), None);
}

#[test]
fn scenario_client_that_does_not_know_the_signal() {
    let mut rig = rig();
    store(
        &mut rig,
        &body(r#""grid_overrun_topic":"meter/over","grid_overrun_delay_s":20"#),
    );
    let ex = store(&mut rig, &body(r#""use_retained":true"#));
    sample("InstallerMeasurements", "overrun_kept", &ex);
    let kept = stored(&rig).measurements.overrun;
    assert_eq!(
        (kept.topic.as_str(), kept.delay_s, kept.http),
        ("meter/over", 20, false)
    );
    for want in [
        r#""grid_overrun_topic":"meter/over""#,
        r#""grid_overrun_delay_s":20"#,
        r#""grid_overrun":null"#,
    ] {
        assert!(ex.body.contains(want), "{want}: {}", ex.body);
    }
    store(&mut rig, &body(r#""grid_overrun_topic":"""#));
    let cleared = stored(&rig).measurements.overrun;
    assert_eq!((cleared.topic.as_str(), cleared.delay_s), ("", 20));
}

#[test]
fn scenario_signal_over_http() {
    let mut rig = rig();
    let http = body(r#""grid_overrun_topic":"","http_inputs":["grid_overrun","solar_power"]"#);
    let ex = store(&mut rig, &http);
    sample("InstallerMeasurements", "overrun_over_http", &ex);
    let listed = r#""http_inputs":["solar_power","grid_overrun"]"#;
    assert!(ex.body.contains(listed), "{}", ex.body);
    // Absent: the choice is kept, and a topic for it is then one source too many.
    store(&mut rig, &body(r#""grid_overrun_delay_s":30"#));
    assert!(stored(&rig).measurements.overrun.http);
    let ex = put(&mut rig, &body(r#""grid_overrun_topic":"meter/over""#));
    assert_field(&ex, "http_inputs");
    let twice = body(r#""http_inputs":["grid_overrun","grid_overrun"]"#);
    assert_field(&put(&mut rig, &twice), "http_inputs");
    store(&mut rig, &body(r#""http_inputs":[]"#));
    assert!(!stored(&rig).measurements.overrun.http);
}

#[test]
fn scenario_delay_out_of_range() {
    let mut rig = rig();
    store(&mut rig, &body(r#""grid_overrun_delay_s":20"#));
    let before = stored(&rig);
    for delay in [0, 9, 61, 256, 4_000_000] {
        let ex = put(
            &mut rig,
            &body(&format!(r#""grid_overrun_delay_s":{delay}"#)),
        );
        let want = r#"{"error":{"code":"invalid_field","field":"grid_overrun_delay_s","min":10,"max":60}}"#;
        assert_eq!((ex.status, ex.body.as_str()), (422, want), "{delay}");
    }
    sample(
        "InstallerMeasurements",
        "overrun_delay_out_of_range",
        &put(&mut rig, &body(r#""grid_overrun_delay_s":9"#)),
    );
    assert_eq!(stored(&rig), before);
    for delay in [10, 60] {
        store(
            &mut rig,
            &body(&format!(r#""grid_overrun_delay_s":{delay}"#)),
        );
        assert_eq!(stored(&rig).measurements.overrun.delay_s, delay);
    }
}

#[test]
fn the_signal_is_shown_with_its_age() {
    let mut unit = Unit::new(&[GridOverrun], &[]);
    unit.send(METER, r#"{"grid_overrun":true}"#);
    let now = unit.rig.now() + 3_000;
    let ex = get(&mut unit.rig, &unit.cells, now);
    sample("InstallerMeasurements", "overrun_on", &ex);
    let want = r#""grid_overrun":{"value_milli":1000,"age_ms":3000,"retained":false}"#;
    assert!(ex.body.contains(want), "{}", ex.body);
}

/// The longest PUT that a client sends: every topic at the 52 characters of the spec.
#[test]
fn scenario_nine_topics() {
    let names = [
        "grid_power_topic",
        "grid_current_l1_topic",
        "grid_current_l2_topic",
        "grid_current_l3_topic",
        "grid_voltage_topic",
        "grid_power_limit_topic",
        "battery_power_topic",
        "solar_power_topic",
        "grid_overrun_topic",
    ];
    let long: Vec<String> = (1..=9).map(|n| format!("{n}{}", "x".repeat(51))).collect();
    let members: Vec<String> = (names.iter().zip(&long))
        .map(|(name, topic)| format!(r#""{name}":"{topic}""#))
        .collect();
    let body = format!(
        r#"{{{},"use_retained":false,"grid_overrun_delay_s":60,"http_inputs":[]}}"#,
        members.join(",")
    );
    assert!(body.len() <= MAX_BODY, "{}", body.len());
    let mut rig = rig();
    // `exchange` renders into `STATE_BUF` bytes and panics if the resource does not fit.
    store(&mut rig, &body);
}

/// The reason of the shedding object as `GET /state` gives it.
fn shown(unit: &Unit) -> String {
    let state = unit.state("overrun_signal");
    let (_, shedding) = state.split_once(r#""shedding":{"#).expect("shedding");
    let (head, _) = shedding.split_once(r#","power_limit_w""#).expect("a limit");
    head.to_owned()
}

/// A meter and the signal over HTTP, charging for long enough.
fn charging(fallback: Fallback) -> Unit {
    let mut unit = Unit::new(&[GridPower, GridOverrun], &[]);
    unit.shedding = Shedding {
        fallback,
        ..SHEDDING
    };
    for _ in 0..20 {
        unit.send(METER, r#"{"grid_power_w":3000}"#);
        unit.run(5_000);
    }
    unit
}

fn names(state: &str, fallback: &str, reason: &str) -> String {
    format!(r#""state":"{state}","fallback":{fallback},"reason":{reason}"#)
}

#[test]
fn scenario_overrun_signal_on_and_the_wait_after_its_pause() {
    let mut unit = charging(Fallback::Min);
    unit.send(METER, r#"{"grid_overrun":true}"#);
    unit.run(1_000);
    let by_signal = names("active", "null", r#""overrun_signal""#);
    assert_eq!(shown(&unit), by_signal);
    unit.send(METER, r#"{"grid_overrun":false}"#);
    unit.run(1_000);
    assert_eq!(shown(&unit), names("active", "null", "null"));

    // The meter stops; the signal pauses once its last reading is stale.
    unit.send(METER, r#"{"grid_overrun":true}"#);
    for _ in 0..12 {
        unit.run(5_000);
    }
    unit.run(5_000);
    let paused = names("fallback", r#""min""#, r#""overrun_signal""#);
    assert_eq!(shown(&unit), paused);
    // The meter comes back and the signal goes off: the wait still names it, then nothing does.
    for _ in 0..2 {
        unit.send(METER, r#"{"grid_power_w":3000}"#);
        unit.run(5_000);
    }
    unit.send(METER, r#"{"grid_overrun":false}"#);
    unit.run(1_000);
    assert_eq!(shown(&unit), by_signal);
    unit.run(8_000);
    assert_eq!(shown(&unit), names("active", "null", "null"));
}

#[test]
fn scenario_overrun_signal_during_the_fallback_min() {
    let mut unit = charging(Fallback::Min);
    unit.run(61_000);
    let stale = names("fallback", r#""min""#, r#""input_stale""#);
    assert_eq!(shown(&unit), stale);
    // Six amps are the fallback's already, until the second delay.
    unit.send(METER, r#"{"grid_overrun":true}"#);
    unit.run(20_000);
    assert_eq!(shown(&unit), stale);
    unit.run(11_000);
    unit.turn();
    assert_eq!(
        shown(&unit),
        names("fallback", r#""min""#, r#""overrun_signal""#)
    );
}

#[test]
fn scenario_overrun_signal_during_the_fallback_stop() {
    let mut unit = charging(Fallback::Stop);
    unit.run(61_000);
    unit.send(METER, r#"{"grid_overrun":true}"#);
    for _ in 0..10 {
        unit.run(5_000);
        assert_eq!(
            shown(&unit),
            names("fallback", r#""stop""#, r#""input_stale""#)
        );
    }
}
