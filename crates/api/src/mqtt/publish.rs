//! What Nova publishes under `<base>/`, and when (change `m3-mqtt-discovery`, design D2, D3, D5).
//!
//! [`TOPICS`] is the one table of the state topics (`api/mqtt.md` is compared with it). The values
//! of an [`Observation`] are those of the HTTP state document, built by the same function, so the
//! two cannot disagree. The [`Scheduler`] keeps 8 B per topic and no payload: the caller asks
//! [`Scheduler::next_due`], then [`Scheduler::write`] renders the message straight into the
//! transmit buffer and records what was written.
//!
//! A topic is published when its value changed, at most once per [`MIN_INTERVAL_MS`], and again
//! [`REFRESH_MS`] after its last publication (see [`Kind`] for the two exceptions). When several are
//! due, `status` goes first, then the one published longest ago, so that a slow broker delays every
//! topic a little and none for ever (design D5).

use core::fmt::{self, Write};

use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::schedule::{Schedule, Slot};

use crate::state::{
    state_doc, MeasurementDoc, SessionLimitDoc, Snapshot, StateContext, StateDoc, VehicleDoc,
};

/// Least time between two publications of one topic.
pub const MIN_INTERVAL_MS: u64 = 5_000;
/// A topic is published again this long after its last publication, changed or not.
pub const REFRESH_MS: u64 = 60_000;
/// The least time for a setting topic freed by [`Scheduler::free_settings`]: a burst of commands
/// costs one message per topic and second (design D4).
pub const FREED_INTERVAL_MS: u64 = 1_000;
/// A list of codes is at most this long (spec "Payload formats of the state").
const CODES_MAX: usize = 255;
/// A remaining time is published again when its expected end moved by more than this.
const END_TOLERANCE_MS: u32 = 5_000;

/// The options a topic exists with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond {
    Always,
    Solar,
    Shedding,
    Schedule,
    SolarOrShedding,
    /// A badge is required, whatever the reader or the stored settings say.
    Rfid,
    /// This value of the car has a source, MQTT or HTTP.
    VehicleSoc,
    VehicleRange,
    VehicleChargeTimeLeft,
    VehicleChargeLimit,
}

impl Cond {
    pub const ALL: [Cond; 10] = [
        Cond::Always,
        Cond::Solar,
        Cond::Shedding,
        Cond::Schedule,
        Cond::SolarOrShedding,
        Cond::Rfid,
        Cond::VehicleSoc,
        Cond::VehicleRange,
        Cond::VehicleChargeTimeLeft,
        Cond::VehicleChargeLimit,
    ];
}

/// What makes a topic due before its refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Its value changed.
    Plain,
    /// It starts, ends, or its expected end moves by more than 5 s: elapsing is no change.
    Remaining,
    /// The charge starts or stops, or the count goes down (another session or limit): counting up
    /// is only refreshed.
    ChargingTime,
}

/// One row of the topic table.
#[derive(Clone, Copy, Debug)]
pub struct TopicRow {
    pub suffix: &'static str,
    pub kind: Kind,
    /// A command writes it: freed from [`MIN_INTERVAL_MS`] once after an accepted one.
    pub setting: bool,
    pub cond: Cond,
}

macro_rules! topics {
    ($($v:ident: $s:literal, $k:ident, $set:literal, $c:ident;)*) => {
        /// A topic under `<base>/`, in the order of a round: `status` first.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Topic { $($v),* }

        impl Topic {
            pub const ALL: [Topic; [$($s),*].len()] = [$(Topic::$v),*];
        }

        /// The rows, in the order of [`Topic::ALL`].
        pub static TOPICS: [TopicRow; Topic::ALL.len()] = [$(TopicRow {
            suffix: flash!($s),
            kind: Kind::$k,
            setting: $set,
            cond: Cond::$c,
        }),*];
    };
}

topics! {
    Status: "status", Plain, false, Always;
    PauseReason: "pause_reason", Plain, false, Always;
    ChargeEnabled: "charge_enabled", Plain, true, Always;
    ResumeIn: "resume_in_s", Remaining, false, Always;
    VehicleConnected: "vehicle_connected", Plain, false, Always;
    ClosedGates: "closed_gates", Plain, false, Always;
    FaultCode: "fault_code", Plain, false, Always;
    Link: "link", Plain, false, Always;
    Warnings: "warnings", Plain, false, Always;
    CurrentMa: "current_ma", Plain, false, Always;
    PowerW: "power_w", Plain, false, Always;
    VoltageMv: "voltage_mv", Plain, false, Always;
    TemperatureDdegc: "temperature_ddegc", Plain, false, Always;
    SessionWh: "session_wh", Plain, false, Always;
    SessionChargeTimeS: "session_charge_time_s", ChargingTime, false, Always;
    TotalWh: "total_wh", Plain, false, Always;
    WifiRssiDbm: "wifi_rssi_dbm", Plain, false, Always;
    Mode: "mode", Plain, true, Always;
    CurrentLimitMa: "current_limit_ma", Plain, true, Always;
    TemporaryLimitMa: "temporary_limit_ma", Plain, true, Always;
    TemporaryLimitLeftS: "temporary_limit_left_s", Remaining, true, Always;
    PermittedMa: "permitted_ma", Plain, false, Always;
    LimitedBy: "limited_by", Plain, false, Always;
    InstallerMaxMa: "installer_max_ma", Plain, false, Always;
    Boost: "boost", Plain, true, Always;
    BoostLeftS: "boost_left_s", Remaining, true, Always;
    SessionLimitKind: "session_limit_kind", Plain, true, Always;
    SessionLimitWh: "session_limit_wh", Plain, true, Always;
    SessionLimitUsedWh: "session_limit_used_wh", Plain, false, Always;
    SessionLimitS: "session_limit_s", Plain, true, Always;
    SessionLimitUsedS: "session_limit_used_s", ChargingTime, false, Always;
    SessionLimitReached: "session_limit_reached", Plain, false, Always;
    SolarState: "solar_state", Plain, false, Solar;
    SolarReason: "solar_reason", Plain, false, Solar;
    SolarHoldLeftS: "solar_hold_left_s", Remaining, false, Solar;
    SolarCurrentMa: "solar_current_ma", Plain, false, Solar;
    SolarPowerW: "solar_power_w", Plain, false, Solar;
    BatteryPowerW: "battery_power_w", Plain, false, Solar;
    SheddingState: "shedding_state", Plain, false, Shedding;
    SheddingReason: "shedding_reason", Plain, false, Shedding;
    SheddingCurrentMa: "shedding_current_ma", Plain, false, Shedding;
    SheddingPowerLimitW: "shedding_power_limit_w", Plain, false, Shedding;
    GridPowerW: "grid_power_w", Plain, false, SolarOrShedding;
    ScheduleInSlot: "schedule_in_slot", Plain, false, Schedule;
    ScheduleGoalReached: "schedule_goal_reached", Plain, false, Schedule;
    ScheduleGoalWh: "schedule_goal_wh", Plain, false, Schedule;
    ScheduleNextChangeS: "schedule_next_change_s", Remaining, false, Schedule;
    ScheduleSlots: "schedule_slots", Plain, false, Schedule;
    Rfid: "rfid", Plain, false, Rfid;
    RemoteStart: "remote_start", Plain, false, Rfid;
    VehicleSocPct: "vehicle_soc_pct", Plain, false, VehicleSoc;
    VehicleRange: "vehicle_range", Plain, false, VehicleRange;
    VehicleChargeTimeLeftS: "vehicle_charge_time_left_s", Remaining, false, VehicleChargeTimeLeft;
    VehicleChargeLimitPct: "vehicle_charge_limit_pct", Plain, false, VehicleChargeLimit;
    SessionLimitSocPct: "session_limit_soc_pct", Plain, true, VehicleSoc;
    SessionLimitRange: "session_limit_range", Plain, true, VehicleRange;
}

const COUNT: usize = Topic::ALL.len();
/// The scheduler keeps one bit per topic in a `u64`.
const _: () = assert!(COUNT <= 64);

impl Topic {
    /// The name after `<base>/`.
    pub fn suffix(self) -> &'static str {
        TOPICS[self as usize].suffix
    }

    /// Only `status` is retained: a stale number must never sit on the broker.
    pub fn retained(self) -> bool {
        self == Topic::Status
    }

    fn bit(self) -> u64 {
        1 << self as u32
    }
}

/// The values of one publication step.
pub struct Observation {
    doc: StateDoc,
    /// As [`crate::state::VehicleView::sources`].
    vehicle_sources: u16,
    /// Of `vehicle_range` and `session_limit_range`.
    range_unit: RangeUnit,
    schedule: Schedule,
    unix_s: Option<u64>,
    rssi_dbm: Option<i8>,
    /// INV7: `current_limit_ma` waits while it is above this, the installer maximum last
    /// announced to Home Assistant in the session (0 before the first announcement). `None`,
    /// the value of [`observe`], holds nothing.
    pub current_limit_max_ma: Option<u32>,
}

/// The observation of what core 1 published, read at `now_ms` by the rules of the state document.
/// `schedule` is the stored document (its slots and goal), `unix_s` the clock of the temporary
/// limit's end, `rssi_dbm` the station's signal of `GET /api/v1/info`.
pub fn observe(
    snapshot: &Snapshot,
    now_ms: u64,
    ctx: &StateContext,
    schedule: &Schedule,
    unix_s: Option<u64>,
    rssi_dbm: Option<i8>,
) -> Observation {
    Observation {
        doc: state_doc(snapshot, now_ms, ctx),
        vehicle_sources: ctx.vehicle.sources,
        range_unit: ctx.vehicle.status.range_unit,
        schedule: *schedule,
        unix_s,
        rssi_dbm,
        current_limit_max_ma: None,
    }
}

impl Observation {
    /// The installer maximum of the state document; 0 before commissioning.
    pub(super) fn installer_max_ma(&self) -> u32 {
        self.doc.limits.installer_max_ma
    }

    /// The code of the mode in force.
    pub(super) fn mode(&self) -> &'static str {
        self.doc.mode
    }

    pub(super) fn range_unit(&self) -> RangeUnit {
        self.range_unit
    }

    pub(super) fn applies(&self, cond: Cond) -> bool {
        let vehicle = |quantity: Quantity| self.vehicle_sources & (1 << quantity.index()) != 0;
        let solar = self.doc.solar.enabled;
        let shedding = self.doc.shedding.state != "off";
        match cond {
            Cond::Always => true,
            Cond::Solar => solar,
            Cond::Shedding => shedding,
            Cond::Schedule => self.doc.schedule.enabled,
            Cond::SolarOrShedding => solar || shedding,
            Cond::Rfid => self.doc.rfid != "off",
            Cond::VehicleSoc => vehicle(Quantity::VehicleSoc),
            Cond::VehicleRange => vehicle(Quantity::VehicleRange),
            Cond::VehicleChargeTimeLeft => vehicle(Quantity::VehicleChargeTimeLeft),
            Cond::VehicleChargeLimit => vehicle(Quantity::VehicleChargeLimit),
        }
    }

    /// `status` is not `unknown`.
    fn known(&self) -> bool {
        self.doc.status.kind != "unknown"
    }

    /// Core 1 stopped publishing: the only case in which the voltage is stale.
    fn snapshot_old(&self) -> bool {
        self.doc.measurements.voltage_mv.stale
    }

    /// A reading that is current enough to be shown.
    fn reading(&self, m: &Option<MeasurementDoc>) -> Option<i64> {
        m.as_ref()
            .filter(|m| !m.stale && self.known())
            .map(|m| m.value)
    }

    /// From the sun's inputs while solar charging is on, else from load shedding's.
    fn grid_power_w(&self) -> Option<i32> {
        self.doc.solar.grid_power_w.or_else(|| {
            let input = self.doc.shedding.inputs.grid_power.as_ref()?;
            let live = input.status == "live" && !self.snapshot_old();
            input.value_milli.filter(|_| live).map(|milli| milli / 1000)
        })
    }

    /// 0 without a limit in range, `None` while one in the other unit is in force.
    fn session_limit_range(&self) -> Option<u32> {
        let Some(limit) = &self.doc.session_limit else {
            return Some(0);
        };
        let (own, other) = match self.range_unit {
            RangeUnit::Km => (limit.target_range_km, limit.target_range_mi),
            RangeUnit::Mi => (limit.target_range_mi, limit.target_range_km),
        };
        other.is_none().then(|| own.unwrap_or(0))
    }

    /// `charge_enabled`: false while only a resume, a permission, a manual start, or leaving mode
    /// Off, lets the car charge. True while Nova waits by itself. The main button of the web page
    /// shows the same.
    fn charge_enabled(&self) -> bool {
        let held = self.doc.status.paused_by == Some("user_pause");
        let reached = self.doc.session_limit.as_ref().is_some_and(|l| l.reached);
        // Off for a missing badge or start, so that the switch can ask for On (`m4-rfid` D3,
        // `m5-manual-start`).
        let gates = &self.doc.closed_gates;
        let needs_request = gates.iter().any(|g| matches!(*g, "rfid" | "manual_start"));
        self.doc.mode != "off" && !held && !reached && !needs_request
    }

    /// The seconds of a remaining time: 0 while nothing runs, `None` when unknown.
    fn remaining_s(&self, topic: Topic) -> Option<u64> {
        let doc = &self.doc;
        match topic {
            Topic::ResumeIn => self
                .known()
                .then(|| doc.resume_in_ms.map_or(0, |ms| ms.div_ceil(1000))),
            Topic::TemporaryLimitLeftS => match &doc.limits.temporary {
                None => Some(0),
                Some(t) => self.unix_s.map(|now| t.until_unix_s.saturating_sub(now)),
            },
            Topic::BoostLeftS => match &doc.boost {
                None => Some(0),
                Some(b) => b.left_s.map(u64::from),
            },
            Topic::SolarHoldLeftS => Some(doc.solar.hold_left_ms.map_or(0, |ms| ms.div_ceil(1000))),
            Topic::ScheduleNextChangeS => {
                let now = doc.schedule.now_minute?;
                let next = doc.schedule.next_minute?;
                Some(u64::from(next.saturating_sub(u32::from(now))) * 60)
            }
            Topic::VehicleChargeTimeLeftS => doc
                .vehicle
                .as_ref()?
                .charge_time_left_s
                .flatten()
                .map(u64::from),
            _ => None,
        }
    }

    /// The seconds of a charging time.
    fn counted_s(&self, topic: Topic) -> u32 {
        if topic == Topic::SessionChargeTimeS {
            return self.doc.energy.session_charge_time_s;
        }
        let limit = self.doc.session_limit.as_ref();
        limit.and_then(|l| l.used_s).unwrap_or(0)
    }

    /// What the scheduler remembers of a remaining time: its expected end, which elapsing does not
    /// move, or one of [`IDLE`] and [`UNKNOWN`].
    fn end_of(&self, topic: Topic, now_ms: u32) -> u32 {
        match self.remaining_s(topic) {
            None => UNKNOWN,
            Some(0) => IDLE,
            Some(left_s) => {
                // The schedule's end is a minute of the week: `now + left` would saw-tooth, as
                // `left` only steps once a minute.
                let end = match (topic, self.doc.schedule.next_minute) {
                    (Topic::ScheduleNextChangeS, Some(next)) => next.wrapping_mul(60_000),
                    _ => now_ms.wrapping_add((left_s as u32).wrapping_mul(1000)),
                };
                // Kept clear of the two sentinels, by at most 2 ms.
                if end >= IDLE {
                    0
                } else {
                    end
                }
            }
        }
    }
}

const IDLE: u32 = u32::MAX - 1;
const UNKNOWN: u32 = u32::MAX;

fn flag(on: bool) -> &'static str {
    if on {
        "ON"
    } else {
        "OFF"
    }
}

fn number<T: fmt::Display>(w: &mut dyn Write, value: Option<T>) -> fmt::Result {
    match value {
        Some(v) => write!(w, "{v}"),
        None => w.write_str("None"),
    }
}

/// Codes separated by commas, `none` without any; codes that do not fit in [`CODES_MAX`] bytes are
/// replaced by a final `more`.
fn codes(w: &mut dyn Write, list: &[&str]) -> fmt::Result {
    const MORE: &str = ",more";
    if list.is_empty() {
        return w.write_str("none");
    }
    let all: usize = list.iter().map(|c| c.len()).sum::<usize>() + list.len() - 1;
    let room = if all <= CODES_MAX {
        CODES_MAX
    } else {
        CODES_MAX - MORE.len()
    };
    let mut len = 0;
    for (i, code) in list.iter().enumerate() {
        let sep = if i == 0 { "" } else { "," };
        len += sep.len() + code.len();
        if len > room {
            return w.write_str(MORE);
        }
        w.write_str(sep)?;
        w.write_str(code)?;
    }
    Ok(())
}

/// `12345 22:00-06:00,67 00:00-00:00` (spec "The schedule slots are published as one line").
fn slots(w: &mut dyn Write, slots: &[Slot]) -> fmt::Result {
    if slots.is_empty() {
        return w.write_str("none");
    }
    for (i, slot) in slots.iter().enumerate() {
        if i > 0 {
            w.write_char(',')?;
        }
        for day in 0..7u8 {
            if slot.days & (1 << day) != 0 {
                w.write_char(char::from(b'1' + day))?;
            }
        }
        let (start, end) = (slot.start_minute, slot.end_minute);
        write!(
            w,
            " {:02}:{:02}-{:02}:{:02}",
            start / 60,
            start % 60,
            end / 60,
            end % 60
        )?;
    }
    Ok(())
}

/// Writes a message straight into the transmit buffer of the client; a message that does not fit
/// is an error.
pub struct SliceWriter<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> SliceWriter<'a> {
    pub fn new(buf: &'a mut [u8]) -> Self {
        SliceWriter { buf, len: 0 }
    }

    /// The bytes written.
    pub fn written(&self) -> usize {
        self.len
    }
}

impl Write for SliceWriter<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len + s.len();
        self.buf
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// `session_limit_kind`. Not a `match`: on the esp32, one that gives a text takes static RAM.
fn limit_kind(limit: Option<&SessionLimitDoc>) -> &'static str {
    let Some(limit) = limit else {
        return "none";
    };
    if limit.target_s.is_some() {
        "time"
    } else if limit.target_wh.is_some() {
        "energy"
    } else if limit.target_soc_pct.is_some() {
        "soc"
    } else {
        "range"
    }
}

/// The payload of `topic`. An error is one of `w`: the buffer is too small.
pub fn write_payload(topic: Topic, o: &Observation, w: &mut dyn Write) -> fmt::Result {
    let doc = &o.doc;
    let limit = doc.session_limit.as_ref();
    let vehicle = doc.vehicle.as_ref();
    match topic {
        Topic::Status => w.write_str(doc.status.kind),
        Topic::PauseReason if !o.known() => w.write_str("None"),
        Topic::PauseReason => w.write_str(doc.status.paused_by.unwrap_or("none")),
        Topic::ChargeEnabled if !o.known() => w.write_str("None"),
        Topic::ChargeEnabled => w.write_str(flag(o.charge_enabled())),
        Topic::ResumeIn
        | Topic::TemporaryLimitLeftS
        | Topic::BoostLeftS
        | Topic::SolarHoldLeftS
        | Topic::ScheduleNextChangeS
        | Topic::VehicleChargeTimeLeftS => number(w, o.remaining_s(topic)),
        Topic::VehicleConnected => w.write_str(
            doc.vehicle_connected
                .filter(|_| o.known())
                .map_or("None", flag),
        ),
        Topic::ClosedGates => codes(w, &doc.closed_gates),
        Topic::FaultCode => number(w, doc.status.fault_state),
        Topic::Link => w.write_str(doc.link),
        Topic::Warnings => codes(w, &doc.warnings),
        Topic::CurrentMa => number(w, o.reading(&doc.measurements.current_ma)),
        Topic::PowerW => number(w, o.reading(&doc.measurements.power_w)),
        Topic::VoltageMv => number(
            w,
            (!o.snapshot_old()).then_some(doc.measurements.voltage_mv.value),
        ),
        Topic::TemperatureDdegc => number(w, o.reading(&doc.measurements.temperature_ddegc)),
        Topic::SessionWh => number(w, Some(doc.energy.session_wh)),
        Topic::SessionChargeTimeS | Topic::SessionLimitUsedS => number(w, Some(o.counted_s(topic))),
        Topic::TotalWh => number(w, Some(doc.energy.total_wh)),
        Topic::WifiRssiDbm => number(w, o.rssi_dbm),
        Topic::Mode => w.write_str(doc.mode),
        Topic::CurrentLimitMa => number(w, Some(doc.limits.permanent_ma)),
        Topic::TemporaryLimitMa => number(
            w,
            Some(doc.limits.temporary.as_ref().map_or(0, |t| t.limit_ma)),
        ),
        Topic::PermittedMa => number(w, Some(doc.limits.permitted_ma)),
        Topic::LimitedBy => w.write_str(doc.limits.binding),
        Topic::InstallerMaxMa => number(w, Some(doc.limits.installer_max_ma)),
        Topic::Boost => w.write_str(flag(doc.boost.is_some())),
        Topic::SessionLimitKind => w.write_str(limit_kind(limit)),
        Topic::SessionLimitWh => number(w, Some(limit.and_then(|l| l.target_wh).unwrap_or(0))),
        Topic::SessionLimitUsedWh => number(w, Some(limit.and_then(|l| l.used_wh).unwrap_or(0))),
        Topic::SessionLimitS => number(w, Some(limit.and_then(|l| l.target_s).unwrap_or(0))),
        Topic::SessionLimitReached => w.write_str(flag(limit.is_some_and(|l| l.reached))),
        Topic::SolarState => w.write_str(doc.solar.state),
        Topic::SolarReason => w.write_str(doc.solar.reason.unwrap_or("none")),
        Topic::SolarCurrentMa => number(w, doc.limits.caps.solar),
        Topic::SolarPowerW => number(w, doc.solar.solar_power_w),
        Topic::BatteryPowerW => number(w, doc.solar.battery_power_w),
        Topic::SheddingState => w.write_str(doc.shedding.state),
        Topic::SheddingReason => w.write_str(doc.shedding.reason.unwrap_or("none")),
        Topic::SheddingCurrentMa => number(w, doc.limits.caps.load_shedding),
        Topic::SheddingPowerLimitW => number(w, doc.shedding.power_limit_w),
        Topic::GridPowerW => number(w, o.grid_power_w()),
        Topic::ScheduleInSlot => w.write_str(doc.schedule.in_slot.map_or("None", flag)),
        Topic::ScheduleGoalReached => w.write_str(flag(doc.schedule.goal_reached)),
        Topic::ScheduleGoalWh => number(w, Some(o.schedule.goal_wh.unwrap_or(0))),
        Topic::ScheduleSlots => slots(w, o.schedule.slots.as_slice()),
        Topic::Rfid => w.write_str(doc.rfid),
        Topic::RemoteStart => w.write_str(flag(doc.remote_start)),
        Topic::VehicleSocPct => number(w, vehicle.and_then(|v| v.soc_pct.flatten())),
        Topic::VehicleRange => number(w, vehicle.and_then(VehicleDoc::range)),
        Topic::VehicleChargeLimitPct => {
            number(w, vehicle.and_then(|v| v.charge_limit_pct.flatten()))
        }
        Topic::SessionLimitSocPct => {
            number(w, Some(limit.and_then(|l| l.target_soc_pct).unwrap_or(0)))
        }
        Topic::SessionLimitRange => number(w, o.session_limit_range()),
    }
}

/// FNV-1a, 32 bits, of what is written: comparing a value takes no payload buffer. A collision
/// only delays a changed value to its refresh.
struct Digest(u32);

impl Write for Digest {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            self.0 = (self.0 ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
        Ok(())
    }
}

/// What is kept of the last publication of one topic.
#[derive(Clone, Copy)]
struct Last {
    /// The digest of the payload, for a remaining time [`Observation::end_of`], for a charging
    /// time its count.
    value: u32,
    /// The wrapping time in ms: every interval compared with it is far below its 49 days. A topic
    /// whose option stayed off for that long waits at most [`REFRESH_MS`].
    at_ms: u32,
}

const _: () = assert!(core::mem::size_of::<Last>() == 8);

/// When each topic is due. One bit per topic in each mask.
pub struct Scheduler {
    last: [Last; COUNT],
    /// Published at least once, so [`Last`] holds something.
    ever: u64,
    /// Published since the last [`Scheduler::reset`] or [`Scheduler::repeat`].
    sent: u64,
    /// Freed by [`Scheduler::free_settings`], until its next publication.
    freed: u64,
    /// The last publication passed a freed topic before older ones: the next one goes by age.
    jumped: bool,
    /// `status` was not published since the last [`Scheduler::reset`]: nothing goes before it.
    starting: bool,
    /// For a charging time: the charge ran at its last publication.
    charging: u64,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

impl Scheduler {
    pub const fn new() -> Self {
        Scheduler {
            last: [Last { value: 0, at_ms: 0 }; COUNT],
            ever: 0,
            sent: 0,
            freed: 0,
            jumped: false,
            starting: true,
            charging: 0,
        }
    }

    /// Starts a new round: every topic is published again as soon as its [`MIN_INTERVAL_MS`]
    /// window has passed, `status` before any other. Call it when a session is established.
    pub fn reset(&mut self) {
        self.sent = 0;
        self.freed = 0;
        self.starting = true;
    }

    /// Every topic is published again as soon as its [`MIN_INTERVAL_MS`] window has passed. The
    /// other rules stay: nothing waits for `status`, and a setting freed by a command stays free.
    /// Call it after the announcements ([`super::announce::Pass::repeat_due`]).
    pub fn repeat(&mut self) {
        self.sent = 0;
    }

    /// An accepted command: the next change of each setting topic waits [`FREED_INTERVAL_MS`]
    /// after its last publication instead of [`MIN_INTERVAL_MS`].
    pub fn free_settings(&mut self) {
        for topic in Topic::ALL {
            if TOPICS[topic as usize].setting {
                self.freed |= topic.bit();
            }
        }
    }

    /// INV7.
    fn held(topic: Topic, o: &Observation) -> bool {
        topic == Topic::CurrentLimitMa
            && o.current_limit_max_ma
                .is_some_and(|max| o.doc.limits.permanent_ma > max)
    }

    fn exists(topic: Topic, o: &Observation) -> bool {
        o.applies(TOPICS[topic as usize].cond) && !Self::held(topic, o)
    }

    fn due(&self, topic: Topic, now_ms: u32, o: &Observation) -> bool {
        if !Self::exists(topic, o) {
            return false;
        }
        let bit = topic.bit();
        if self.ever & bit == 0 {
            return true;
        }
        let last = self.last[topic as usize];
        let elapsed = u64::from(now_ms.wrapping_sub(last.at_ms));
        let least = if self.freed & bit != 0 {
            FREED_INTERVAL_MS
        } else {
            MIN_INTERVAL_MS
        };
        if elapsed < least {
            return false;
        }
        self.sent & bit == 0 || elapsed >= REFRESH_MS || self.changed(topic, now_ms, o)
    }

    /// The value of `topic` is no longer the one last published, by the rule of its [`Kind`].
    fn changed(&self, topic: Topic, now_ms: u32, o: &Observation) -> bool {
        let bit = topic.bit();
        let last = self.last[topic as usize];
        match TOPICS[topic as usize].kind {
            Kind::Plain => digest(topic, o) != last.value,
            Kind::ChargingTime => {
                charging(o) != (self.charging & bit != 0) || o.counted_s(topic) < last.value
            }
            Kind::Remaining => {
                let end = o.end_of(topic, now_ms);
                if end >= IDLE || last.value >= IDLE {
                    end != last.value
                } else {
                    (end.wrapping_sub(last.value) as i32).unsigned_abs() > END_TOLERANCE_MS
                }
            }
        }
    }

    /// The next topic due at `now_ms`. Nothing is recorded: that is [`Scheduler::write`].
    ///
    /// `status` comes first, and nothing before it in a session. Then the topic published longest
    /// ago, one never published before any other. A setting that a command freed and changed passes
    /// before older topics, so that the answer to a command does not wait for a whole turn of the
    /// busy ones, but never twice in a row: an automation that sends commands without end takes one
    /// message in two at most. A freed setting that did not change goes by age: passing too, the
    /// others would delay the changed one by a turn of their own.
    pub fn next_due(&self, now_ms: u64, o: &Observation) -> Option<Topic> {
        let now_ms = now_ms as u32;
        if self.due(Topic::Status, now_ms, o) {
            return Some(Topic::Status);
        }
        if self.starting {
            return None;
        }
        let mut next: Option<((bool, u32), Topic)> = None;
        for topic in Topic::ALL {
            let bit = topic.bit();
            let age = if self.ever & bit == 0 {
                u32::MAX
            } else {
                now_ms.wrapping_sub(self.last[topic as usize].at_ms)
            };
            if !self.due(topic, now_ms, o) {
                continue;
            }
            let passes = self.freed & bit != 0 && !self.jumped && self.changed(topic, now_ms, o);
            let rank = (passes, age);
            if next.is_none_or(|(best, _)| rank > best) {
                next = Some((rank, topic));
            }
        }
        next.map(|(_, topic)| topic)
    }

    /// Writes the payload of `topic` into `w` and records it as published, both from `o`, which
    /// may be newer than the one [`Scheduler::next_due`] saw. An error is a message to skip: one
    /// that does not fit is recorded all the same, so that it is not tried again at once, and one
    /// that is held by now (INV7) is not written at all.
    pub fn write(
        &mut self,
        topic: Topic,
        now_ms: u64,
        o: &Observation,
        w: &mut dyn Write,
    ) -> fmt::Result {
        if Self::held(topic, o) {
            return Err(fmt::Error);
        }
        let now_ms = now_ms as u32;
        let bit = topic.bit();
        let value = match TOPICS[topic as usize].kind {
            Kind::Remaining => o.end_of(topic, now_ms),
            Kind::ChargingTime => o.counted_s(topic),
            Kind::Plain => digest(topic, o),
        };
        self.last[topic as usize] = Last {
            value,
            at_ms: now_ms,
        };
        self.ever |= bit;
        self.sent |= bit;
        if topic == Topic::Status {
            self.starting = false;
        } else {
            self.jumped = self.freed & bit != 0 && !self.jumped;
        }
        self.freed &= !bit;
        if charging(o) {
            self.charging |= bit;
        } else {
            self.charging &= !bit;
        }
        write_payload(topic, o, w)
    }

    /// Every topic that exists now was published since the last [`Scheduler::reset`]: the first
    /// round of a session is complete (design D5). A held topic is not waited for.
    pub fn round_complete(&self, o: &Observation) -> bool {
        Topic::ALL
            .into_iter()
            .all(|t| self.sent & t.bit() != 0 || !Self::exists(t, o))
    }
}

fn charging(o: &Observation) -> bool {
    o.doc.status.kind == "charging"
}

fn digest(topic: Topic, o: &Observation) -> u32 {
    let mut d = Digest(0x811c_9dc5);
    // A `Digest` takes everything.
    let _ = write_payload(topic, o, &mut d);
    d.0
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
