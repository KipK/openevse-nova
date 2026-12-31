//! `m3-http-inputs` tasks 3.4 to 3.6, L1: what the charger makes of readings sent over HTTP, against
//! the same ones over MQTT. Each [`Unit`] has its own config, token, shared readings and charger with
//! its fake controller; the charger takes one snapshot per control turn, as core 1 does.
use evse_core::charger::{
    ChargeStatus, ChargerState, Command, LimitValue, Mode, SessionLimitView, VehicleStatus,
};
use evse_core::measurement::Quantity;
use evse_core::shedding::inputs::InputStatus;
use evse_core::shedding::shedder::{InputView, Reason, SheddingState, INPUTS};
use evse_core::shedding::{Fallback, Settings as Shedding};
use evse_core::solar::{self, Battery, Settings as Solar, SolarStatus, State};
use proptest::prelude::*;
use Quantity::{
    BatteryPower, GridCurrentL1, GridCurrentL2, GridCurrentL3, GridOverrun, GridPower,
    GridPowerLimit, GridVoltage, SolarPower, VehicleChargeLimit, VehicleChargeTimeLeft,
    VehicleRange, VehicleSoc,
};

use crate::input_reports::{bits, flash, Unit, CAR, METER, SELECTABLE};
use crate::input_token::change;

const POWER_LIMIT: Shedding = Shedding {
    enabled: true,
    power_limit_w: 9_000,
    rise_filter_s: 0,
    refresh_delay_s: 60,
    ..Shedding::DISABLED
};
const SUN: Solar = Solar {
    enabled: true,
    ..Solar::DEFAULT
};

/// The member of a report for each quantity, the range in km.
const MEMBERS: [&str; Quantity::COUNT] = [
    "grid_power_w",
    "grid_current_l1_a",
    "grid_current_l2_a",
    "grid_current_l3_a",
    "grid_voltage_v",
    "grid_power_limit_w",
    "battery_power_w",
    "solar_power_w",
    "grid_overrun",
    "soc_pct",
    "range_km",
    "charge_time_left_s",
    "charge_limit_pct",
];

/// Values that a sender has at one moment: text of a number, or `None` for a value it lost.
type Batch = Vec<(Quantity, Option<String>)>;

fn one(quantity: Quantity, value: &str) -> Batch {
    vec![(quantity, Some(value.to_owned()))]
}

/// Each value over the transport of its input: one report per route, one message per topic.
fn tell(unit: &Unit, batch: &Batch, http: u16) {
    let over_http = |q: Quantity| http & bits(&[q]) != 0;
    for (path, of_the_car) in [(METER, false), (CAR, true)] {
        let members: Vec<String> = (batch.iter())
            .filter(|(q, _)| over_http(*q) && Quantity::VEHICLE.contains(q) == of_the_car)
            .map(|(q, value)| {
                let value = value.as_deref().unwrap_or("null");
                format!(r#""{}":{value}"#, MEMBERS[q.index()])
            })
            .collect();
        if !members.is_empty() {
            unit.send(path, &format!("{{{}}}", members.join(",")));
        }
    }
    for (quantity, value) in batch.iter().filter(|(q, _)| !over_http(*q)) {
        unit.receive(*quantity, value.as_deref().unwrap_or("unavailable"), false);
    }
}

fn shedding(unit: &Unit) -> SheddingState {
    unit.rig.h.ch.state(unit.rig.now()).shedding.state
}

fn fallback(kind: Fallback, reason: Reason) -> SheddingState {
    SheddingState::Fallback { kind, reason }
}

fn stop(reason: Reason) -> SheddingState {
    fallback(Fallback::Stop, reason)
}

/// Grid power, then L1 to L3; `None` for one that is not needed.
fn inputs(unit: &Unit) -> [Option<InputStatus>; INPUTS] {
    (unit.rig.h.ch.shedding_inputs()).map(|input| input.map(|input| input.status))
}

/// `batch` every 5 s for `ms`, taken at once.
fn feed(unit: &mut Unit, batch: &Batch, http: u16, ms: u64) {
    for _ in 0..ms / 5_000 {
        tell(unit, batch, http);
        unit.run(5_000);
    }
}

/// Charging under `settings` with `batch` live, all of it over HTTP and MQTT off.
fn charging(settings: Shedding, batch: &Batch) -> Unit {
    let sources: Vec<Quantity> = batch.iter().map(|(q, _)| *q).collect();
    let mut unit = Unit::new(&sources, &[]);
    unit.shedding = settings;
    feed(&mut unit, batch, bits(&sources), 100_000);
    assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
    unit
}

// ---- Load shedding (task 3.4) ------------------------------------------------------------------

/// MQTT off, the needed input over HTTP: the usual caps.
#[test]
fn scenario_http_alone() {
    let mut unit = charging(POWER_LIMIT, &one(GridPower, "3000"));
    assert_eq!(shedding(&unit), SheddingState::Active);
    // 2,760 W over the limit is 12 A.
    unit.send(METER, r#"{"grid_power_w":11760}"#);
    unit.run(1_000);
    assert_eq!(unit.rig.h.shedding_cap_ma(), Some(20_000));
    assert_eq!(unit.rig.h.ctl.capacity_a, 20);
}

#[test]
fn scenario_lost_grid_feed() {
    let mut unit = charging(POWER_LIMIT, &one(GridPower, "3000"));
    let from = unit.rig.h.sent.len();
    unit.send(METER, r#"{"grid_power_w":null}"#);
    unit.run(1_000);
    assert_eq!(shedding(&unit), stop(Reason::InputError));
    assert_eq!(unit.rig.h.shedding_cap_ma(), Some(0));
    assert_eq!(unit.rig.h.control_frames_from(from)[0], "FS");
    // Two readings, 5 s apart.
    unit.send(METER, r#"{"grid_power_w":3000}"#);
    unit.run(5_000);
    assert_eq!(shedding(&unit), stop(Reason::WaitingReadings));
    unit.send(METER, r#"{"grid_power_w":3000}"#);
    unit.turn();
    assert_eq!(shedding(&unit), SheddingState::Active);
}

#[test]
fn scenario_current_limit_only() {
    let settings = Shedding {
        power_limit_w: 0,
        current_limit_ma: 40_000,
        ..POWER_LIMIT
    };
    let batch = [one(GridPower, "3000"), one(GridCurrentL1, "10")].concat();
    let mut unit = charging(settings, &batch);
    unit.send(METER, r#"{"grid_power_w":null,"grid_current_l1_a":10}"#);
    unit.run(1_000);
    let power = unit.reading(GridPower).map(|r| r.value_milli());
    assert!(matches!(power, Some(Err(_))));
    assert_eq!(shedding(&unit), SheddingState::Active);
    assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
}

/// The voltage and the dynamic limit stay in force; the time of the voltage is not renewed.
#[test]
fn scenario_last_usable_values() {
    let batch = [
        one(GridPower, "1000"),
        one(GridVoltage, "236.4"),
        one(GridPowerLimit, "4000"),
    ];
    let mut unit = charging(POWER_LIMIT, &batch.concat());
    let state = |unit: &Unit| {
        let state = unit.rig.h.ch.state(unit.rig.now());
        (state.voltage, state.shedding.power_limit_w)
    };
    let before = state(&unit);
    assert_eq!((before.0.value_mv, before.1), (236_400, Some(4_000)));
    let nulls = r#"{"grid_power_w":1000,"grid_voltage_v":null,"grid_power_limit_w":null}"#;
    unit.send(METER, nulls);
    unit.run(1_000);
    for quantity in [GridVoltage, GridPowerLimit] {
        let raw = unit.reading(quantity).unwrap().value_milli();
        assert!(raw.is_err(), "{quantity:?}");
    }
    assert_eq!(state(&unit), before);
    assert_eq!(shedding(&unit), SheddingState::Active);
}

/// "Two readings after loss": after a silence of more than the refresh delay, the second reading counts
/// from 5000 ms on. Another input, still silent, stays stale.
#[test]
fn scenario_two_readings_after_loss() {
    let settings = Shedding {
        current_limit_ma: 40_000,
        ..POWER_LIMIT
    };
    let http = bits(&[GridPower, GridCurrentL1, GridCurrentL2, GridCurrentL3]);
    let batch = [
        one(GridPower, "3000"),
        one(GridCurrentL1, "10"),
        one(GridCurrentL2, "10"),
        one(GridCurrentL3, "10"),
    ];
    let mut unit = Unit::boot(flash(http, 0, 3));
    unit.shedding = settings;
    feed(&mut unit, &batch.concat(), http, 20_000);
    assert_eq!(inputs(&unit), [Some(InputStatus::Live); 4]);
    unit.run(61_000);
    assert_eq!(inputs(&unit), [Some(InputStatus::Stale); 4]);

    use InputStatus::{Live, Stale, Waiting};
    for (wait_ms, status) in [(0, Waiting), (4_999, Waiting), (1, Live)] {
        unit.rig.h.advance(wait_ms);
        unit.send(METER, r#"{"grid_power_w":3000}"#);
        unit.turn();
        let expected = [status, Stale, Stale, Stale].map(Some);
        assert_eq!(inputs(&unit), expected, "after {wait_ms} ms more");
    }
    assert_eq!(shedding(&unit), stop(Reason::InputStale));
}

/// L1 and L2 over HTTP, L3 over MQTT: each recovers alone.
#[test]
fn scenario_mixed_phase_sources() {
    let http = bits(&[GridCurrentL1, GridCurrentL2]);
    let mut unit = Unit::boot(flash(http, bits(&[GridCurrentL3]), 3));
    unit.shedding = Shedding {
        power_limit_w: 0,
        current_limit_ma: 40_000,
        ..POWER_LIMIT
    };
    let phases = [one(GridCurrentL1, "10"), one(GridCurrentL2, "10")].concat();
    feed(&mut unit, &phases, http, 10_000);
    let [_, currents @ ..] = inputs(&unit);
    use InputStatus::{Live, Waiting};
    assert_eq!(currents, [Live, Live, Waiting].map(Some));
    assert_eq!(shedding(&unit), stop(Reason::WaitingReadings));

    let all = [phases, one(GridCurrentL3, "10")].concat();
    tell(&unit, &all, http);
    unit.run(5_000);
    assert_eq!(shedding(&unit), stop(Reason::WaitingReadings));
    tell(&unit, &all, http);
    unit.turn();
    assert_eq!(shedding(&unit), SheddingState::Active);
}

/// HTTP L3 stops, the two others go on over MQTT.
#[test]
fn scenario_one_required_phase_stops() {
    let http = bits(&[GridCurrentL3]);
    let mut unit = Unit::boot(flash(http, bits(&[GridCurrentL1, GridCurrentL2]), 3));
    unit.shedding = Shedding {
        power_limit_w: 0,
        current_limit_ma: 60_000,
        ..POWER_LIMIT
    };
    let others = [one(GridCurrentL1, "10"), one(GridCurrentL2, "10")].concat();
    let all = [others.clone(), one(GridCurrentL3, "10")].concat();
    feed(&mut unit, &all, http, 100_000);
    assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
    // The last L3 is 5 s old.
    feed(&mut unit, &others, http, 55_000);
    assert_eq!(shedding(&unit), SheddingState::Active);
    unit.run(1_000);
    assert_eq!(shedding(&unit), stop(Reason::InputStale));
    assert_eq!(unit.rig.h.shedding_cap_ma(), Some(0));

    // Back: two readings, then the resume dwell.
    feed(&mut unit, &all, http, 10_000);
    assert_eq!(shedding(&unit), SheddingState::Active);
    assert_ne!(unit.rig.h.status(), ChargeStatus::Charging);
    feed(&mut unit, &all, http, 60_000);
    assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
}

/// `mqtt`: the broker goes offline, the HTTP reports go on.
#[test]
fn scenario_no_broker_for_one_source() {
    let http = bits(&[GridPower]);
    let mut unit = Unit::boot(flash(http, bits(&[GridCurrentL1]), 1));
    unit.shedding = Shedding {
        current_limit_ma: 40_000,
        ..POWER_LIMIT
    };
    let power = one(GridPower, "3000");
    let both = [power.clone(), one(GridCurrentL1, "10")].concat();
    feed(&mut unit, &both, http, 20_000);
    feed(&mut unit, &power, http, 70_000);
    let [grid_power, l1, ..] = inputs(&unit);
    assert_eq!(grid_power, Some(InputStatus::Live));
    assert_eq!(l1, Some(InputStatus::Stale));
}

/// No source, and one of two.
#[test]
fn scenario_one_required_input_still_available() {
    let both = Shedding {
        current_limit_ma: 40_000,
        ..POWER_LIMIT
    };
    let mut unit = Unit::new(&[GridCurrentL1], &[]);
    unit.shedding = both;
    feed(&mut unit, &one(GridCurrentL1, "10"), u16::MAX, 10_000);
    assert_eq!(shedding(&unit), stop(Reason::InputMissing));
    let [grid_power, l1, ..] = inputs(&unit);
    assert_eq!(grid_power, Some(InputStatus::Missing));
    assert_eq!(l1, Some(InputStatus::Live));
}

/// Also with topics that MQTT, once disabled, brings no more.
#[test]
fn scenario_shedding_on_with_mqtt_disabled() {
    let mut unit = Unit::new(&[], &[]);
    unit.shedding = POWER_LIMIT;
    unit.run(1_000);
    assert_eq!(shedding(&unit), stop(Reason::NoSource));
    unit.select_meter(0, bits(&[GridPower]));
    unit.run(1_000);
    assert_eq!(shedding(&unit), stop(Reason::NoSource));
    unit.select_meter(bits(&[GridPower]), 0);
    unit.run(1_000);
    assert_eq!(shedding(&unit), stop(Reason::WaitingReadings));
}

/// MQTT replaced by HTTP during a charge: nothing of before counts, nor does a late packet.
#[test]
fn scenario_replacing_the_meter() {
    let min = Shedding {
        fallback: Fallback::Min,
        ..POWER_LIMIT
    };
    let mut unit = Unit::new(&[], &[GridPower]);
    unit.shedding = min;
    feed(&mut unit, &one(GridPower, "3000"), 0, 100_000);
    assert_eq!(shedding(&unit), SheddingState::Active);
    let mut former = api::mqtt::dispatch::SessionRx::new(unit.cells.rev(), false);
    unit.select_meter(bits(&[GridPower]), 0);
    unit.run(1_000);
    let waiting = fallback(Fallback::Min, Reason::WaitingReadings);
    assert_eq!(shedding(&unit), waiting);
    assert_eq!(unit.rig.h.shedding_cap_ma(), Some(6_000));

    let (now, topics) = (unit.rig.now(), [("in/grid_power", GridPower)]);
    api::mqtt::dispatch::dispatch(
        &unit.cells,
        &mut former,
        &topics,
        "in/grid_power",
        b"0",
        false,
        now,
    );
    assert_eq!(unit.reading(GridPower), None);
    unit.run(5_000);
    unit.send(METER, r#"{"grid_power_w":0}"#);
    unit.run(5_000);
    assert_eq!(shedding(&unit), waiting);
    assert_eq!(unit.rig.h.shedding_cap_ma(), Some(6_000));
}

// ---- The dynamic power limit without a repeat ---------------------------------------------------

/// Under a configured limit of 9000 W, a limit of 4000 W told once.
fn lowered() -> Unit {
    let batch = [one(GridPower, "1000"), one(GridPowerLimit, "4000")].concat();
    let mut unit = Unit::new(&[GridPower, GridPowerLimit], &[]);
    unit.shedding = POWER_LIMIT;
    tell(&unit, &batch, u16::MAX);
    unit.run(5_000);
    unit
}

fn limit_w(unit: &Unit) -> Option<u32> {
    unit.rig.h.ch.state(unit.rig.now()).shedding.power_limit_w
}

#[test]
fn scenario_sent_once() {
    let mut unit = lowered();
    unit.run(10 * 3_600_000);
    assert_eq!(limit_w(&unit), Some(4_000));
}

/// It comes back at the first control turn after a report.
#[test]
fn scenario_restart_under_a_lowered_limit() {
    let unit = lowered();
    assert_eq!(limit_w(&unit), Some(4_000));
    let mut unit = Unit::boot(unit.rig.flash);
    unit.shedding = POWER_LIMIT;
    feed(&mut unit, &one(GridPower, "1000"), u16::MAX, 10_000);
    assert_eq!(limit_w(&unit), Some(9_000));
    unit.send(METER, r#"{"grid_power_limit_w":4000}"#);
    unit.turn();
    assert_eq!(limit_w(&unit), Some(4_000));
}

/// Another broker is stored: as after a restart, but with the cap that was in force.
#[test]
fn scenario_another_broker_address() {
    let mut unit = lowered();
    let cap = unit.rig.h.shedding_cap_ma();
    crate::installer_mqtt::with_password(&mut unit.rig);
    crate::installer_mqtt::apply(&unit.rig, &unit.cells, &Ok(()));
    unit.turn();
    assert_eq!(limit_w(&unit), Some(9_000));
    assert!(unit.rig.h.shedding_cap_ma() <= cap);
    unit.send(METER, r#"{"grid_power_limit_w":4000}"#);
    unit.turn();
    assert_eq!(limit_w(&unit), Some(4_000));
}

// ---- Solar charging (task 3.5) -----------------------------------------------------------------

/// Mode Solar with these inputs, not told anything yet.
fn in_the_sun(settings: Solar, http: u16, mqtt: u16) -> Unit {
    let mut unit = Unit::boot(flash(http, mqtt, 1));
    unit.solar = settings;
    unit.shedding.refresh_delay_s = 60;
    unit.turn();
    let mode = Command::SetMode(Mode::Solar);
    unit.rig.h.command(mode).expect("the option is on");
    unit
}

fn solar_state(unit: &Unit) -> State {
    unit.rig.h.ch.solar_status().state
}

/// A battery over HTTP counts as one: without its reading, "battery first" charges nothing.
#[test]
fn the_battery_over_http_is_waited_for() {
    let first = Solar {
        battery: Battery::BatteryFirst,
        ..SUN
    };
    let http = bits(&[GridPower, BatteryPower]);
    let mut unit = in_the_sun(first, http, 0);
    let grid = one(GridPower, "-4000");
    // The controller charged at the start: the hold first.
    feed(&mut unit, &grid, http, 310_000);
    let waiting = State::NoData(solar::Reason::Input(Reason::WaitingReadings));
    assert_eq!(solar_state(&unit), waiting);
    assert_eq!(unit.rig.h.solar_cap_ma(), Some(0));
    let both = [grid.clone(), one(BatteryPower, "0")].concat();
    feed(&mut unit, &both, http, 100_000);
    assert_eq!(solar_state(&unit), State::Following);

    // Without a source for the battery it is not waited for.
    let mut unit = in_the_sun(first, bits(&[GridPower]), 0);
    feed(&mut unit, &grid, http, 100_000);
    assert_eq!(solar_state(&unit), State::Following);
}

/// Car first, a hold in progress: one report holds both powers, and counts as one reading. The hold
/// ends 60 s after the first one that is enough.
#[test]
fn scenario_an_http_batch_during_a_hold() {
    let car_first = Solar {
        battery: Battery::CarFirst,
        ..SUN
    };
    let http = bits(&[GridPower, BatteryPower]);
    let run = |over: u16| {
        let mut unit = in_the_sun(car_first, over, http & !over);
        let batch =
            |grid: &str, battery: &str| [one(GridPower, grid), one(BatteryPower, battery)].concat();
        feed(&mut unit, &batch("-4000", "0"), over, 100_000);
        assert_eq!(solar_state(&unit), State::Following);
        feed(&mut unit, &batch("3000", "0"), over, 30_000);
        assert_eq!(solar_state(&unit), State::Holding);
        // The purchase is what the battery takes: enough again.
        let enough_at = unit.rig.now();
        while solar_state(&unit) == State::Holding {
            feed(&mut unit, &batch("1000", "-6000"), over, 5_000);
        }
        (unit.rig.now() - enough_at, unit.rig.h.solar_cap_ma())
    };
    let (held_ms, cap) = run(http);
    assert!((60_000..=70_000).contains(&held_ms), "{held_ms}");
    assert_eq!((held_ms, cap), run(0));
}

/// Car first, the battery over MQTT and the grid over HTTP, and only the grid goes on.
#[test]
fn scenario_mixed_feeds() {
    let car_first = Solar {
        battery: Battery::CarFirst,
        ..SUN
    };
    let http = bits(&[GridPower]);
    let mut unit = in_the_sun(car_first, http, bits(&[BatteryPower]));
    let grid = one(GridPower, "-4000");
    let both = [grid.clone(), one(BatteryPower, "0")].concat();
    feed(&mut unit, &both, http, 100_000);
    assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
    let told = unit.reading(BatteryPower);
    feed(&mut unit, &grid, http, 60_000);
    assert_eq!(unit.reading(BatteryPower), told);
    let stale = State::NoData(solar::Reason::Input(Reason::InputStale));
    assert_eq!(solar_state(&unit), stale);
    assert_eq!(unit.rig.h.solar_cap_ma(), Some(6_000));
    feed(&mut unit, &grid, http, 305_000);
    assert_eq!(unit.rig.h.solar_cap_ma(), Some(0));
    assert_ne!(unit.rig.h.status(), ChargeStatus::Charging);
}

/// The battery empties into the grid, which only its power tells: once MQTT is off, that power is still
/// waited for and the export of the grid alone starts nothing.
#[test]
fn scenario_mqtt_turned_off_with_battery_first() {
    let first = Solar {
        battery: Battery::BatteryFirst,
        ..SUN
    };
    let http = bits(&[GridPower]);
    let mut unit = in_the_sun(first, http, bits(&[BatteryPower]));
    let grid = one(GridPower, "-3000");
    let both = [grid.clone(), one(BatteryPower, "3300")].concat();
    // The controller charged at the start: the hold first.
    feed(&mut unit, &both, http, 310_000);
    assert_eq!(unit.rig.h.solar_cap_ma(), Some(0));

    crate::installer_mqtt::turn_off(&mut unit.rig);
    crate::installer_mqtt::apply(&unit.rig, &unit.cells, &Ok(()));
    for _ in 0..60 {
        feed(&mut unit, &grid, http, 5_000);
        assert_eq!(unit.rig.h.solar_cap_ma(), Some(0));
    }
    let waiting = State::NoData(solar::Reason::Input(Reason::WaitingReadings));
    assert_eq!(solar_state(&unit), waiting);
    assert_ne!(unit.rig.h.status(), ChargeStatus::Charging);
}

// ---- The vehicle (task 3.6) --------------------------------------------------------------------

/// A car that charges and tells its values over HTTP, or over MQTT.
fn car(over_http: bool) -> (Unit, u16) {
    let all = Quantity::VEHICLE_BITS;
    let http = if over_http { all } else { 0 };
    let mut unit = Unit::boot(flash(http, all & !http, 1));
    unit.rig.h.ctl.ev_flag = true;
    unit.run(100_000);
    assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
    (unit, http)
}

fn on_both_transports(test: impl Fn(Unit, u16)) {
    for over_http in [true, false] {
        let (unit, http) = car(over_http);
        test(unit, http);
    }
}

/// `value` taken by a turn of its own, a millisecond after the one before.
fn car_tells(unit: &mut Unit, http: u16, quantity: Quantity, value: Option<&str>) {
    unit.run(1);
    tell(unit, &vec![(quantity, value.map(str::to_owned))], http);
    unit.run(1);
}

fn set_limit(unit: &mut Unit, value: LimitValue) {
    let set = unit.rig.h.command(Command::SetSessionLimit(value));
    set.expect("the value is available");
}

/// The limit in force: whether it is reached.
fn reached(unit: &Unit) -> Option<bool> {
    (unit.rig.h.ch.session_limit()).map(|view| view.limit.reached)
}

fn values(unit: &Unit) -> VehicleStatus {
    unit.rig.h.ch.vehicle_status(unit.rig.now())
}

fn soc(unit: &Unit) -> Option<u32> {
    values(unit).soc_pct.map(|v| v.value)
}

fn plug(unit: &mut Unit, there: bool) {
    let h = &mut unit.rig.h;
    h.ctl.awake_state = if there { 0x03 } else { 0x01 };
    let at = h.ctl.wake_by_itself(h.now);
    h.inject(&at);
    unit.run(15_000);
    let presence = unit.rig.h.ch.state(unit.rig.now()).energy.presence;
    assert_eq!(presence, Some(there));
}

#[test]
fn scenario_an_http_sender_loses_soc() {
    on_both_transports(|mut unit, http| {
        car_tells(&mut unit, http, VehicleSoc, Some("62"));
        set_limit(&mut unit, LimitValue::SocPct(80));
        car_tells(&mut unit, http, VehicleSoc, None);
        assert_eq!(soc(&unit), None);
        unit.run(600_000);
        assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
        assert_eq!(reached(&unit), Some(false));
        car_tells(&mut unit, http, VehicleSoc, Some("80"));
        assert_eq!(reached(&unit), Some(true));
    });
}

/// A value lives 86400 s, each its own.
#[test]
fn scenario_range_reports_alone() {
    on_both_transports(|mut unit, http| {
        car_tells(&mut unit, http, VehicleSoc, Some("62"));
        let Some(told_ms) = values(&unit).soc_pct.unwrap().received_at_ms else {
            panic!("live")
        };
        unit.run(told_ms + 86_390_000 - unit.rig.now());
        car_tells(&mut unit, http, VehicleRange, Some("285"));
        unit.run(told_ms + 86_400_000 - unit.rig.now());
        assert_eq!(soc(&unit), Some(62));
        unit.run(1_000);
        assert_eq!(soc(&unit), None);
        let now = unit.rig.now();
        let range = values(&unit).range.unwrap();
        assert_eq!((range.value, range.age_s(now)), (285, Some(10)));
    });
}

/// The value of before the plug-in, and its repeat, reach no limit.
#[test]
fn scenario_value_from_before_plug_in() {
    on_both_transports(|mut unit, http| {
        plug(&mut unit, false);
        car_tells(&mut unit, http, VehicleSoc, Some("85"));
        plug(&mut unit, true);
        set_limit(&mut unit, LimitValue::SocPct(80));
        for value in ["85", "85", "40"] {
            car_tells(&mut unit, http, VehicleSoc, Some(value));
            assert_eq!(reached(&unit), Some(false), "{value}");
        }
        car_tells(&mut unit, http, VehicleSoc, Some("80"));
        assert_eq!(reached(&unit), Some(true));
    });
}

/// `62` from before the plug-in is known; a store forgets it, so its repeat counts as told since.
#[test]
fn an_old_soc_repeated_after_a_store_is_judged_alike() {
    let judged = [true, false].map(|over_http| {
        let (mut unit, http) = car(over_http);
        plug(&mut unit, false);
        car_tells(&mut unit, http, VehicleSoc, Some("85"));
        plug(&mut unit, true);
        unit.select_car(http, Quantity::VEHICLE_BITS & !http, "km");
        unit.run(1);
        assert_eq!(soc(&unit), None);
        car_tells(&mut unit, http, VehicleSoc, Some("85"));
        set_limit(&mut unit, LimitValue::SocPct(80));
        car_tells(&mut unit, http, VehicleSoc, Some("85"));
        (soc(&unit), reached(&unit), unit.rig.h.status())
    });
    assert_eq!(judged[0], judged[1]);
}

/// The charge limit of the car is shown, and stops nothing. The time left counts down.
#[test]
fn scenario_display_limit() {
    on_both_transports(|mut unit, http| {
        let batch = [
            one(VehicleChargeLimit, "85"),
            one(VehicleChargeTimeLeft, "3600"),
        ];
        unit.run(1);
        tell(&unit, &batch.concat(), http);
        unit.run(60_000);
        let (status, now) = (values(&unit), unit.rig.now());
        assert_eq!(status.charge_limit_pct.map(|v| v.value), Some(85));
        assert_eq!(status.charge_time_left_s(now), Some(3_540));
        assert_eq!(reached(&unit), None);
    });
}

#[test]
fn scenario_resume_without_a_report() {
    on_both_transports(|mut unit, http| {
        car_tells(&mut unit, http, VehicleChargeTimeLeft, Some("3600"));
        let left = |unit: &Unit| values(unit).charge_time_left_s(unit.rig.now());
        assert!(left(&unit).is_some());
        unit.rig.h.command(Command::Pause).unwrap();
        unit.run(60_000);
        unit.rig.h.command(Command::Resume).unwrap();
        unit.run(60_000);
        assert_eq!(unit.rig.h.status(), ChargeStatus::Charging);
        assert_eq!(left(&unit), None);
        car_tells(&mut unit, http, VehicleChargeTimeLeft, Some("1800"));
        assert!(left(&unit).is_some());
    });
}

/// The values in the former unit are gone with it.
#[test]
fn a_change_of_unit_drops_the_range() {
    let (mut unit, http) = car(true);
    car_tells(&mut unit, http, VehicleRange, Some("285"));
    assert_eq!(values(&unit).range.map(|v| v.value), Some(285));
    unit.select_car(http, 0, "mi");
    unit.run(1);
    assert_eq!(values(&unit).range, None);
    unit.send(CAR, r#"{"range_mi":177.9}"#);
    unit.run(1);
    assert_eq!(values(&unit).range.map(|v| v.value), Some(177));
}

// ---- The properties of task 3.4 ----------------------------------------------------------------

/// What happens before the next readings.
#[derive(Clone, Copy, Debug)]
enum Between {
    Nothing,
    MeterStored,
    CarStored,
    SocLimit,
}

#[derive(Clone, Debug)]
struct Step {
    between: Between,
    batch: Batch,
    then_ms: u64,
}

fn a_value(quantity: Quantity) -> BoxedStrategy<Option<String>> {
    let (min, max) = match quantity {
        GridPower => (-8_000_000, 12_000_000),
        GridCurrentL1 | GridCurrentL2 | GridCurrentL3 => (-10_000, 60_000),
        GridVoltage => (80_000, 480_000),
        GridPowerLimit => (0, 12_000_000),
        BatteryPower => (-4_000_000, 4_000_000),
        SolarPower => (0, 8_000_000),
        GridOverrun => (0, 1_000),
        VehicleSoc | VehicleChargeLimit => (0, 100_000),
        VehicleRange => (0, 2_000_000),
        VehicleChargeTimeLeft => (0, 604_800_000),
    };
    // `true` and `false` read the same over both transports.
    if quantity == GridOverrun {
        return prop_oneof![1 => Just(None), 8 => any::<bool>().prop_map(|on| Some(on.to_string()))]
            .boxed();
    }
    let text = |milli: i32| {
        let sign = if milli < 0 { "-" } else { "" };
        let milli = milli.unsigned_abs();
        format!("{sign}{}.{:03}", milli / 1_000, milli % 1_000)
    };
    prop_oneof![1 => Just(None), 8 => (min..=max).prop_map(move |v| Some(text(v)))].boxed()
}

fn a_batch() -> impl Strategy<Value = Batch> {
    let selectable = (Quantity::ALL.into_iter()).filter(|q| SELECTABLE & bits(&[*q]) != 0);
    let each = selectable.map(|q| {
        prop::option::weighted(0.5, a_value(q)).prop_map(move |value| value.map(|v| (q, v)))
    });
    each.collect::<Vec<_>>()
        .prop_map(|batch| batch.into_iter().flatten().collect())
}

fn a_step() -> impl Strategy<Value = Step> {
    let between = prop_oneof![
        20 => Just(Between::Nothing),
        1 => Just(Between::MeterStored),
        1 => Just(Between::CarStored),
        2 => Just(Between::SocLimit),
    ];
    let then_ms = prop_oneof![
        1 => Just(0),
        1 => Just(100),
        1 => Just(4_999),
        6 => Just(5_000),
        2 => Just(20_000),
        1 => Just(61_000),
    ];
    (between, a_batch(), then_ms).prop_map(|(between, batch, then_ms)| Step {
        between,
        batch,
        then_ms,
    })
}

#[derive(Clone, Debug)]
struct Options {
    shedding: Shedding,
    solar: Solar,
    mode: Mode,
}

fn some_options() -> impl Strategy<Value = Options> {
    let limits = prop_oneof![Just((9_000, 0)), Just((0, 40_000)), Just((9_000, 40_000))];
    let battery = prop_oneof![
        Just(Battery::None),
        Just(Battery::BatteryFirst),
        Just(Battery::CarFirst)
    ];
    let mode = prop_oneof![Just(Mode::Normal), Just(Mode::Solar)];
    (limits, any::<(bool, bool)>(), battery, mode).prop_map(
        |((power_limit_w, current_limit_ma), (stops, filter), battery, mode)| Options {
            shedding: Shedding {
                power_limit_w,
                current_limit_ma,
                fallback: if stops { Fallback::Stop } else { Fallback::Min },
                rise_filter_s: if filter { 30 } else { 0 },
                ..POWER_LIMIT
            },
            solar: Solar { battery, ..SUN },
            mode,
        },
    )
}

/// A unit with every input over HTTP for the bits of `http`, over MQTT for the others.
struct Traced {
    unit: Unit,
    http: u16,
}

impl Traced {
    fn new(http: u16, phases: u8, options: &Options) -> Traced {
        let mut unit = Unit::boot(flash(http, SELECTABLE & !http, phases));
        (unit.shedding, unit.solar) = (options.shedding, options.solar);
        unit.turn();
        let mode = Command::SetMode(options.mode);
        unit.rig.h.command(mode).expect("the options are on");
        Traced { unit, http }
    }

    fn step(&mut self, step: &Step) {
        let Traced { unit, http } = self;
        let config = &unit.rig.config;
        match step.between {
            Between::Nothing => {}
            Between::MeterStored => {
                unit.cells.mqtt_stored(config.mqtt(), config.vehicle());
            }
            Between::CarStored => {
                unit.cells.vehicle_stored(config.vehicle());
            }
            Between::SocLimit => {
                let limit = Command::SetSessionLimit(LimitValue::SocPct(80));
                let _ = unit.rig.h.command(limit);
            }
        }
        tell(unit, &step.batch, *http);
        unit.run(step.then_ms);
    }

    /// Every cap, gate and status that the readings decide.
    fn outcome(&self) -> Outcome {
        let (ch, now) = (&self.unit.rig.h.ch, self.unit.rig.now());
        Outcome {
            state: ch.state(now),
            solar: ch.solar_status(),
            inputs: ch.shedding_inputs(),
            vehicle: ch.vehicle_status(now),
            limit: ch.session_limit(),
        }
    }
}

#[derive(Debug, PartialEq)]
struct Outcome {
    state: ChargerState,
    solar: SolarStatus,
    inputs: [Option<InputView>; INPUTS],
    vehicle: VehicleStatus,
    limit: Option<SessionLimitView>,
}

#[derive(Clone, Copy, Debug)]
enum Loss {
    Silence,
    /// For these measurements.
    Nulls(u16),
    /// Every measurement comes over MQTT from now on, and no message does.
    Switch,
    Revocation,
}

/// Readings that allow the most.
fn plenty() -> Batch {
    let grid = [one(GridPower, "-8000"), one(GridCurrentL1, "-10")];
    let house = [one(BatteryPower, "0"), one(GridPowerLimit, "12000")];
    [grid, house].concat().concat()
}

proptest! {
    /// I3: over MQTT, over HTTP or over both, the same trace gives the same charge.
    #[test]
    fn the_transport_changes_nothing(
        options in some_options(),
        three_phases in any::<bool>(),
        mixed in (0..=0x1FFFu16).prop_map(|mixed| mixed & SELECTABLE),
        steps in prop::collection::vec(a_step(), 1..25),
    ) {
        let phases = if three_phases { 3 } else { 1 };
        let mut units = [SELECTABLE, 0, mixed].map(|http| Traced::new(http, phases, &options));
        for (n, step) in steps.iter().enumerate() {
            let outcomes = units.each_mut().map(|unit| {
                unit.step(step);
                unit.outcome()
            });
            let [http, mqtt, both] = outcomes;
            prop_assert_eq!(&http, &mqtt, "step {}", n);
            prop_assert_eq!(&http, &both, "step {}, mixed", n);
        }
    }

    /// I3: no way of losing the readings raises a cap, whatever they were, and neither does a sender
    /// that goes on without the token or for an input that has another source now.
    #[test]
    fn a_lost_source_never_raises_a_cap(
        options in some_options(),
        steps in prop::collection::vec(a_step(), 1..15),
        steady in any::<bool>(),
        loss in prop_oneof![
            Just(Loss::Silence),
            (1..=0xFFu16).prop_map(Loss::Nulls),
            Just(Loss::Switch),
            Just(Loss::Revocation),
        ],
        after in prop::collection::vec(prop_oneof![1..=5_000u64, Just(20_000), Just(61_000)], 1..12),
    ) {
        let mut traced = Traced::new(SELECTABLE, 1, &options);
        for step in &steps {
            // The end of the overrun signal lifts what it held, by design (`m5-overrun-signal`
            // D4): it is no source whose loss this is about.
            let mut step = step.clone();
            step.batch.retain(|(quantity, _)| *quantity != GridOverrun);
            traced.step(&step);
        }
        let Traced { mut unit, http } = traced;
        if steady {
            feed(&mut unit, &plenty(), http, 100_000);
        }
        unit.turn();
        let caps = |unit: &Unit| {
            let caps = [unit.rig.h.shedding_cap_ma(), unit.rig.h.solar_cap_ma()];
            caps.map(|cap| cap.unwrap_or(u32::MAX))
        };
        let mut last = caps(&unit);
        match loss {
            Loss::Silence => {}
            Loss::Nulls(lost) => {
                let lost = Quantity::ALL.into_iter().filter(|q| lost & bits(&[*q]) != 0);
                tell(&unit, &lost.map(|q| (q, None)).collect(), http);
            }
            Loss::Switch => unit.select_meter(0, http),
            Loss::Revocation => {
                prop_assert_eq!(change(&mut unit.rig, "revoke", 0).status, 200);
            }
        }
        for ms in after {
            if matches!(loss, Loss::Switch | Loss::Revocation) {
                let refused = unit.post(METER, r#"{"grid_power_w":-8000,"grid_current_l1_a":-10}"#);
                let status = if matches!(loss, Loss::Switch) { 422 } else { 401 };
                prop_assert_eq!(refused.status, status);
            }
            unit.run(ms);
            let now = caps(&unit);
            prop_assert!(now[0] <= last[0] && now[1] <= last[1], "{:?} then {:?}", last, now);
            last = now;
        }
    }
}
