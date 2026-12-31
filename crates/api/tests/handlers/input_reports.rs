//! `m3-http-inputs` group 3, L1: `POST inputs/measurements` and `inputs/vehicle`, from the router to
//! the shared readings (tasks 3.1, 3.2, 3.7). [`Unit::post_as`] does what
//! `firmware/esp32/src/report_path.rs` does. What a body may hold is in `src/input_report/tests.rs`,
//! what the charger makes of the readings in `input_traces.rs`.
use std::collections::BTreeMap;

use api::error::ApiError;
use api::input_report::{accept, render_accepted};
use api::mqtt::dispatch::{
    configured_bits, dispatch as dispatch_mqtt, Dispatched, ReadingCells, Revisions, SessionRx,
    Snapshot,
};
use api::render;
use api::route::{dispatch, Call, Request};
use api::state::{StateContext, VehicleView};
use config::{decode_mqtt, decode_vehicle, encode, validate_installer, Record, RecordKey};
use evse_core::charger::{Command, Mode};
use evse_core::measurement::{PayloadError, Quantity, RangeUnit, RawReading, Received};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings as Solar;
use proptest::prelude::*;
use Quantity::{
    BatteryPower, GridCurrentL1, GridCurrentL2, GridOverrun, GridPower, GridPowerLimit,
    GridVoltage, VehicleRange, VehicleSoc,
};

use crate::charger_support::vehicle::Message;
use crate::charger_support::Grid;
use crate::contract::assert_declared;
use crate::input_token::{change, header, issue};
use crate::installer::Rig;
use crate::samples::{error_exchange, exchange, request, sample, Exchange, POLICY};
use crate::{installer_measurements, installer_mqtt, installer_vehicle};

pub const METER: &str = "/api/v1/inputs/measurements";
pub const CAR: &str = "/api/v1/inputs/vehicle";
pub const ACCEPTED: &str = r#"{"accepted":true}"#;
/// The bytes of the token in force, and those of another one.
const A: u8 = 0xa1;
const B: u8 = 0xb2;

/// The names in `http_inputs`, by [`Quantity::index`]. The topic of each is `in/<name>`.
const NAMES: [&str; Quantity::COUNT] = [
    "grid_power",
    "grid_current_l1",
    "grid_current_l2",
    "grid_current_l3",
    "grid_voltage",
    "grid_power_limit",
    "battery_power",
    "solar_power",
    "grid_overrun",
    "soc",
    "range",
    "charge_time_left",
    "charge_limit",
];

/// Every quantity: the settings documents give each of them a source.
pub const SELECTABLE: u16 = (1 << Quantity::COUNT) - 1;

pub fn bits(quantities: &[Quantity]) -> u16 {
    (quantities.iter()).fold(0, |bits, quantity| bits | 1 << quantity.index())
}

fn topic(quantity: Quantity) -> String {
    format!("in/{}", NAMES[quantity.index()])
}

/// The members of a settings document that choose the source of `quantities`: the topic of those in
/// `mqtt`, and `http_inputs`.
fn sources(quantities: &[Quantity], http: u16, mqtt: u16) -> String {
    let within = |set: u16| move |q: &&Quantity| set & (1 << q.index()) != 0;
    let mut members: Vec<String> = quantities
        .iter()
        .map(|q| {
            let topic = if within(mqtt)(&q) {
                topic(*q)
            } else {
                String::new()
            };
            format!(r#""{}_topic":"{topic}""#, NAMES[q.index()])
        })
        .collect();
    let names: Vec<String> = (quantities.iter().filter(within(http)))
        .map(|q| format!(r#""{}""#, NAMES[q.index()]))
        .collect();
    members.push(format!(r#""http_inputs":[{}]"#, names.join(",")));
    members.join(",")
}

/// A claimed unit with a token, as the firmware wires it: the config manager, the readings, the
/// charger that reads them at every control turn.
pub struct Unit {
    pub rig: Rig,
    pub cells: ReadingCells,
    pub shedding: Shedding,
    pub solar: Solar,
    /// The rev of the last readings that the charger took.
    handed_rev: u32,
}

/// The flash of a unit whose inputs `http` and `mqtt` come over each transport. MQTT is off without any.
pub fn flash(http: u16, mqtt: u16, phases: u8) -> BTreeMap<u8, Vec<u8>> {
    let mut rig = installer_mqtt::rig();
    if mqtt != 0 {
        installer_mqtt::with_password(&mut rig);
    }
    let mut unit = Unit::of(rig);
    unit.select_meter(http, mqtt);
    unit.select_car(http, mqtt, "km");
    issue(&mut unit.rig, A);
    let installer = Record::Installer(validate_installer(32_000, phases).unwrap());
    let installer = encode(&installer).unwrap().to_vec();
    (unit.rig.flash).insert(RecordKey::Installer as u8, installer);
    unit.rig.flash
}

impl Unit {
    fn of(rig: Rig) -> Unit {
        let cells = ReadingCells::new();
        cells.mqtt_stored(rig.config.mqtt(), rig.config.vehicle());
        let handed_rev = cells.vehicle_stored(rig.config.vehicle());
        Unit {
            rig,
            cells,
            shedding: Shedding::DISABLED,
            solar: Solar::DEFAULT,
            handed_rev,
        }
    }

    pub fn boot(flash: BTreeMap<u8, Vec<u8>>) -> Unit {
        let mut rig = Rig::boot(flash);
        rig.config.image_confirmed();
        Unit::of(rig)
    }

    pub fn new(http: &[Quantity], mqtt: &[Quantity]) -> Unit {
        Unit::boot(flash(bits(http), bits(mqtt), 1))
    }

    /// `PUT installer/measurements`: these inputs over HTTP, these over MQTT, the others over none.
    pub fn select_meter(&mut self, http: u16, mqtt: u16) {
        let body = format!("{{{}}}", sources(&Quantity::ALL[..9], http, mqtt));
        let ex = installer_measurements::put_with(&mut self.rig, &body, true, &self.cells);
        assert_eq!(ex.status, 200, "{}", ex.body);
    }

    pub fn select_car(&mut self, http: u16, mqtt: u16, unit: &str) {
        let sources = sources(&Quantity::VEHICLE, http, mqtt);
        let body = format!(r#"{{"range_unit":"{unit}",{sources}}}"#);
        let ex = installer_vehicle::put_with(&mut self.rig, &body, true, &self.cells);
        assert_eq!(ex.status, 200, "{}", ex.body);
    }

    /// The answer to a report whose body arrived after `admitted` was taken.
    pub fn post_as(
        &self,
        path: &str,
        body: &str,
        authorization: Option<&[u8]>,
        admitted: Revisions,
    ) -> Exchange {
        let req = Request {
            authorization,
            ..request("POST", path, body)
        };
        let accepted = dispatch(&POLICY, &req).and_then(|call| {
            let Call::InputReport(report) = call else {
                panic!("not a report: {call:?}")
            };
            let (config, slots) = (&self.rig.config, self.rig.slots);
            let now = self.rig.now();
            accept(
                config,
                slots,
                &self.cells,
                report.read(authorization),
                admitted,
                now,
            )
        });
        let ex = match accepted {
            Ok(()) => exchange(render_accepted),
            Err(e) => error_exchange(e),
        };
        assert_declared("POST", path, &ex);
        ex
    }

    pub fn post(&self, path: &str, body: &str) -> Exchange {
        self.post_as(path, body, Some(&header(A)), self.cells.revisions())
    }

    /// A report that must be accepted.
    pub fn send(&self, path: &str, body: &str) {
        let ex = self.post(path, body);
        assert_eq!((ex.status, ex.body.as_str()), (200, ACCEPTED), "{body}");
    }

    /// A message on the topic of `quantity`, in a session that began after the last store.
    pub fn receive(&self, quantity: Quantity, payload: &str, retain: bool) -> Dispatched {
        let use_retained = self.rig.config.mqtt().measurements.use_retained;
        let mut rx = SessionRx::new(self.cells.rev(), use_retained);
        self.receive_in(&mut rx, quantity, payload, retain)
    }

    /// The same in the session `rx`, whose subscriptions are every topic.
    pub fn receive_in(
        &self,
        rx: &mut SessionRx,
        quantity: Quantity,
        payload: &str,
        retain: bool,
    ) -> Dispatched {
        let topics = Quantity::ALL.map(|q| (topic(q), q));
        let topics = topics.each_ref().map(|(t, q)| (t.as_str(), *q));
        let (topic, now) = (topic(quantity), self.rig.now());
        dispatch_mqtt(
            &self.cells,
            rx,
            &topics,
            &topic,
            payload.as_bytes(),
            retain,
            now,
        )
    }

    /// A control turn now, with the settings and the readings of this moment.
    pub fn turn(&mut self) {
        let snapshot = self.cells.snapshot();
        let h = &mut self.rig.h;
        let grid = h.grid.get_or_insert_with(|| Grid::new(Shedding::DISABLED));
        (grid.settings, grid.solar) = (self.shedding, self.solar);
        (grid.rev, grid.configured) = (snapshot.meter_rev, snapshot.configured);
        grid.overrun_delay_s = snapshot.overrun_delay_s;
        grid.readings = snapshot.readings;
        if std::mem::replace(&mut self.handed_rev, snapshot.rev) != snapshot.rev {
            h.vehicle.store(snapshot.range_unit);
        }
        for quantity in Quantity::VEHICLE {
            if let Some(reading) = snapshot.readings[quantity.index()] {
                h.vehicle.message(message(quantity, &reading));
            }
        }
        h.start();
    }

    /// A control turn, then `ms` more.
    pub fn run(&mut self, ms: u64) {
        self.turn();
        self.rig.h.advance(ms);
    }

    pub fn reading(&self, quantity: Quantity) -> Option<RawReading> {
        self.cells.snapshot().readings[quantity.index()]
    }

    /// The public state with the values of the car, as core 1 publishes them.
    pub fn state(&self, case: &str) -> String {
        let ctx = self.context();
        crate::state::get_state(&self.rig.h, self.rig.now(), &ctx, case).body
    }

    pub fn context(&self) -> StateContext {
        let configured = self.cells.snapshot().configured;
        StateContext {
            vehicle: VehicleView::read(&self.rig.h.ch, configured, self.rig.now()),
            ..crate::state::context()
        }
    }
}

fn message(quantity: Quantity, reading: &RawReading) -> Message {
    let (at_ms, retained) = match reading.received() {
        Received::Live { at_ms } => (at_ms, false),
        Received::Retained { at_ms } => (at_ms, true),
    };
    Message {
        quantity,
        at_ms,
        retained,
        value: reading.value_milli(),
    }
}

pub fn live(milli: i32, at_ms: u64) -> Option<RawReading> {
    Some(RawReading::live(Ok(milli), at_ms))
}

fn unavailable(at_ms: u64) -> Option<RawReading> {
    Some(RawReading::live(Err(PayloadError::Unavailable), at_ms))
}

fn assert_code(ex: &Exchange, status: u16, code: &str) {
    let want = format!(r#"{{"error":{{"code":"{code}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (status, want.as_str()));
}

pub fn assert_field(ex: &Exchange, field: &str) {
    let want = format!(r#"{{"error":{{"code":"invalid_field","field":"{field}"}}}}"#);
    assert_eq!((ex.status, ex.body.as_str()), (422, want.as_str()));
}

/// All that a report could change.
fn content(cells: &ReadingCells) -> (Snapshot, api::mqtt::dispatch::Counters) {
    (cells.snapshot(), cells.counters())
}

// ---- Partial reports ---------------------------------------------------------------------------

#[test]
fn scenario_an_independent_feed() {
    let mut unit = Unit::new(&[GridPower, GridCurrentL1], &[]);
    unit.send(METER, r#"{"grid_current_l1_a":10}"#);
    let at = unit.rig.now();
    unit.run(12_000);
    unit.send(METER, r#"{"grid_power_w":-2300}"#);
    assert_eq!(unit.reading(GridPower), live(-2_300_000, at + 12_000));
    assert_eq!(unit.reading(GridCurrentL1), live(10_000, at));
}

#[test]
fn scenario_two_values_in_one_report() {
    let mut unit = Unit::new(&[VehicleSoc, VehicleRange], &[]);
    unit.run(5_000);
    let ex = unit.post(CAR, r#"{"soc_pct":62,"range_km":285}"#);
    sample("InputAccepted", "vehicle", &ex);
    assert_eq!((ex.status, ex.body.as_str()), (200, ACCEPTED));
    let now = unit.rig.now();
    assert_eq!(unit.reading(VehicleSoc), live(62_000, now));
    assert_eq!(unit.reading(VehicleRange), live(285_000, now));
}

#[test]
fn scenario_same_value_over_both_transports() {
    let http = Unit::new(&[GridPower], &[]);
    http.send(METER, r#"{"grid_power_w":-1234.5678}"#);
    let mqtt = Unit::new(&[], &[GridPower]);
    mqtt.receive(GridPower, "-1234.5678", false);
    let expected = live(-1_234_567, http.rig.now());
    assert_eq!(http.reading(GridPower), expected);
    assert_eq!(mqtt.reading(GridPower), expected);
}

#[test]
fn scenario_units_in_diagnostics() {
    let mut unit = Unit::new(&[GridCurrentL2, GridVoltage, BatteryPower], &[]);
    let body = r#"{"grid_current_l2_a":-12.5,"grid_voltage_v":231.4,"battery_power_w":-800}"#;
    unit.send(METER, body);
    let now = unit.rig.now();
    let ex = installer_measurements::get(&mut unit.rig, &unit.cells, now);
    sample("InstallerMeasurements", "http_readings", &ex);
    for (name, milli) in [
        ("grid_current_l2", -12_500),
        ("grid_voltage", 231_400),
        ("battery_power", -800_000),
    ] {
        let want = format!(r#""{name}":{{"value_milli":{milli},"age_ms":0,"retained":false}}"#);
        assert!(ex.body.contains(&want), "{want}: {}", ex.body);
    }
}

/// `local-api`: battery power by HTTP and the broker disabled.
#[test]
fn scenario_no_broker() {
    let mut unit = Unit::new(&[BatteryPower], &[]);
    unit.send(METER, r#"{"battery_power_w":-800}"#);
    let later = unit.rig.now() + 3_000;
    let ex = installer_measurements::get(&mut unit.rig, &unit.cells, later);
    let want = r#""battery_power":{"value_milli":-800000,"age_ms":3000,"retained":false}"#;
    assert!(ex.body.contains(want), "{}", ex.body);
    assert!(
        ex.body.contains(r#""mqtt_state":"disabled""#),
        "{}",
        ex.body
    );
}

#[test]
fn scenario_milliamperes_by_mistake() {
    let unit = Unit::new(&[GridCurrentL1], &[]);
    unit.send(METER, r#"{"grid_current_l1_a":12.5}"#);
    let before = content(&unit.cells);
    let ex = unit.post(METER, r#"{"grid_current_l1_a":12500}"#);
    sample("InputAccepted", "report_out_of_bounds", &ex);
    assert_field(&ex, "grid_current_l1_a");
    assert_eq!(content(&unit.cells), before);
}

#[test]
fn scenario_wrong_unit() {
    let mut unit = Unit::new(&[VehicleSoc, VehicleRange], &[]);
    unit.select_car(bits(&[VehicleSoc, VehicleRange]), 0, "mi");
    let ex = unit.post(CAR, r#"{"soc_pct":65,"range_km":280}"#);
    assert_field(&ex, "range_km");
    assert_eq!(unit.cells.snapshot().readings, [None; Quantity::COUNT]);
}

// ---- Strict atomic validation ------------------------------------------------------------------

#[test]
fn scenario_wrong_source_even_for_null() {
    let unit = Unit::new(&[GridPower], &[GridVoltage]);
    unit.receive(GridVoltage, "231", false);
    let before = content(&unit.cells);
    let ex = unit.post(METER, r#"{"grid_power_w":100,"grid_voltage_v":null}"#);
    assert_field(&ex, "grid_voltage_v");
    assert_eq!(content(&unit.cells), before);
}

#[test]
fn scenario_no_freshness_extension() {
    let mut unit = Unit::new(&[GridPower, GridVoltage], &[]);
    unit.send(METER, r#"{"grid_power_w":100}"#);
    let before = content(&unit.cells);
    unit.run(10_000);
    for (body, status) in [
        (r#"{"grid_power_w":100,"grid_voltage_v":480.001}"#, 422),
        (r#"{"grid_power_w":100,"timestamp":1767000000}"#, 400),
        (r#"{"grid_power_w":100,"grid_power_w":100}"#, 400),
    ] {
        assert_eq!(unit.post(METER, body).status, status, "{body}");
        assert_eq!(content(&unit.cells), before, "{body}");
    }
}

#[test]
fn scenario_http_limits() {
    let unit = Unit::new(&[GridPower], &[]);
    let before = content(&unit.cells);
    let body = r#"{"grid_power_w":100}"#;
    let token = header(A);
    let good = Request {
        authorization: Some(&token),
        ..request("POST", METER, body)
    };
    let long = format!("{body:<1025}");
    let origin = Some(&b"http://evil.example"[..]);
    for (status, req) in [
        (403, Request { origin, ..good }),
        (
            413,
            Request {
                body: long.as_bytes(),
                ..good
            },
        ),
        (
            415,
            Request {
                content_type: Some(b"text/plain"),
                ..good
            },
        ),
    ] {
        let refused = dispatch(&POLICY, &req).expect_err("refused");
        assert_eq!(refused.status(), status);
    }
    assert_eq!(content(&unit.cells), before);
    // The largest body.
    unit.send(METER, &format!("{body:<1024}"));
}

/// `local-api`: a source is selected per input, before any token is issued.
#[test]
fn scenario_different_sources() {
    let unit = Unit::new(&[GridPower, GridCurrentL1], &[GridVoltage]);
    unit.send(METER, r#"{"grid_power_w":1,"grid_current_l1_a":1}"#);
    for member in ["grid_voltage_v", "grid_current_l2_a", "battery_power_w"] {
        assert_field(&unit.post(METER, &format!(r#"{{"{member}":100}}"#)), member);
    }
    let expected = bits(&[GridPower, GridCurrentL1, GridVoltage]);
    assert_eq!(unit.cells.snapshot().configured, expected);
}

// ---- Receipt and ordering ----------------------------------------------------------------------

/// Also to another source and back: the readings of before the change are gone, and a report admitted
/// before it cannot bring one back.
#[test]
fn scenario_source_switch() {
    let mut unit = Unit::new(&[GridPower], &[GridVoltage]);
    let admitted = unit.cells.revisions();
    unit.select_meter(0, bits(&[GridPower]));
    unit.select_meter(bits(&[GridPower]), 0);
    let before = content(&unit.cells);
    let report = r#"{"grid_power_w":100}"#;
    let ex = unit.post_as(METER, report, Some(&header(A)), admitted);
    sample("InputAccepted", "report_inputs_changed", &ex);
    assert_code(&ex, 409, "inputs_changed");
    assert_eq!(content(&unit.cells), before);
    unit.send(METER, report);
}

#[test]
fn scenario_vehicle_settings_stored_during_a_meter_report() {
    let mut unit = Unit::new(&[GridPower, VehicleSoc], &[]);
    let admitted = unit.cells.revisions();
    unit.select_car(bits(&[VehicleSoc]), 0, "mi");
    let token = header(A);
    let ex = unit.post_as(METER, r#"{"grid_power_w":100}"#, Some(&token), admitted);
    assert_eq!(ex.status, 200, "{}", ex.body);
    // The report of the car depends on them, and on the settings of the meter and of MQTT too.
    let car = r#"{"soc_pct":62}"#;
    let ex = unit.post_as(CAR, car, Some(&token), admitted);
    assert_code(&ex, 409, "inputs_changed");
    let admitted = unit.cells.revisions();
    unit.select_meter(bits(&[GridPower]), 0);
    let ex = unit.post_as(CAR, car, Some(&token), admitted);
    assert_code(&ex, 409, "inputs_changed");
    unit.send(CAR, car);
}

/// While its writes end, a requested restart takes the reports.
#[test]
fn scenario_restart_requested() {
    let mut unit = Unit::new(&[GridPower], &[]);
    let session = unit.rig.authorization();
    let req = request("POST", "/api/v1/installer/restart", "{}");
    let Ok(Call::Restart(gated)) = dispatch(&POLICY, &req) else {
        panic!("not the restart route")
    };
    let (now, slots) = (unit.rig.now(), unit.rig.slots);
    let auth = &mut unit.rig.auth;
    let restart = api::reset::restart(auth, gated, Some(&session), now, slots);
    drop(restart.expect("accepted"));
    let limits = r#"{"max_current_ma":16000,"phases":1}"#;
    unit.rig.put_limits(limits).expect("staged");
    assert!(unit.rig.flash_start());
    unit.send(METER, r#"{"grid_power_w":1}"#);
    assert!(unit.rig.flash_end(true), "the write was under way");
}

/// Every state of a factory reset, from the pause of the charger.
#[test]
fn a_report_during_a_factory_reset_is_busy() {
    let refused = |unit: &Unit, state: &str| {
        let before = content(&unit.cells);
        let ex = unit.post(METER, r#"{"grid_power_w":100}"#);
        sample("InputAccepted", "report_during_a_reset", &ex);
        assert_code(&ex, 503, "busy");
        assert_eq!(content(&unit.cells), before, "{state}");
    };
    let unit = Unit::new(&[GridPower], &[]);
    let off = Command::SetMode(Mode::Off);
    let latch = |unit: &Unit| {
        let latched = unit.rig.slots.submit_exclusive(off, unit.rig.now());
        latched.expect("latched")
    };
    // Abandoned before the erase: reports are accepted again.
    let (exclusive, _pending, _queued) = latch(&unit);
    refused(&unit, "Pausing");
    drop((exclusive, _pending));
    unit.send(METER, r#"{"grid_power_w":100}"#);

    let (exclusive, _pending, _queued) = latch(&unit);
    let order = exclusive.accept_erase();
    refused(&unit, "EraseAccepted");
    drop(order);
    refused(&unit, "Erasing");

    let mut unlatched = Unit::new(&[GridPower], &[]);
    unlatched.rig.config.factory_reset(0);
    refused(&unlatched, "resetting");
    unlatched.rig.flash_all(true);
    refused(&unlatched, "until the restart");
}

/// Of several refusals, the first in the order of design D4.
#[test]
fn the_refusals_come_in_their_order() {
    let mut unit = Unit::new(&[GridPower], &[]);
    let old = unit.cells.revisions();
    unit.select_meter(bits(&[GridPower]), 0);
    let before = content(&unit.cells);
    let token = header(A);
    let wrong = header(B);
    let post = |unit: &Unit, body, token: &[u8], admitted| {
        let ex = unit.post_as(METER, body, Some(token), admitted);
        assert_eq!(content(&unit.cells), before);
        ex
    };
    let new = unit.cells.revisions();
    let field = r#"{"grid_power_w":1,"grid_voltage_v":1}"#;
    assert_field(&post(&unit, field, &token, new), "grid_voltage_v");
    let malformed = r#"{"grid_power_w":1,"grid_voltage_v":1,"x":1}"#;
    assert_code(&post(&unit, malformed, &token, new), 400, "invalid_body");
    let ex = post(&unit, malformed, &token, old);
    assert_code(&ex, 409, "inputs_changed");
    unit.rig.config.factory_reset(0);
    assert_code(&post(&unit, malformed, &token, old), 503, "busy");
    let ex = post(&unit, malformed, &wrong, old);
    sample("InputAccepted", "report_wrong_token", &ex);
    assert_code(&ex, 401, "unauthorized");
}

/// A session, an open page, two headers (which the glue makes unusable) or no header: one 401. None
/// counts as a wrong PIN.
#[test]
fn only_the_input_token_opens_a_report() {
    let mut unit = Unit::new(&[GridPower], &[]);
    let session = unit.rig.authorization();
    let before = content(&unit.cells);
    let long = [b'a'; 81];
    let upper = header(A).to_ascii_uppercase();
    for _ in 0..3 {
        for authorization in [
            None,
            Some(&session[..]),
            Some(b"\0"),
            Some(&long),
            Some(&upper),
        ] {
            let admitted = unit.cells.revisions();
            let ex = unit.post_as(METER, r#"{"grid_power_w":1}"#, authorization, admitted);
            assert_code(&ex, 401, "unauthorized");
        }
    }
    assert_eq!(content(&unit.cells), before);
    // The lockout of the PIN did not start.
    assert_eq!(change(&mut unit.rig, "issue", B).status, 200);
}

/// The token is replaced or revoked while the body arrives.
#[test]
fn a_token_retired_before_the_commit_is_refused() {
    for action in ["issue", "revoke"] {
        let mut unit = Unit::new(&[GridPower], &[]);
        let admitted = unit.cells.revisions();
        assert_eq!(change(&mut unit.rig, action, B).status, 200);
        let before = content(&unit.cells);
        let ex = unit.post_as(METER, r#"{"grid_power_w":1}"#, Some(&header(A)), admitted);
        assert_code(&ex, 401, "unauthorized");
        assert_eq!(content(&unit.cells), before, "{action}");
    }
}

/// The client is gone before its answer: the report stays, and Nova sends or repeats nothing.
#[test]
fn scenario_lost_answer() {
    let mut unit = Unit::new(&[GridPower], &[]);
    unit.send(METER, r#"{"grid_power_w":100}"#);
    let after = content(&unit.cells);
    unit.run(60_000);
    assert_eq!(content(&unit.cells), after);
    // The buffer for an answer that fits nothing else holds this one.
    let mut small = [0; render::ERROR_BUF];
    assert!(render_accepted(&mut small).is_ok());
}

/// One time for the whole report, never before that of a reading it replaces (I5).
#[test]
fn a_report_has_one_time_that_never_goes_back() {
    let mut unit = Unit::new(&[GridPower, GridCurrentL1], &[]);
    unit.run(10_000);
    unit.send(METER, r#"{"grid_power_w":1}"#);
    let at = unit.rig.now();
    // A report judged at an earlier time than the one before.
    unit.rig.h.now = at - 5_000;
    unit.send(METER, r#"{"grid_current_l1_a":2}"#);
    assert_eq!(unit.reading(GridCurrentL1), live(2_000, at - 5_000));
    unit.send(METER, r#"{"grid_power_w":3,"grid_current_l1_a":3}"#);
    assert_eq!(unit.reading(GridPower), live(3_000, at));
    assert_eq!(unit.reading(GridCurrentL1), live(3_000, at));
}

/// Core 1 reads while core 0 stores: the two values always come from one report (I2).
#[test]
fn a_reader_sees_a_whole_report_or_none() {
    const REPORTS: i32 = 2_000;
    let unit = Unit::new(&[GridPower, GridCurrentL1], &[]);
    let cells = &unit.cells;
    std::thread::scope(|scope| {
        let reader = scope.spawn(move || {
            let mut last = 0;
            while last < REPORTS * 100 {
                let snapshot = cells.snapshot();
                let value = |q: Quantity| {
                    snapshot.readings[q.index()].map_or(0, |r| r.value_milli().unwrap())
                };
                assert_eq!(value(GridPower), value(GridCurrentL1));
                assert!(value(GridPower) >= last);
                last = value(GridPower);
            }
        });
        for n in 1..=REPORTS {
            let value = format!("{}.{}", n / 10, n % 10);
            let body = format!(r#"{{"grid_power_w":{value},"grid_current_l1_a":{value}}}"#);
            unit.send(METER, &body);
        }
        reader.join().expect("consistent");
    });
}

// ---- Presentation, MQTT beside HTTP (task 3.7) --------------------------------------------------

/// `mqtt`: a message queued in the session of before the change of source.
#[test]
fn scenario_retained_packet_from_the_former_source() {
    let mut unit = Unit::new(&[], &[GridPowerLimit]);
    let mut former = SessionRx::new(unit.cells.rev(), true);
    unit.select_meter(bits(&[GridPowerLimit]), 0);
    unit.send(METER, r#"{"grid_power_limit_w":4000}"#);
    let after = unit.reading(GridPowerLimit);
    unit.run(1_000);
    for retain in [true, false] {
        unit.receive_in(&mut former, GridPowerLimit, "9000", retain);
        assert_eq!(unit.reading(GridPowerLimit), after);
    }
}

/// Reports leave the counters of the broker's packets alone.
#[test]
fn reports_count_no_packet() {
    let unit = Unit::new(&[GridPower], &[GridVoltage]);
    unit.receive(GridVoltage, "231", false);
    let before = unit.cells.counters();
    unit.send(METER, r#"{"grid_power_w":1}"#);
    unit.send(METER, r#"{"grid_power_w":null}"#);
    assert_eq!(unit.cells.counters(), before);
}

/// `local-api`: no value yet and MQTT off. The stream sends the same document.
#[test]
fn scenario_an_http_source_with_mqtt_off() {
    let mut unit = Unit::new(&[VehicleSoc], &[]);
    unit.run(1_000);
    let body = unit.state("vehicle_over_http");
    let want = r#""vehicle":{"soc_pct":null,"soc_age_s":null},"#;
    assert!(body.contains(want), "{body}");
    let frame = crate::ws::first_state(&unit.rig.h, &unit.context());
    assert!(frame.contains(want), "{frame}");

    unit.send(CAR, r#"{"soc_pct":62.4}"#);
    unit.run(30_000);
    let body = unit.state("vehicle_over_http_told");
    let want = r#""vehicle":{"soc_pct":62,"soc_age_s":30},"#;
    assert!(body.contains(want), "{body}");
}

/// `vehicle-data`: no source at all.
#[test]
fn scenario_no_topic() {
    let mut unit = Unit::new(&[GridPower], &[]);
    unit.run(1_000);
    let body = unit.state("vehicle_without_a_source");
    assert!(body.contains(r#""vehicle":null,"#), "{body}");
}

/// `local-api`: the SOC goes from HTTP to a topic.
#[test]
fn scenario_move_to_mqtt() {
    let mut unit = Unit::boot(flash(bits(&[VehicleSoc]), bits(&[GridPower]), 1));
    unit.send(CAR, r#"{"soc_pct":62}"#);
    unit.run(1_000);
    let put = r#"{"soc_topic":"car/battery","range_topic":"","range_unit":"km","charge_time_left_topic":"","charge_limit_topic":"","http_inputs":[]}"#;
    let ex = installer_vehicle::put_with(&mut unit.rig, put, true, &unit.cells);
    assert_eq!(ex.status, 200, "{}", ex.body);
    assert!(ex.body.contains(r#""soc_topic":"car/battery""#));
    assert!(ex.body.contains(r#""soc":null"#), "{}", ex.body);
    assert_field(&unit.post(CAR, r#"{"soc_pct":62}"#), "soc_pct");
    unit.run(1_000);
    let body = unit.state("vehicle_moved_to_mqtt");
    let nothing = r#""vehicle":{"soc_pct":null,"soc_age_s":null},"#;
    assert!(body.contains(nothing), "{body}");

    let topics = [("car/battery", VehicleSoc)];
    let mut rx = SessionRx::new(unit.cells.rev(), false);
    let now = unit.rig.now();
    dispatch_mqtt(
        &unit.cells,
        &mut rx,
        &topics,
        "car/battery",
        b"70",
        false,
        now,
    );
    assert_eq!(unit.reading(VehicleSoc), live(70_000, now));
}

/// `grid-measurement`: a store of the vehicle's sources leaves the meter's readings and their rev.
#[test]
fn scenario_vehicle_source_changed() {
    let http = [GridPower, GridPowerLimit];
    let mut unit = Unit::new(&http, &[GridVoltage]);
    unit.send(METER, r#"{"grid_power_limit_w":4000,"grid_power_w":100}"#);
    unit.receive(GridVoltage, "231", false);
    let before = unit.cells.snapshot();
    unit.run(1_000);
    unit.select_car(bits(&[VehicleSoc]), bits(&[VehicleRange]), "mi");
    let after = unit.cells.snapshot();
    assert_eq!(
        (after.meter_rev, after.readings),
        (before.meter_rev, before.readings)
    );
    assert_ne!(after.rev, before.rev);
}

/// Topics count while MQTT is enabled, HTTP inputs always; the bit of each is that of its quantity.
#[test]
fn each_source_has_the_bit_of_its_quantity() {
    let flash = flash(0b0_1010_0101_0101, 0b1_0100_1010_1010, 1);
    let unit = Unit::boot(flash);
    assert_eq!(unit.cells.snapshot().configured, 0b1_1110_1111_1111);
    let mut mqtt = unit.rig.config.mqtt().clone();
    mqtt.enabled = false;
    assert_eq!(configured_bits(&mqtt), 0b0101_0101);
    // The overrun signal, from its own fields.
    let signal = bits(&[GridOverrun]);
    let over_http = Unit::new(&[GridOverrun], &[]);
    assert_eq!(over_http.cells.snapshot().configured, signal);
    let over_mqtt = Unit::new(&[], &[GridOverrun]);
    assert_eq!(over_mqtt.cells.snapshot().configured, signal);
    let mut mqtt = over_mqtt.rig.config.mqtt().clone();
    mqtt.enabled = false;
    assert_eq!(configured_bits(&mqtt), 0);
}

// ---- The property of task 3.2 -------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum Meanwhile {
    Nothing,
    MeterStored,
    CarStored,
}

/// A body and what is wrong with it whatever the settings: `None` for a good one.
fn a_body() -> impl Strategy<Value = (&'static str, String, Option<u16>)> {
    let value = prop_oneof![
        3 => (0..=100u32).prop_map(|v| (v.to_string(), None)),
        2 => Just(("null".to_owned(), None)),
        1 => Just(("9999999999".to_owned(), Some(422))),
        1 => Just(("\"1\"".to_owned(), Some(400))),
    ];
    let meter = prop::sample::subsequence(
        vec![
            "grid_power_w",
            "grid_current_l1_a",
            "grid_power_limit_w",
            "solar_power_w",
            "grid_overrun",
        ],
        0..=5,
    );
    let car = prop::sample::subsequence(vec!["soc_pct", "range_km", "charge_limit_pct"], 0..=3);
    let members = prop_oneof![meter.prop_map(|m| (METER, m)), car.prop_map(|m| (CAR, m))];
    (members, prop::collection::vec(value, 5)).prop_map(|((path, members), values)| {
        // The signal is a boolean: a number or a text is a malformed body.
        let used: Vec<(String, Option<u16>)> = (members.iter().zip(&values))
            .map(|(member, (value, fault))| match (*member, value.as_str()) {
                ("grid_overrun", "null") => (value.clone(), *fault),
                ("grid_overrun", text) => match text.parse::<u32>() {
                    Ok(n) if n <= 100 => ((n % 2 == 0).to_string(), None),
                    _ => ("1".to_owned(), Some(400)),
                },
                _ => (value.clone(), *fault),
            })
            .collect();
        let body: Vec<String> = (members.iter().zip(&used))
            .map(|(member, (value, _))| format!(r#""{member}":{value}"#))
            .collect();
        let faults = || used.iter().filter_map(|(_, fault)| *fault);
        let fault = if members.is_empty() {
            Some(400)
        } else {
            faults().min()
        };
        (path, format!("{{{}}}", body.join(",")), fault)
    })
}

fn quantity_of(member: &str) -> Quantity {
    match member {
        "grid_power_w" => GridPower,
        "grid_current_l1_a" => GridCurrentL1,
        "grid_power_limit_w" => GridPowerLimit,
        "solar_power_w" => Quantity::SolarPower,
        "grid_overrun" => GridOverrun,
        "soc_pct" => VehicleSoc,
        "range_km" => VehicleRange,
        "charge_limit_pct" => Quantity::VehicleChargeLimit,
        other => panic!("{other}"),
    }
}

/// The flash of [`flash`] with these inputs over HTTP.
fn with_http_inputs(flash: &BTreeMap<u8, Vec<u8>>, http: u16) -> BTreeMap<u8, Vec<u8>> {
    let mut flash = flash.clone();
    let mut mqtt = decode_mqtt(&flash[&(RecordKey::Mqtt as u8)]).unwrap();
    mqtt.measurements.http_inputs = http as u8;
    mqtt.measurements.overrun.http = http & bits(&[GridOverrun]) != 0;
    let mut car = decode_vehicle(&flash[&(RecordKey::Vehicle as u8)]).unwrap();
    car.http_inputs = (http >> VehicleSoc.index()) as u8;
    for record in [Record::Mqtt(mqtt), Record::Vehicle(car)] {
        flash.insert(record.key() as u8, encode(&record).unwrap().to_vec());
    }
    flash
}

/// I1, I2: any answer but 200 leaves the readings as they were; a 200 stores all its values and no
/// other. The status is the one of the first thing wrong.
#[test]
fn only_a_report_answered_200_changes_a_reading() {
    let base = flash(bits(&[GridPower, VehicleSoc]), 0, 1);
    proptest!(|(
        token in prop_oneof![4 => Just(Some(A)), 1 => Just(Some(B)), 1 => Just(None)],
        claimed in prop::bool::weighted(0.8),
        resetting in prop::bool::weighted(0.2),
        meanwhile in prop_oneof![
            3 => Just(Meanwhile::Nothing),
            1 => Just(Meanwhile::MeterStored),
            1 => Just(Meanwhile::CarStored),
        ],
        http in prop_oneof![Just(SELECTABLE), (0..=0x1FFFu16).prop_map(|http| http & SELECTABLE)],
        (path, body, fault) in a_body(),
    )| {
        let mut flash = with_http_inputs(&base, http);
        if !claimed {
            flash.remove(&(RecordKey::Credentials as u8));
        }
        let mut unit = Unit::boot(flash);
        let admitted = unit.cells.revisions();
        let config = &unit.rig.config;
        match meanwhile {
            Meanwhile::Nothing => {}
            Meanwhile::MeterStored => { unit.cells.mqtt_stored(config.mqtt(), config.vehicle()); }
            Meanwhile::CarStored => { unit.cells.vehicle_stored(config.vehicle()); }
        }
        if resetting {
            unit.rig.config.factory_reset(0);
        }
        let members: Vec<(Quantity, bool)> = body.split(['{', ',', '}'])
            .filter_map(|member| member.split_once(':'))
            .map(|(name, value)| (quantity_of(name.trim_matches('"')), value == "null"))
            .collect();
        let selected = members.iter().all(|(q, _)| http & (1 << q.index()) != 0);
        let changed = match meanwhile {
            Meanwhile::Nothing => false,
            Meanwhile::MeterStored => true,
            Meanwhile::CarStored => path == CAR,
        };
        let expected = match () {
            () if token != Some(A) || !claimed => 401,
            () if resetting => 503,
            () if changed => 409,
            () if fault == Some(400) => 400,
            () if fault.is_some() || !selected => 422,
            () => 200,
        };

        let before = content(&unit.cells);
        let authorization = token.map(header);
        let ex = unit.post_as(path, &body, authorization.as_deref(), admitted);
        prop_assert_eq!(ex.status, expected, "{}", ex.body);
        let after = content(&unit.cells);
        if expected != 200 {
            prop_assert_eq!(after, before);
            return Ok(());
        }
        let mut readings = before.0.readings;
        for (quantity, null) in members {
            let now = unit.rig.now();
            let stored = after.0.readings[quantity.index()];
            let value = stored.and_then(|r| r.value_milli().ok());
            prop_assert_eq!(value.is_none(), null);
            readings[quantity.index()] = value.map_or(unavailable(now), |v| live(v, now));
        }
        prop_assert_eq!(after.0.readings, readings);
        prop_assert_eq!(after.1, before.1);
    });
}

/// The error of a `null` on the API.
#[test]
fn a_null_is_shown_as_unavailable() {
    let mut unit = Unit::new(&[GridPower, VehicleSoc], &[]);
    unit.send(METER, r#"{"grid_power_w":null}"#);
    unit.send(CAR, r#"{"soc_pct":null}"#);
    assert_eq!(unit.reading(GridPower), unavailable(unit.rig.now()));
    let now = unit.rig.now() + 1_000;
    let error = r#":{"error":"unavailable","age_ms":1000,"retained":false}"#;
    let ex = installer_measurements::get(&mut unit.rig, &unit.cells, now);
    sample("InstallerMeasurements", "unavailable", &ex);
    assert!(
        ex.body.contains(&format!(r#""grid_power"{error}"#)),
        "{}",
        ex.body
    );
    let ex = installer_vehicle::get(&mut unit.rig, &unit.cells, now);
    sample("InstallerVehicle", "unavailable", &ex);
    assert!(ex.body.contains(&format!(r#""soc"{error}"#)), "{}", ex.body);
}

/// The unit of the range decides the member, on the unit that has just been stored too.
#[test]
fn the_unit_that_is_stored_decides_the_member_of_the_range() {
    let mut unit = Unit::new(&[VehicleRange], &[]);
    for (name, unit_set, member, other) in [
        ("mi", RangeUnit::Mi, "range_mi", "range_km"),
        ("km", RangeUnit::Km, "range_km", "range_mi"),
    ] {
        unit.select_car(bits(&[VehicleRange]), 0, name);
        assert_eq!(unit.cells.snapshot().range_unit, unit_set);
        assert_field(&unit.post(CAR, &format!(r#"{{"{other}":187.5}}"#)), other);
        unit.send(CAR, &format!(r#"{{"{member}":187.5}}"#));
        assert_eq!(unit.reading(VehicleRange), live(187_500, unit.rig.now()));
    }
}

/// `ApiError` is what `accept` gives, without the text of the body in its log form.
#[test]
fn a_report_shows_none_of_its_body() {
    let req = request("POST", CAR, r#"{"soc_pct":61.7}"#);
    let shown = format!("{:?}", dispatch(&POLICY, &req));
    assert_eq!(shown, "Ok(InputReport(Vehicle, <withheld>))");
    assert_eq!(ApiError::InputsChanged.status(), 409);
}
