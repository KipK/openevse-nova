//! Received messages to readings (design D4, D11): the topic match, the retain rules, and the
//! hand-off cells with their rev-tagged writes.
//!
//! [`ReadingCells`] is the volatile interface to the meter input: the latest reading per
//! [`Quantity`], RAM only, readable from either core through one [`ReadingCells::snapshot`]. The
//! MQTT task writes through [`dispatch`]; the settings applier calls
//! [`ReadingCells::settings_changed`], or [`ReadingCells::vehicle_changed`] for the vehicle settings,
//! in every task state.
//!
//! **Rev.** A session takes [`ReadingCells::rev`] when it starts and tags every write with it. A
//! settings change bumps the rev and clears every cell in one critical section, so an old session
//! that is still running cannot refill a cell between the clear and its own end: its write finds
//! another rev and is dropped, in the same critical section as the write (I3).
//!
//! **Two revs** (change `m3-vehicle-data`, design D1). `rev` moves at every store: the session, its
//! writes and its commands follow it. `meter_rev` moves at an MQTT or measurement store only: load
//! shedding, solar charging and the voltage follow it, so a store of the vehicle settings makes them
//! forget nothing. That store clears the values of the car alone.
//!
//! **Retained messages (D11).** With the option off a RETAIN = 1 message never reaches a cell
//! (I1), except on the dynamic power limit topic, which can only lower, and on those of the car: a
//! car often says nothing for hours, and its values wait for no other message. With it on it is
//! stored as `Received::Retained` (I12), unless a live message of the same session already stored this
//! quantity (I13: the order of a replay and a live message is not relied on). `live_stored`
//! counts live stores only (S2). The overrun signal is apart: a replay has no age, so it is dropped
//! whatever the option (`m5-overrun-signal` D2).

use core::cell::RefCell;

use config::{MqttMeasurements, MqttSettings, VehicleSettings, OVERRUN_DELAY_DEFAULT_S};
use critical_section::Mutex;
use evse_core::measurement::{
    parse_on_off, parse_raw, PayloadError, Quantity, RangeUnit, RawReading, Received,
};

use crate::input_token::InputAuthorized;

/// What became of one received PUBLISH.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatched {
    /// The reading of this quantity was replaced (by a value or by an error, I2).
    Stored(Quantity),
    /// The message matched a topic but came from a session that a settings change ended (I3).
    StaleSession,
    /// RETAIN = 1 and it did not reach a cell: the option is off (I1), or a live message of the
    /// session already stored this quantity (I13).
    RetainedDropped,
    /// No configured topic matches (I4).
    UnknownTopic,
}

/// Counters for the MQTT status. They wrap and are not cleared by a settings change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    /// Live readings stored, per [`Quantity::index`]. A retained store never moves it (S2), so
    /// a consumer watching it never takes a reconnect replay for a refresh.
    pub live_stored: [u32; Quantity::COUNT],
    /// Retained messages that did not reach a cell: all of them with the option off, the
    /// I13 ones with it on. And every retained command (`m3-mqtt-discovery` INV2).
    pub retained_dropped: u32,
    pub unknown_topic: u32,
    /// Inbound packets above the announced maximum (counted by the MQTT task).
    pub oversized: u32,
}

/// The readings and the revs they were received under, read in one critical section (S4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// Bumped by every settings change: for `Charger::observe_vehicle`. A consumer drops its own
    /// per-quantity memory when its rev differs from the one it saw.
    pub rev: u32,
    /// Bumped by every settings change but one of the vehicle settings: for
    /// `Charger::observe_grid`.
    pub meter_rev: u32,
    /// The measurements that have a source under `rev` ([`configured_bits`]), and the values of the car
    /// that have one, a topic with MQTT disabled included.
    pub configured: u16,
    /// The unit of [`Quantity::VehicleRange`].
    pub range_unit: RangeUnit,
    /// The delay of the overrun signal, stored with its source: for `Charger::observe_grid`.
    pub overrun_delay_s: u8,
    /// By [`Quantity::index`]; every value of the car was received under `rev`, every other reading
    /// under `meter_rev`.
    pub readings: [Option<RawReading>; Quantity::COUNT],
}

/// The inputs that one HTTP report may hold, with the settings that it depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputGroup {
    Measurements,
    Vehicle,
}

/// Both revs at one moment. A request takes them before its body, to be refused if settings that its
/// report depends on are stored meanwhile (`m3-http-inputs` D4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Revisions {
    rev: u32,
    meter_rev: u32,
}

impl Revisions {
    /// A store of the vehicle settings leaves the reports of the meter alone (I5).
    pub(crate) fn same_for(self, group: InputGroup, other: Revisions) -> bool {
        match group {
            InputGroup::Measurements => self.meter_rev == other.meter_rev,
            InputGroup::Vehicle => self.rev == other.rev,
        }
    }
}

/// What a session tells [`dispatch`]: its rev, its settings' option and, per quantity, whether
/// a live message of this session already stored it. A new value per session clears the bits.
///
/// Neither `Clone` nor `Copy`: the bits are per-session state (I13), and a silent copy into an
/// async block would lose them. A session passes the same `&mut SessionRx` to every receive point.
#[derive(Debug)]
pub struct SessionRx {
    rev: u32,
    use_retained: bool,
    live_seen: [bool; Quantity::COUNT],
}

impl SessionRx {
    /// A session started under `rev` with the settings' `use_retained`. Read the rev before the
    /// settings (I1): a store between the two makes every write of the session stale.
    pub const fn new(rev: u32, use_retained: bool) -> SessionRx {
        SessionRx {
            rev,
            use_retained,
            live_seen: [false; Quantity::COUNT],
        }
    }
}

#[derive(Debug)]
struct Inner {
    rev: u32,
    meter_rev: u32,
    configured: u16,
    range_unit: RangeUnit,
    overrun_delay_s: u8,
    readings: [Option<RawReading>; Quantity::COUNT],
    counters: Counters,
}

impl Inner {
    fn revisions(&self) -> Revisions {
        Revisions {
            rev: self.rev,
            meter_rev: self.meter_rev,
        }
    }

    fn meter_changed(&mut self, configured: u16) -> u32 {
        self.configured = configured;
        self.readings = [None; Quantity::COUNT];
        self.meter_rev = self.meter_rev.wrapping_add(1);
        self.rev = self.rev.wrapping_add(1);
        self.rev
    }
}

/// The latest reading per quantity, behind a critical section.
#[derive(Debug)]
pub struct ReadingCells {
    inner: Mutex<RefCell<Inner>>,
}

impl Default for ReadingCells {
    fn default() -> Self {
        Self::new()
    }
}

/// The receive time of either kind, for the I5 floor only.
fn time_of(r: &RawReading) -> u64 {
    match r.received() {
        Received::Live { at_ms } | Received::Retained { at_ms } => at_ms,
    }
}

impl ReadingCells {
    pub const fn new() -> Self {
        ReadingCells {
            inner: Mutex::new(RefCell::new(Inner {
                rev: 0,
                meter_rev: 0,
                configured: 0,
                range_unit: RangeUnit::Km,
                overrun_delay_s: OVERRUN_DELAY_DEFAULT_S,
                readings: [None; Quantity::COUNT],
                counters: Counters {
                    live_stored: [0; Quantity::COUNT],
                    retained_dropped: 0,
                    unknown_topic: 0,
                    oversized: 0,
                },
            })),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Inner) -> R) -> R {
        critical_section::with(|cs| f(&mut self.inner.borrow(cs).borrow_mut()))
    }

    /// The rev a session started now must tag its writes with.
    pub fn rev(&self) -> u32 {
        self.with(|i| i.rev)
    }

    /// The revs now, for `commit_report`.
    pub fn revisions(&self) -> Revisions {
        self.with(|i| i.revisions())
    }

    /// The unit of the range for a session started under `session_rev`; `None` once settings were
    /// stored since. In one critical section: the unit is never that of another session.
    pub(super) fn range_unit_under(&self, session_rev: u32) -> Option<RangeUnit> {
        self.with(|i| (i.rev == session_rev).then_some(i.range_unit))
    }

    /// New MQTT or measurement settings were stored: clear every reading, keep the bits of every
    /// source ([`configured_bits`] and [`vehicle_bits`]) and bump both revs, atomically. Returns the
    /// new rev. Called by the applier whatever the task is doing, `yielded` included.
    pub fn settings_changed(&self, configured: u16) -> u32 {
        self.with(|i| i.meter_changed(configured))
    }

    /// New vehicle settings were stored, or read at the start: clear the values of the car, keep
    /// their [`vehicle_bits`] and unit, and bump the rev, atomically. The other readings, their bits
    /// and `meter_rev` stay (`m3-vehicle-data` I8). Returns the new rev. Called like
    /// [`ReadingCells::settings_changed`].
    pub fn vehicle_changed(&self, vehicle: u16, range_unit: RangeUnit) -> u32 {
        self.with(|i| {
            let others = i.configured & !Quantity::VEHICLE_BITS;
            i.configured = others | (vehicle & Quantity::VEHICLE_BITS);
            i.range_unit = range_unit;
            for quantity in Quantity::VEHICLE {
                i.readings[quantity.index()] = None;
            }
            i.rev = i.rev.wrapping_add(1);
            i.rev
        })
    }

    /// The MQTT record was stored, or read at the start: [`ReadingCells::settings_changed`] with the
    /// sources of both records, and the delay of the overrun signal in the same critical section.
    pub fn mqtt_stored(&self, mqtt: &MqttSettings, vehicle: &VehicleSettings) -> u32 {
        let configured = configured_bits(mqtt) | stored_vehicle_bits(vehicle);
        self.with(|i| {
            i.overrun_delay_s = mqtt.measurements.overrun.delay_s;
            i.meter_changed(configured)
        })
    }

    /// The vehicle record was stored, or read at the start: [`ReadingCells::vehicle_changed`].
    pub fn vehicle_stored(&self, vehicle: &VehicleSettings) -> u32 {
        self.vehicle_changed(stored_vehicle_bits(vehicle), vehicle.range_unit)
    }

    /// Every reading and the revs they were received under, in one critical section: a settings
    /// change cannot fall between the two (S4).
    pub fn snapshot(&self) -> Snapshot {
        self.with(|i| Snapshot {
            rev: i.rev,
            meter_rev: i.meter_rev,
            configured: i.configured,
            range_unit: i.range_unit,
            overrun_delay_s: i.overrun_delay_s,
            readings: i.readings,
        })
    }

    /// Counts one inbound packet above the announced maximum, in the same critical section
    /// as the other counters.
    pub fn count_oversized(&self) {
        self.count(|c| c.oversized = c.oversized.wrapping_add(1));
    }

    /// Counts one retained message that was dropped.
    pub(super) fn count_retained_dropped(&self) {
        self.count(|c| c.retained_dropped = c.retained_dropped.wrapping_add(1));
    }

    pub fn counters(&self) -> Counters {
        self.with(|i| i.counters)
    }

    /// Stores `reading` unless `session_rev` is no longer current. The receive time never goes
    /// below the previous reading's, whichever the kinds (I5). Only a live reading bumps
    /// `live_stored` (S2).
    fn store(&self, session_rev: u32, quantity: Quantity, mut reading: RawReading) -> bool {
        self.with(|i| {
            if i.rev != session_rev {
                return false;
            }
            let slot = &mut i.readings[quantity.index()];
            if let Some(previous) = slot {
                reading = reading.with_time_floor(time_of(previous));
            }
            let live = matches!(reading.received(), Received::Live { .. });
            *slot = Some(reading);
            if live {
                let count = &mut i.counters.live_stored[quantity.index()];
                *count = count.wrapping_add(1);
            }
            true
        })
    }

    /// Stores a whole HTTP report in one critical section, `None` for a `null`; false, with nothing
    /// stored, once settings of its `group` were stored since `admitted`. Every value gets the same
    /// receive time, which never goes below that of a reading it replaces (I5). [`Counters`] are of
    /// MQTT alone. Called once, by [`crate::input_report::accept`] (`tests/mqtt_never_acts.rs`).
    pub(crate) fn commit_report(
        &self,
        _token: &InputAuthorized<'_>,
        group: InputGroup,
        admitted: Revisions,
        values: &[(Quantity, Option<i32>)],
        now_ms: u64,
    ) -> bool {
        self.with(|i| {
            if !admitted.same_for(group, i.revisions()) {
                return false;
            }
            let replaced = |(quantity, _): &(Quantity, _)| i.readings[quantity.index()];
            let times = values.iter().filter_map(replaced).map(|r| time_of(&r));
            let at_ms = times.fold(now_ms, u64::max);
            for (quantity, value) in values {
                let value = value.ok_or(PayloadError::Unavailable);
                i.readings[quantity.index()] = Some(RawReading::live(value, at_ms));
            }
            true
        })
    }

    fn count(&self, bump: impl FnOnce(&mut Counters)) {
        self.with(|i| bump(&mut i.counters));
    }
}

/// One bit per measurement (`1 << Quantity::index`) that has a source under `settings`: HTTP, or a
/// topic, which counts only while MQTT is enabled. 0 for an unconfigured or unreadable record.
///
/// One topic counts with MQTT disabled too: that of the battery power beside a grid power over HTTP.
/// Solar charging with battery first works without a battery that has no source, and would take for
/// sun what the battery gives. Waited for, it charges nothing.
pub fn configured_bits(settings: &MqttSettings) -> u16 {
    // `topics()` is in `Quantity` order: the same pairing as the subscribe list.
    let topics = settings.topics().into_iter().map(|(_, topic)| topic);
    let signal = settings.measurements.overrun.topic.as_str();
    let topics = bits_of(
        topics
            .zip(Quantity::ALL)
            .chain([(signal, Quantity::GridOverrun)]),
    );
    let http = meter_http_bits(&settings.measurements);
    let grid_over_http = http & (1 << Quantity::GridPower.index()) != 0;
    let counted = if settings.enabled {
        topics
    } else if grid_over_http {
        topics & (1 << Quantity::BatteryPower.index())
    } else {
        0
    };
    counted | http
}

/// The measurements that come over HTTP, one bit per [`Quantity::index`]: the mask of the record,
/// and the overrun signal, which has a field of its own.
pub(crate) fn meter_http_bits(m: &MqttMeasurements) -> u16 {
    let signal = u16::from(m.overrun.http) << Quantity::GridOverrun.index();
    http_bits(m.http_inputs, Quantity::GridPower) | signal
}

/// The `http_inputs` of a record, one bit per [`Quantity::index`]. `first`: the quantity of its bit 0.
pub(crate) fn http_bits(http_inputs: u8, first: Quantity) -> u16 {
    u16::from(http_inputs) << first.index()
}

/// One bit per vehicle topic that is set, in [`Quantity::VEHICLE`] order, whether MQTT is enabled
/// or not: the state shows a value that never arrives as not available, not as absent.
pub fn vehicle_bits(topics: [&str; Quantity::VEHICLE.len()]) -> u16 {
    bits_of(topics.into_iter().zip(Quantity::VEHICLE))
}

/// One bit per value of the car that has a source, MQTT or HTTP.
fn stored_vehicle_bits(vehicle: &VehicleSettings) -> u16 {
    vehicle_bits(vehicle.topics().map(|(_, topic)| topic))
        | http_bits(vehicle.http_inputs, Quantity::VehicleSoc)
}

fn bits_of<'a>(topics: impl Iterator<Item = (&'a str, Quantity)>) -> u16 {
    topics
        .filter(|(topic, _)| !topic.is_empty())
        .fold(0, |bits, (_, quantity)| bits | 1 << quantity.index())
}

/// Handles one received PUBLISH of the session `rx`. `topics` is the configured list; topics are
/// matched exactly (wildcards are refused at validation, I4). A topic that matches none is
/// counted as `unknown_topic` even when retained. `now_ms` is the monotonic time at which the
/// PUBLISH was decoded.
pub fn dispatch(
    cells: &ReadingCells,
    rx: &mut SessionRx,
    topics: &[(&str, Quantity)],
    topic: &str,
    payload: &[u8],
    retain: bool,
    now_ms: u64,
) -> Dispatched {
    let Some(&(_, quantity)) = topics.iter().find(|(t, _)| *t == topic) else {
        cells.count(|c| c.unknown_topic = c.unknown_topic.wrapping_add(1));
        return Dispatched::UnknownTopic;
    };
    let seen = &mut rx.live_seen[quantity.index()];
    // Kept whatever the option: a dynamic limit can only lower (I1 amended), and a value of the car
    // is shown without an age. An old "on" or "off" of the overrun signal would act, or end it.
    let signal = quantity == Quantity::GridOverrun;
    let allowed = !signal
        && (rx.use_retained
            || quantity == Quantity::GridPowerLimit
            || Quantity::VEHICLE.contains(&quantity));
    if retain && (!allowed || *seen) {
        cells.count_retained_dropped();
        return Dispatched::RetainedDropped;
    }
    let value = if signal {
        parse_on_off(payload)
    } else {
        parse_raw(payload)
    };
    let reading = if retain {
        RawReading::retained(value, now_ms)
    } else {
        RawReading::live(value, now_ms)
    };
    if !cells.store(rx.rev, quantity, reading) {
        return Dispatched::StaleSession;
    }
    *seen |= !retain;
    Dispatched::Stored(quantity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_token::{authorize, ShownToken};
    use crate::mqtt::reconnect::Reconnect;
    use config::{encode, ConfigManager, Credentials, InputVerifier, Pages, PinRecord, Record};
    use proptest::prelude::*;
    use sha2::{Digest, Sha256};
    use std::format;

    const TOPICS: [(&str, Quantity); 4] = [
        ("meter/power", Quantity::GridPower),
        ("meter/l1", Quantity::GridCurrentL1),
        ("meter/volts", Quantity::GridVoltage),
        ("meter/limit", Quantity::GridPowerLimit),
    ];

    const LIMIT: [(&str, Quantity); 1] = [("meter/limit", Quantity::GridPowerLimit)];

    /// A session started now with the option `on`.
    fn session(cells: &ReadingCells, on: bool) -> SessionRx {
        SessionRx::new(cells.rev(), on)
    }

    fn send(
        cells: &ReadingCells,
        rx: &mut SessionRx,
        topic: &str,
        payload: &str,
        retain: bool,
        at: u64,
    ) -> Dispatched {
        dispatch(cells, rx, &TOPICS, topic, payload.as_bytes(), retain, at)
    }

    fn reading(cells: &ReadingCells, q: Quantity) -> Option<RawReading> {
        cells.snapshot().readings[q.index()]
    }

    fn at_of(r: &RawReading) -> u64 {
        time_of(r)
    }

    fn store_one(quantity: Quantity, payload: &str) -> Option<RawReading> {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        let topics = [("meter/solar", quantity)];
        let p = payload.as_bytes();
        dispatch(&cells, &mut rx, &topics, "meter/solar", p, false, 10);
        reading(&cells, quantity)
    }

    /// `accept` compares the revisions first: this is the check in the critical section of the commit.
    #[test]
    fn a_report_is_not_stored_once_settings_it_depends_on_changed() {
        let token = [0x11; 32];
        let records = [
            Record::Credentials(Credentials {
                installer_pin: PinRecord {
                    alg: 1,
                    salt: [0; 16],
                    iterations: 10_000,
                    hash: [0; 32],
                },
                open_pages: Pages::DEFAULT,
            }),
            Record::InputToken(InputVerifier {
                digest: Sha256::digest(token).into(),
            }),
        ]
        .map(|record| (record.key(), encode(&record).unwrap()));
        let stored = records.each_ref().map(|(key, bytes)| (*key, &bytes[..]));
        let config = ConfigManager::load(&stored, [1, 2, 3]);
        let header = format!("Bearer {}", "11".repeat(32));
        let shown = ShownToken::new(Some(header.as_bytes()));
        let witness = authorize(&config, &shown).unwrap();
        let power = [(Quantity::GridPower, Some(1_000))];
        let soc = [(Quantity::VehicleSoc, Some(62_000))];

        let cells = ReadingCells::new();
        let admitted = cells.revisions();
        cells.vehicle_changed(Quantity::VEHICLE_BITS, RangeUnit::Km);
        let before = cells.snapshot();
        assert!(!cells.commit_report(&witness, InputGroup::Vehicle, admitted, &soc, 5));
        assert_eq!(cells.snapshot(), before);
        assert!(cells.commit_report(&witness, InputGroup::Measurements, admitted, &power, 5));

        cells.settings_changed(Quantity::VEHICLE_BITS);
        let before = cells.snapshot();
        assert!(!cells.commit_report(&witness, InputGroup::Measurements, admitted, &power, 6));
        assert_eq!(cells.snapshot(), before);
    }

    #[test]
    fn scenario_battery_power() {
        assert_eq!(
            store_one(Quantity::BatteryPower, "-800"),
            Some(RawReading::live(Ok(-800_000), 10))
        );
    }

    #[test]
    fn scenario_solar_power_for_the_car() {
        assert_eq!(
            store_one(Quantity::SolarPower, "3120.5"),
            Some(RawReading::live(Ok(3_120_500), 10))
        );
    }

    #[test]
    fn scenario_retained_value_at_subscription() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        let out = send(&cells, &mut rx, "meter/power", "5000", true, 10);
        assert_eq!(out, Dispatched::RetainedDropped);
        assert_eq!(reading(&cells, Quantity::GridPower), None);
        assert_eq!(cells.counters().retained_dropped, 1);
    }

    #[test]
    fn scenario_live_value_after_a_retained_one() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        send(&cells, &mut rx, "meter/power", "5000", true, 10);
        let out = send(&cells, &mut rx, "meter/power", "4200", false, 20);
        assert_eq!(out, Dispatched::Stored(Quantity::GridPower));
        assert_eq!(
            reading(&cells, Quantity::GridPower),
            Some(RawReading::live(Ok(4_200_000), 20))
        );
    }

    #[test]
    fn scenario_retained_value_allowed() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        let out = send(&cells, &mut rx, "meter/power", "5000", true, 10);
        assert_eq!(out, Dispatched::Stored(Quantity::GridPower));
        let r = reading(&cells, Quantity::GridPower).unwrap();
        assert_eq!(r.value_milli(), Ok(5_000_000));
        assert_eq!(r.received(), Received::Retained { at_ms: 10 });
        let c = cells.counters();
        assert_eq!(c.retained_dropped, 0);
        assert_eq!(c.live_stored, [0; Quantity::COUNT], "S2");
    }

    #[test]
    fn a_retained_unparseable_payload_is_stored_as_the_error_marked_retained() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        send(&cells, &mut rx, "meter/l1", "unavailable", true, 10);
        let r = reading(&cells, Quantity::GridCurrentL1).unwrap();
        assert_eq!(r.value_milli(), Err(PayloadError::NotANumber));
        assert_eq!(r.received(), Received::Retained { at_ms: 10 });
    }

    #[test]
    fn scenario_live_value_clears_the_mark() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        send(&cells, &mut rx, "meter/power", "5000", true, 10);
        send(&cells, &mut rx, "meter/power", "4200", false, 20);
        let r = reading(&cells, Quantity::GridPower).unwrap();
        assert_eq!(r.received(), Received::Live { at_ms: 20 });
        assert_eq!(cells.counters().live_stored[Quantity::GridPower.index()], 1);
    }

    #[test]
    fn scenario_retained_after_a_live_value_in_the_same_session() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        send(&cells, &mut rx, "meter/power", "4200", false, 10);
        let out = send(&cells, &mut rx, "meter/power", "5000", true, 20);
        assert_eq!(out, Dispatched::RetainedDropped);
        assert_eq!(
            reading(&cells, Quantity::GridPower),
            Some(RawReading::live(Ok(4_200_000), 10))
        );
        assert_eq!(cells.counters().retained_dropped, 1);
        // Another quantity of the same session has seen no live message yet.
        let out = send(&cells, &mut rx, "meter/l1", "7", true, 30);
        assert_eq!(out, Dispatched::Stored(Quantity::GridCurrentL1));
    }

    #[test]
    fn scenario_option_turned_on() {
        let cells = ReadingCells::new();
        let mut old = session(&cells, false);
        send(&cells, &mut old, "meter/power", "4200", false, 10);
        // The store clears the cells and bumps the rev.
        cells.settings_changed(0);
        assert_eq!(reading(&cells, Quantity::GridPower), None);
        // The old session's replay is dropped by its rev, marked or not.
        let late = send(&cells, &mut old, "meter/power", "5000", true, 20);
        assert_eq!(
            late,
            Dispatched::RetainedDropped,
            "option off in that session"
        );
        let mut on = session(&cells, true);
        let replay = send(&cells, &mut on, "meter/power", "5000", true, 30);
        assert_eq!(replay, Dispatched::Stored(Quantity::GridPower));
        assert_eq!(
            reading(&cells, Quantity::GridPower).unwrap().received(),
            Received::Retained { at_ms: 30 }
        );
        // An old session with the option on is stale, not stored.
        let mut old_on = SessionRx::new(0, true);
        let late = send(&cells, &mut old_on, "meter/l1", "1", true, 40);
        assert_eq!(late, Dispatched::StaleSession);
        assert_eq!(reading(&cells, Quantity::GridCurrentL1), None);
    }

    #[test]
    fn scenario_replay_after_a_reconnect() {
        let cells = ReadingCells::new();
        let mut first = session(&cells, true);
        send(&cells, &mut first, "meter/power", "4200", false, 10);
        let live_stored = cells.counters().live_stored;
        // No settings change: a new session replays the broker's value over the live one.
        let mut second = session(&cells, true);
        let out = send(&cells, &mut second, "meter/power", "4100", true, 50);
        assert_eq!(out, Dispatched::Stored(Quantity::GridPower));
        let r = reading(&cells, Quantity::GridPower).unwrap();
        assert_eq!(r.received(), Received::Retained { at_ms: 50 });
        assert_eq!(cells.counters().live_stored, live_stored);
    }

    #[test]
    fn scenario_read_across_a_settings_change() {
        // S4 holds by construction: `snapshot()` takes the rev and the readings in one critical
        // section, so a change cannot fall between them; this checks the two move together.
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        send(&cells, &mut rx, "meter/power", "4200", false, 10);
        let before = cells.snapshot();
        assert!(before.readings[Quantity::GridPower.index()].is_some());
        cells.settings_changed(0);
        let after = cells.snapshot();
        assert_ne!(after.rev, before.rev);
        assert!(after.readings.iter().all(Option::is_none));
    }

    #[test]
    fn scenario_error_after_a_value() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        send(&cells, &mut rx, "meter/l1", "12", false, 10);
        send(&cells, &mut rx, "meter/l1", "unknown", false, 20);
        let r = reading(&cells, Quantity::GridCurrentL1).unwrap();
        assert_eq!(r.value_milli(), Err(PayloadError::NotANumber));
        assert_eq!(r.received(), Received::Live { at_ms: 20 });
    }

    #[test]
    fn scenario_topic_moved() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        send(&cells, &mut rx, "meter/l1", "12", false, 10);
        assert_eq!(
            reading(&cells, Quantity::GridCurrentL1)
                .unwrap()
                .value_milli(),
            Ok(12_000)
        );
        cells.settings_changed(0);
        assert_eq!(reading(&cells, Quantity::GridCurrentL1), None);
    }

    #[test]
    fn scenario_settings_stored_during_an_upload() {
        let cells = ReadingCells::new();
        let mut policy = Reconnect::new();
        let mut old = session(&cells, false);
        policy.connected(0);
        send(&cells, &mut old, "meter/l1", "12", false, 10);
        policy.yield_to_upload();
        // The store runs while the task is yielded: the cell is empty at once.
        cells.settings_changed(0);
        assert_eq!(reading(&cells, Quantity::GridCurrentL1), None);
        // The aborted session's last in-flight message cannot refill it.
        let late = send(&cells, &mut old, "meter/l1", "13", false, 20);
        assert_eq!(late, Dispatched::StaleSession);
        assert_eq!(reading(&cells, Quantity::GridCurrentL1), None);
        // After the resume, a session with the new rev fills it.
        policy.resume(30);
        let mut new = session(&cells, false);
        let live = send(&cells, &mut new, "meter/l1", "14", false, 40);
        assert_eq!(live, Dispatched::Stored(Quantity::GridCurrentL1));
    }

    #[test]
    fn unknown_topic_is_dropped_and_counted() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        assert_eq!(
            send(&cells, &mut rx, "other", "1", false, 1),
            Dispatched::UnknownTopic
        );
        // A prefix or a wildcard-looking name is not a match either, retained or not.
        assert_eq!(
            send(&cells, &mut rx, "meter/#", "1", true, 2),
            Dispatched::UnknownTopic
        );
        assert_eq!(
            send(&cells, &mut rx, "meter/power/", "1", false, 3),
            Dispatched::UnknownTopic
        );
        assert_eq!(cells.counters().unknown_topic, 3);
        assert!(cells.snapshot().readings.iter().all(Option::is_none));
    }

    #[test]
    fn received_time_never_decreases() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, true);
        send(&cells, &mut rx, "meter/power", "1", false, 50);
        send(&cells, &mut rx, "meter/power", "2", false, 40);
        let r = reading(&cells, Quantity::GridPower).unwrap();
        assert_eq!((r.value_milli(), at_of(&r)), (Ok(2_000), 50));
        // Across kinds too: a replay of a later session cannot go back either.
        let mut next = session(&cells, true);
        send(&cells, &mut next, "meter/power", "3", true, 45);
        let r = reading(&cells, Quantity::GridPower).unwrap();
        assert_eq!(r.received(), Received::Retained { at_ms: 50 });
    }

    #[test]
    fn live_stored_counts_per_quantity_survive_a_settings_change() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        send(&cells, &mut rx, "meter/power", "1", false, 1);
        send(&cells, &mut rx, "meter/power", "2", false, 2);
        send(&cells, &mut rx, "meter/l1", "bad", false, 3);
        cells.settings_changed(0);
        let c = cells.counters();
        assert_eq!(c.live_stored[Quantity::GridPower.index()], 2);
        assert_eq!(c.live_stored[Quantity::GridCurrentL1.index()], 1);
    }

    #[derive(Clone, Debug)]
    enum Op {
        /// A session starts and takes the current rev and option (when the policy allows an
        /// attempt).
        StartSession,
        /// A message is decoded now by a session started `back` sessions ago.
        Prepare {
            back: usize,
            topic: usize,
            retain: bool,
        },
        /// One prepared message reaches the cells (possibly long after it was decoded).
        Deliver {
            which: usize,
        },
        /// A store with the option on or off.
        SettingsChanged {
            use_retained: bool,
        },
        Yield,
        Resume,
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            2 => Just(Op::StartSession),
            4 => (0usize..4, 0usize..4, any::<bool>())
                .prop_map(|(back, topic, retain)| Op::Prepare { back, topic, retain }),
            4 => (0usize..8).prop_map(|which| Op::Deliver { which }),
            2 => any::<bool>().prop_map(|use_retained| Op::SettingsChanged { use_retained }),
            1 => Just(Op::Yield),
            1 => Just(Op::Resume),
        ]
    }

    /// A message waiting to be delivered: its session, topic, flag, id (its payload) and time.
    struct Pending {
        session: usize,
        topic: usize,
        retain: bool,
        id: u32,
        at: u64,
    }

    proptest! {
        /// I3 with F3, and I1, I5, I12, I13 and S2 with the retained messages and the option:
        /// whatever the order of messages, settings changes, yields and resumes,
        /// - no reading received before the last change is ever reported, and every snapshot's
        ///   readings were received under its rev;
        /// - a stored reading's kind equals the flag of the message that stored it;
        /// - with the option off, no retained message changes a cell, except the dynamic power
        ///   limit's;
        /// - no retained message changes a cell after a live one of the same session;
        /// - a retained store never changes `live_stored`;
        /// - the receive time of a quantity never decreases.
        #[test]
        fn no_reading_older_than_the_last_settings_change(ops in proptest::collection::vec(op(), 1..80)) {
            let cells = ReadingCells::new();
            let mut policy = Reconnect::new();
            let mut option = false;
            let mut sessions = std::vec![SessionRx::new(cells.rev(), option)];
            // Per session and quantity: a live message of that session stored it.
            let mut live_stored_by = std::vec![[false; Quantity::COUNT]];
            // Per message id: its retain flag and the rev of its session.
            let mut meta: std::vec::Vec<(bool, u32)> = std::vec![];
            let mut pending: std::vec::Vec<Pending> = std::vec![];
            let mut now = 1u64;
            let mut last_change = 0u64;
            let mut last_time = [0u64; Quantity::COUNT];
            for op in ops {
                now += 1;
                match op {
                    Op::StartSession => {
                        if policy.may_attempt(now) {
                            sessions.push(SessionRx::new(cells.rev(), option));
                            live_stored_by.push([false; Quantity::COUNT]);
                        } else {
                            prop_assert!(policy.is_yielded() || policy.next_attempt_at().is_some());
                        }
                    }
                    Op::Prepare { back, topic, retain } => {
                        let session = sessions.len().saturating_sub(1 + back);
                        let id = meta.len() as u32;
                        meta.push((retain, sessions[session].rev));
                        pending.push(Pending { session, topic: topic % TOPICS.len(), retain, id, at: now });
                    }
                    Op::Deliver { which } => {
                        if !pending.is_empty() {
                            let m = pending.remove(which % pending.len());
                            let (name, q) = TOPICS[m.topic];
                            let before = cells.snapshot();
                            let counters = cells.counters();
                            let payload = std::format!("{}", m.id);
                            let out = dispatch(
                                &cells,
                                &mut sessions[m.session],
                                &TOPICS,
                                name,
                                payload.as_bytes(),
                                m.retain,
                                m.at,
                            );
                            let after = cells.snapshot();
                            let c2 = cells.counters();
                            let stored = matches!(out, Dispatched::Stored(_));
                            // The converse of I1 and I13: a message of the current rev that no rule
                            // drops is stored (a live one always, a retained one with the option on
                            // or for the dynamic limit, and no live one of its session before it).
                            let session = &sessions[m.session];
                            let accepts_retained = session.use_retained || q == Quantity::GridPowerLimit;
                            if session.rev == before.rev
                                && (!m.retain || (accepts_retained && !live_stored_by[m.session][q.index()]))
                            {
                                prop_assert!(stored, "a message no rule drops was not stored: {out:?}");
                            }
                            if m.retain {
                                prop_assert_eq!(c2.live_stored, counters.live_stored, "S2");
                                if !accepts_retained || live_stored_by[m.session][q.index()] {
                                    prop_assert_eq!(after, before, "I1 and I13: a retained message changed a cell");
                                    prop_assert!(!stored);
                                }
                            }
                            if stored {
                                live_stored_by[m.session][q.index()] |= !m.retain;
                                let r = after.readings[q.index()].expect("stored");
                                prop_assert_eq!(r.value_milli(), Ok(m.id as i32 * 1000));
                                let retained = matches!(r.received(), Received::Retained { .. });
                                prop_assert_eq!(retained, m.retain, "I12");
                            }
                        }
                    }
                    Op::SettingsChanged { use_retained } => {
                        cells.settings_changed(0);
                        option = use_retained;
                        policy.settings_changed(now);
                        last_change = now;
                        last_time = [0; Quantity::COUNT];
                    }
                    Op::Yield => policy.yield_to_upload(),
                    Op::Resume => {
                        let (yielded, before) = (policy.is_yielded(), policy.next_attempt_at());
                        policy.resume(now);
                        if !yielded {
                            prop_assert_eq!(policy.next_attempt_at(), before);
                        }
                    }
                }
                if policy.is_yielded() {
                    prop_assert_eq!(policy.next_attempt_at(), None);
                }
                let snap = cells.snapshot();
                for q in Quantity::ALL {
                    if let Some(r) = snap.readings[q.index()] {
                        let at = at_of(&r);
                        prop_assert!(at > last_change, "{q:?} {r:?} <= {last_change}");
                        prop_assert!(at >= last_time[q.index()], "I5 {q:?}");
                        last_time[q.index()] = at;
                        let id = r.value_milli().expect("ids are numbers") / 1000;
                        prop_assert_eq!(meta[id as usize].1, snap.rev, "received under another rev");
                    }
                }
            }
        }
    }

    #[test]
    fn scenario_dynamic_power_limit() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        let out = dispatch(&cells, &mut rx, &LIMIT, "meter/limit", b"6000", false, 10);
        assert_eq!(out, Dispatched::Stored(Quantity::GridPowerLimit));
        assert_eq!(
            reading(&cells, Quantity::GridPowerLimit),
            Some(RawReading::live(Ok(6_000_000), 10))
        );
    }

    #[test]
    fn scenario_retained_dynamic_power_limit_with_the_option_off() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        let out = dispatch(&cells, &mut rx, &LIMIT, "meter/limit", b"4000", true, 10);
        assert_eq!(out, Dispatched::Stored(Quantity::GridPowerLimit));
        assert_eq!(
            reading(&cells, Quantity::GridPowerLimit),
            Some(RawReading::retained(Ok(4_000_000), 10))
        );
        assert_eq!(cells.counters().retained_dropped, 0);

        // I13 still applies: after a live value of the session, a replay is dropped.
        dispatch(&cells, &mut rx, &LIMIT, "meter/limit", b"3000", false, 20);
        let replay = dispatch(&cells, &mut rx, &LIMIT, "meter/limit", b"9000", true, 30);
        assert_eq!(replay, Dispatched::RetainedDropped);
        assert_eq!(
            reading(&cells, Quantity::GridPowerLimit),
            Some(RawReading::live(Ok(3_000_000), 20))
        );
    }

    /// MQTT on, with a power, an L3 and a dynamic power limit topic.
    fn mqtt_settings() -> MqttSettings {
        let mut s = MqttSettings::fail_safe([1, 2, 3]);
        s.enabled = true;
        s.measurements
            .grid_power_topic
            .push_str("meter/power")
            .unwrap();
        s.measurements
            .grid_current_l3_topic
            .push_str("meter/l3")
            .unwrap();
        s.measurements
            .grid_power_limit_topic
            .push_str("meter/limit")
            .unwrap();
        s
    }

    #[test]
    fn the_configured_bits_follow_the_topics_and_are_0_while_disabled() {
        let mut settings = mqtt_settings();
        let limit = 1 << Quantity::GridPowerLimit.index();
        let others = 1 << Quantity::GridPower.index() | 1 << Quantity::GridCurrentL3.index();
        assert_eq!(configured_bits(&settings), others | limit);
        settings.measurements.grid_power_limit_topic.clear();
        assert_eq!(configured_bits(&settings), others);
        settings.enabled = false;
        assert_eq!(configured_bits(&settings), 0);

        // The battery power beside a grid power over HTTP, and no other topic.
        let battery = 1 << Quantity::BatteryPower.index();
        let m = &mut settings.measurements;
        m.battery_power_topic.push_str("meter/battery").unwrap();
        m.solar_power_topic.push_str("meter/solar").unwrap();
        assert_eq!(configured_bits(&settings), 0);
        settings.measurements.http_inputs = 1 << Quantity::SolarPower.index();
        let solar = 1 << Quantity::SolarPower.index();
        assert_eq!(configured_bits(&settings), solar);
        settings.measurements.grid_power_topic.clear();
        settings.measurements.http_inputs = 1 << Quantity::GridPower.index();
        let grid = 1 << Quantity::GridPower.index();
        assert_eq!(configured_bits(&settings), grid | battery);
    }

    const EVERY_TOPIC: [(&str, Quantity); 6] = [
        ("meter/power", Quantity::GridPower),
        ("meter/limit", Quantity::GridPowerLimit),
        ("car/soc", Quantity::VehicleSoc),
        ("car/range", Quantity::VehicleRange),
        ("car/left", Quantity::VehicleChargeTimeLeft),
        ("car/limit", Quantity::VehicleChargeLimit),
    ];

    fn send_any(cells: &ReadingCells, rx: &mut SessionRx, topic: &str, at: u64) -> Dispatched {
        dispatch(cells, rx, &EVERY_TOPIC, topic, b"62", false, at)
    }

    /// Every topic of [`EVERY_TOPIC`] set and read, the range in km.
    fn all_read() -> (ReadingCells, SessionRx) {
        let cells = ReadingCells::new();
        let meter = 1 << Quantity::GridPower.index() | 1 << Quantity::GridPowerLimit.index();
        cells.settings_changed(meter | Quantity::VEHICLE_BITS);
        let mut rx = session(&cells, false);
        for (topic, quantity) in EVERY_TOPIC {
            let out = send_any(&cells, &mut rx, topic, 10);
            assert_eq!(out, Dispatched::Stored(quantity));
        }
        (cells, rx)
    }

    /// `m3-vehicle-data` I8 at the hand-off: "Stored during a charge with load shedding".
    #[test]
    fn a_vehicle_store_clears_the_car_and_leaves_the_meter() {
        let (cells, _) = all_read();
        let before = cells.snapshot();
        let range_only = 1 << Quantity::VehicleRange.index();
        // Bits of the measurements given by mistake change nothing.
        let stray = 1 << Quantity::SolarPower.index();
        let rev = cells.vehicle_changed(range_only | stray, RangeUnit::Mi);
        let after = cells.snapshot();
        assert_eq!((rev, after.rev), (before.rev.wrapping_add(1), rev));
        assert_eq!(after.meter_rev, before.meter_rev);
        assert_eq!(after.range_unit, RangeUnit::Mi);
        let meter = before.configured & !Quantity::VEHICLE_BITS;
        assert_eq!(after.configured, meter | range_only);
        for quantity in Quantity::ALL {
            let i = quantity.index();
            if Quantity::VEHICLE.contains(&quantity) {
                assert!(before.readings[i].is_some() && after.readings[i].is_none());
            } else {
                assert_eq!(after.readings[i], before.readings[i], "{quantity:?}");
            }
        }
    }

    #[test]
    fn a_measurement_store_clears_all_and_keeps_the_range_unit() {
        let (cells, _) = all_read();
        cells.vehicle_changed(Quantity::VEHICLE_BITS, RangeUnit::Mi);
        let before = cells.snapshot();
        cells.settings_changed(0);
        let after = cells.snapshot();
        assert_ne!(after.rev, before.rev);
        assert_ne!(after.meter_rev, before.meter_rev);
        assert_eq!((after.configured, after.range_unit), (0, RangeUnit::Mi));
        assert!(after.readings.iter().all(Option::is_none));
    }

    #[test]
    fn the_vehicle_bits_follow_their_topics() {
        let soc_and_limit =
            1 << Quantity::VehicleSoc.index() | 1 << Quantity::VehicleChargeLimit.index();
        let topics = ["car/soc", "", "", "car/limit"];
        assert_eq!(vehicle_bits(topics), soc_and_limit);
        assert_eq!(vehicle_bits([""; 4]), 0);
        assert_eq!(vehicle_bits(["a", "b", "c", "d"]), Quantity::VEHICLE_BITS);
    }

    /// What the firmware calls at the start and after each store: a store of one record keeps the
    /// bits of the other.
    #[test]
    fn a_store_of_one_record_keeps_the_topics_of_the_other() {
        let vehicle = config::validate_vehicle(&config::VehicleInput {
            soc_topic: "car/soc",
            range_topic: "car/range",
            range_unit: "mi",
            charge_time_left_topic: "",
            charge_limit_topic: "",
        })
        .unwrap();
        let of_the_car = 1 << Quantity::VehicleSoc.index() | 1 << Quantity::VehicleRange.index();
        let mqtt = mqtt_settings();
        let meter = configured_bits(&mqtt);
        assert_ne!(meter, 0);

        let cells = ReadingCells::new();
        cells.mqtt_stored(&mqtt, &vehicle);
        cells.vehicle_stored(&vehicle);
        let s = cells.snapshot();
        assert_eq!(
            (s.configured, s.range_unit),
            (meter | of_the_car, RangeUnit::Mi)
        );

        cells.mqtt_stored(&mqtt, &vehicle);
        assert_eq!(cells.snapshot().configured, meter | of_the_car);
        cells.vehicle_stored(&VehicleSettings::default());
        assert_eq!(cells.snapshot().configured, meter);
    }

    fn send_soc(
        cells: &ReadingCells,
        rx: &mut SessionRx,
        payload: &str,
        retain: bool,
        at: u64,
    ) -> Dispatched {
        let topic = "car/soc";
        dispatch(
            cells,
            rx,
            &EVERY_TOPIC,
            topic,
            payload.as_bytes(),
            retain,
            at,
        )
    }

    /// `mqtt` "Retained vehicle value with the option off", `vehicle-data` "Value kept by the
    /// broker".
    #[test]
    fn scenario_retained_vehicle_value_with_the_option_off() {
        for (topic, quantity) in &EVERY_TOPIC[2..] {
            let cells = ReadingCells::new();
            let mut rx = session(&cells, false);
            let out = dispatch(&cells, &mut rx, &EVERY_TOPIC, topic, b"62", true, 10);
            assert_eq!(out, Dispatched::Stored(*quantity));
            let kept = Some(RawReading::retained(Ok(62_000), 10));
            assert_eq!(reading(&cells, *quantity), kept, "{topic}");
            assert_eq!(cells.counters().retained_dropped, 0);
            assert_eq!(cells.counters().live_stored, [0; Quantity::COUNT], "S2");
        }
    }

    /// `vehicle-data` "Retained after live": the replay is dropped and counted.
    #[test]
    fn scenario_retained_after_live_on_a_vehicle_topic() {
        let cells = ReadingCells::new();
        let mut rx = session(&cells, false);
        send_soc(&cells, &mut rx, "62", false, 10);
        let out = send_soc(&cells, &mut rx, "50", true, 20);
        assert_eq!(out, Dispatched::RetainedDropped);
        assert_eq!(
            reading(&cells, Quantity::VehicleSoc),
            Some(RawReading::live(Ok(62_000), 10))
        );
        assert_eq!(cells.counters().retained_dropped, 1);
    }

    /// The payloads of the user guides (task 5.4).
    #[test]
    fn the_vehicle_payloads_of_the_guides_are_read() {
        for (quantity, payload, milli) in [
            (Quantity::VehicleSoc, "62", 62_000),
            (Quantity::VehicleRange, "312.5", 312_500),
            (Quantity::VehicleChargeTimeLeft, "5400", 5_400_000),
            (Quantity::VehicleChargeLimit, "90", 90_000),
        ] {
            let read = store_one(quantity, payload);
            assert_eq!(read, Some(RawReading::live(Ok(milli), 10)), "{payload}");
        }
    }

    #[test]
    fn the_range_unit_is_given_to_the_session_of_its_settings_only() {
        let cells = ReadingCells::new();
        let km = cells.rev();
        assert_eq!(cells.range_unit_under(km), Some(RangeUnit::Km));
        let mi = cells.vehicle_changed(Quantity::VEHICLE_BITS, RangeUnit::Mi);
        assert_eq!(cells.range_unit_under(km), None);
        assert_eq!(cells.range_unit_under(mi), Some(RangeUnit::Mi));
    }

    #[test]
    fn the_configured_bits_and_the_rev_change_together() {
        let cells = ReadingCells::new();
        assert_eq!(cells.snapshot().configured, 0);
        for bits in [configured_bits(&mqtt_settings()), 0] {
            let rev = cells.settings_changed(bits);
            let snapshot = cells.snapshot();
            assert_eq!((snapshot.rev, snapshot.configured), (rev, bits));
        }
    }
}
