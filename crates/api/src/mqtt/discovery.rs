//! The entities of Home Assistant and their announcements (change `m3-mqtt-discovery`, design D2,
//! D3, D5).
//!
//! [`ENTITIES`] is the one table of the entities (`api/mqtt.md` is compared with it). Its keys,
//! names, units, classes, conversions and ranges are a public contract: a card and the user's
//! automations rely on them.
//!
//! One retained message per entity, on [`config_topic`], written straight into the transmit buffer
//! by [`write_config`]. The keys of the JSON are the abbreviations of Home Assistant. The base
//! topic is written once, as `~`. An entity that does not apply gets an empty message, which
//! removes it.

use core::fmt::{self, Write};

use evse_core::charger::MIN_LIMIT_MA;
use evse_core::measurement::RangeUnit;

use super::publish::{Cond, Topic};

/// The platform of an entity in Home Assistant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Sensor,
    BinarySensor,
    Number,
    Select,
    Button,
    Text,
    Event,
    Switch,
}

// Tables, not `match`es that give a string: on the esp32, LLVM turns those into lookup tables
// that the linker script puts in static RAM (design D2).
static COMPONENTS: [&str; 8] = [
    flash!("sensor"),
    flash!("binary_sensor"),
    flash!("number"),
    flash!("select"),
    flash!("button"),
    flash!("text"),
    flash!("event"),
    flash!("switch"),
];

impl Component {
    /// Its name in the discovery topic and in an entity id.
    pub fn name(self) -> &'static str {
        COMPONENTS[self as usize]
    }
}

/// Device class, unit, state class and conversion of a value, and for a number its range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// A code, a number without a unit, `ON` or `OFF`, or an action.
    Plain,
    Plug,
    Charging,
    Problem,
    /// A current that is measured or computed.
    Current,
    /// A current that is a setting or a bound.
    Limit,
    Power,
    PowerLimit,
    Voltage,
    Temperature,
    /// A meter.
    EnergyTotal,
    Energy,
    Seconds,
    Minutes,
    Signal,
    /// The state of charge of the car.
    Battery,
    /// A setting or a bound in %.
    Percent,
    /// The range of the car, in the unit chosen for it.
    Distance,
    /// A setting in that unit.
    DistanceLimit,
}

// The templates that convert the topic's unit, and pass `None` through: without that the last
// number would stay on screen.
const MILLI: &str = flash!("{{ value if value == 'None' else value|int / 1000 }}");
const DECI: &str = flash!("{{ value if value == 'None' else value|int / 10 }}");
/// Rounded up: no 57.3 min, and 0 only at the end.
const MINUTES: &str = flash!("{{ value if value == 'None' else (value|int + 59) // 60 }}");
const CHARGING: &str =
    flash!("{{ 'None' if value == 'unknown' else 'ON' if value == 'charging' else 'OFF' }}");
const PROBLEM: &str =
    flash!("{{ 'None' if value == 'unknown' else 'ON' if value == 'fault' else 'OFF' }}");

/// Device class, unit, state class, template; an empty one is left out. By `Class as usize`. The
/// unit of a distance is in [`Choices`].
static CLASSES: [[&str; 4]; 19] = [
    ["", "", "", ""],
    [flash!("plug"), "", "", ""],
    [flash!("battery_charging"), "", "", CHARGING],
    [flash!("problem"), "", "", PROBLEM],
    [flash!("current"), flash!("A"), flash!("measurement"), MILLI],
    [flash!("current"), flash!("A"), "", MILLI],
    [flash!("power"), flash!("W"), flash!("measurement"), ""],
    [flash!("power"), flash!("W"), "", ""],
    [flash!("voltage"), flash!("V"), flash!("measurement"), MILLI],
    [
        flash!("temperature"),
        flash!("\u{b0}C"),
        flash!("measurement"),
        DECI,
    ],
    [
        flash!("energy"),
        flash!("kWh"),
        flash!("total_increasing"),
        MILLI,
    ],
    [flash!("energy"), flash!("kWh"), "", MILLI],
    [flash!("duration"), flash!("s"), "", ""],
    [flash!("duration"), flash!("min"), "", MINUTES],
    [
        flash!("signal_strength"),
        flash!("dBm"),
        flash!("measurement"),
        "",
    ],
    [flash!("battery"), flash!("%"), flash!("measurement"), ""],
    ["", flash!("%"), "", ""],
    [flash!("distance"), "", flash!("measurement"), ""],
    [flash!("distance"), "", "", ""],
];

/// One entity.
#[derive(Debug)]
pub struct EntityRow {
    /// The end of its unique id, fixed for good.
    pub key: &'static str,
    pub name: &'static str,
    /// Its platform when commands are accepted. A [`Component::Number`] or a
    /// [`Component::Select`] is a sensor without them, a [`Component::Switch`] a binary sensor; a
    /// button, a text or an event is then removed.
    pub component: Component,
    /// The state topic; `None` for an action.
    pub topic: Option<Topic>,
    class: Class,
    pub cond: Cond,
    /// The command topic under `<base>/set/` of a setting or an action; for the event, its topic
    /// under `<base>/`; empty otherwise.
    pub action: &'static str,
}

impl EntityRow {
    /// The platform when commands are not accepted.
    pub fn read_component(&self) -> Option<Component> {
        match self.component {
            Component::Number | Component::Select => Some(Component::Sensor),
            Component::Switch => Some(Component::BinarySensor),
            Component::Button | Component::Text | Component::Event => None,
            other => Some(other),
        }
    }

    /// The other platform, when commands are accepted.
    pub fn write_component(&self) -> Option<Component> {
        match self.component {
            Component::Sensor | Component::BinarySensor => None,
            other => Some(other),
        }
    }

    /// The platform that holds this entity. The current limit stays a sensor below 6 A of
    /// installer maximum: a number cannot show that range.
    pub fn component_for(&self, commands: bool, installer_max_ma: u32) -> Option<Component> {
        let below = self.is_current_limit() && installer_max_ma < MIN_LIMIT_MA;
        match self.write_component() {
            Some(write) if commands && !below => Some(write),
            _ => self.read_component(),
        }
    }

    /// The one number whose maximum moves.
    pub(super) fn is_current_limit(&self) -> bool {
        self.component == Component::Number && self.class == Class::Limit
    }
}

macro_rules! entities {
    ($($key:literal $name:literal: $component:ident $(($t:ident))?, $class:ident, $cond:ident
        $(, $action:literal)?;)*) => {
        [$(EntityRow {
            key: flash!($key),
            name: flash!($name),
            component: Component::$component,
            topic: entities!(@topic $($t)?),
            class: Class::$class,
            cond: Cond::$cond,
            action: entities!(@action $($action)?),
        }),*]
    };
    (@topic) => { None };
    (@topic $t:ident) => { Some(Topic::$t) };
    (@action) => { "" };
    (@action $a:literal) => { flash!($a) };
}

/// The entities, in the order of the tables of `api/mqtt.md`.
pub static ENTITIES: [EntityRow; 63] = entities! {
    "status" "Status": Sensor(Status), Plain, Always;
    // Early: its value is held until this is announced (INV7), and a command may just have set it.
    "current_limit" "Current limit": Number(CurrentLimitMa), Limit, Always, "current_limit_ma";
    "charging" "Charging": BinarySensor(Status), Charging, Always;
    "problem" "Problem": BinarySensor(Status), Problem, Always;
    "vehicle_connected" "Vehicle connected": BinarySensor(VehicleConnected), Plug, Always;
    "pause_reason" "Pause reason": Sensor(PauseReason), Plain, Always;
    "resume_in" "Resumes in": Sensor(ResumeIn), Seconds, Always;
    "closed_gates" "Closed gates": Sensor(ClosedGates), Plain, Always;
    "fault_code" "Fault code": Sensor(FaultCode), Plain, Always;
    "controller_link" "Controller link": Sensor(Link), Plain, Always;
    "warnings" "Warnings": Sensor(Warnings), Plain, Always;
    "current" "Current": Sensor(CurrentMa), Current, Always;
    "power" "Power": Sensor(PowerW), Power, Always;
    "voltage" "Voltage": Sensor(VoltageMv), Voltage, Always;
    "temperature" "Temperature": Sensor(TemperatureDdegc), Temperature, Always;
    "session_energy" "Session energy": Sensor(SessionWh), EnergyTotal, Always;
    "session_charge_time" "Session charging time": Sensor(SessionChargeTimeS), Seconds, Always;
    "total_energy" "Total energy": Sensor(TotalWh), EnergyTotal, Always;
    "wifi_signal" "Wi-Fi signal": Sensor(WifiRssiDbm), Signal, Always;

    "charging_mode" "Charging mode": Select(Mode), Plain, Always, "mode";
    "temporary_limit" "Temporary limit": Sensor(TemporaryLimitMa), Limit, Always;
    "temporary_limit_left" "Temporary limit left": Sensor(TemporaryLimitLeftS), Seconds, Always;
    "permitted_current" "Permitted current": Sensor(PermittedMa), Limit, Always;
    "limited_by" "Limited by": Sensor(LimitedBy), Plain, Always;
    "installer_max_current" "Installer maximum": Sensor(InstallerMaxMa), Limit, Always;
    "boost" "Boost": BinarySensor(Boost), Plain, Always;
    "boost_time" "Boost time": Number(BoostLeftS), Minutes, Always, "boost_s";
    "session_limit_kind" "Session limit": Sensor(SessionLimitKind), Plain, Always;
    "session_limit_energy" "Session energy limit":
        Number(SessionLimitWh), Energy, Always, "session_limit_wh";
    "session_limit_energy_used" "Session energy limit used":
        Sensor(SessionLimitUsedWh), Energy, Always;
    "session_limit_time" "Session time limit":
        Number(SessionLimitS), Minutes, Always, "session_limit_s";
    "session_limit_time_used" "Session time limit used": Sensor(SessionLimitUsedS), Minutes, Always;
    "session_limit_reached" "Session limit reached":
        BinarySensor(SessionLimitReached), Plain, Always;

    "solar_state" "Solar state": Sensor(SolarState), Plain, Solar;
    "solar_reason" "Solar reason": Sensor(SolarReason), Plain, Solar;
    "solar_hold_left" "Solar hold left": Sensor(SolarHoldLeftS), Seconds, Solar;
    "solar_current" "Solar current": Sensor(SolarCurrentMa), Current, Solar;
    "solar_power" "Solar power for the car": Sensor(SolarPowerW), Power, Solar;
    "battery_power" "Battery power": Sensor(BatteryPowerW), Power, Solar;
    "shedding_state" "Load shedding state": Sensor(SheddingState), Plain, Shedding;
    "shedding_reason" "Load shedding reason": Sensor(SheddingReason), Plain, Shedding;
    "shedding_current" "Load shedding current": Sensor(SheddingCurrentMa), Current, Shedding;
    "shedding_power_limit" "Load shedding power limit":
        Sensor(SheddingPowerLimitW), PowerLimit, Shedding;
    "grid_power" "Grid power": Sensor(GridPowerW), Power, SolarOrShedding;
    "schedule_in_slot" "In a schedule slot": BinarySensor(ScheduleInSlot), Plain, Schedule;
    "schedule_goal_reached" "Schedule goal reached":
        BinarySensor(ScheduleGoalReached), Plain, Schedule;
    "schedule_goal" "Schedule goal": Sensor(ScheduleGoalWh), Energy, Schedule;
    "schedule_next_change" "Next schedule change":
        Sensor(ScheduleNextChangeS), Seconds, Schedule;
    "schedule_slots" "Schedule slots": Sensor(ScheduleSlots), Plain, Schedule;
    "rfid" "Badge access": Sensor(Rfid), Plain, Rfid;
    "remote_start" "Start without badge allowed": BinarySensor(RemoteStart), Plain, Rfid;
    "vehicle_soc" "Vehicle battery": Sensor(VehicleSocPct), Battery, VehicleSoc;
    "vehicle_range" "Vehicle range": Sensor(VehicleRange), Distance, VehicleRange;
    "vehicle_charge_time_left" "Vehicle charge time left":
        Sensor(VehicleChargeTimeLeftS), Seconds, VehicleChargeTimeLeft;
    "vehicle_charge_limit" "Vehicle charge limit":
        Sensor(VehicleChargeLimitPct), Percent, VehicleChargeLimit;
    "session_limit_soc" "Session battery limit":
        Number(SessionLimitSocPct), Percent, VehicleSoc, "session_limit_soc_pct";
    "session_limit_range" "Session range limit":
        Number(SessionLimitRange), DistanceLimit, VehicleRange, "session_limit_range";

    "charge_enabled" "Charge enabled": Switch(ChargeEnabled), Plain, Always, "charge_enabled";
    "boost_until_unplugged" "Boost until unplugged": Button, Plain, Always, "boost";
    "stop_boost" "Stop Boost": Button, Plain, Always, "stop_boost";
    "clear_session_limit" "Clear session limit": Button, Plain, Always, "clear_session_limit";
    "temporary_limit_command" "Temporary limit command":
        Text, Plain, Always, "temporary_limit";
    "command_refused" "Command refused": Event, Plain, Always, "command_refused";
};

/// What every announcement says of the unit.
#[derive(Clone, Copy, Debug)]
pub struct Device<'a> {
    /// The factory MAC address.
    pub mac: [u8; 6],
    /// The host name in force, not one stored for the next restart.
    pub host: &'a str,
    pub base_topic: &'a str,
    pub version: &'a str,
}

/// What an announcement depends on besides the unit and the entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    /// The maximum of the current limit.
    pub installer_max_ma: u32,
    /// The modes offered besides `normal` and `off`: those of the web page.
    pub solar: bool,
    pub scheduled: bool,
    /// The unit of the two distances.
    pub range_unit: RangeUnit,
}

/// The longest discovery topic is 74 B.
pub type ConfigTopic = heapless::String<80>;

/// `homeassistant/<component>/nova_<mac>/<key>/config`.
pub fn config_topic(row: &EntityRow, component: Component, mac: [u8; 6]) -> ConfigTopic {
    let mut topic = ConfigTopic::new();
    // Cannot overflow (asserted for every row at L1).
    let _ = topic.push_str("homeassistant/");
    let _ = topic.push_str(component.name());
    let _ = topic.push_str("/nova_");
    let _ = hex(&mut topic, &mac);
    let _ = topic.push('/');
    let _ = topic.push_str(row.key);
    let _ = topic.push_str("/config");
    topic
}

fn hex(w: &mut dyn Write, bytes: &[u8]) -> fmt::Result {
    for b in bytes {
        write!(w, "{b:02x}")?;
    }
    Ok(())
}

/// The inside of a JSON string.
struct Escaped<'a>(&'a mut dyn Write);

impl Write for Escaped<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for c in s.chars() {
            match c {
                '"' | '\\' => {
                    self.0.write_char('\\')?;
                    self.0.write_char(c)?;
                }
                '\0'..='\u{1f}' => write!(self.0, "\\u{:04x}", u32::from(c))?,
                _ => self.0.write_char(c)?,
            }
        }
        Ok(())
    }
}

/// `,"<name>":"`
fn open(w: &mut dyn Write, name: &str) -> fmt::Result {
    w.write_str(",\"")?;
    w.write_str(name)?;
    w.write_str("\":\"")
}

/// `,"<name>":"<value>"`, a value that needs no escaping; nothing for an empty one.
fn member(w: &mut dyn Write, name: &str, value: &str) -> fmt::Result {
    if value.is_empty() {
        return Ok(());
    }
    open(w, name)?;
    w.write_str(value)?;
    w.write_char('"')
}

/// `cmd_tpl`, `min`, `max` and `step` of a number.
fn range(class: Class, installer_max_ma: u32, w: &mut dyn Write) -> fmt::Result {
    let template = if class == Class::Minutes {
        "{{ (value * 60)|round|int }}"
    } else if matches!(class, Class::Percent | Class::DistanceLimit) {
        // Home Assistant converts a distance from the unit the user chose to see: not whole.
        "{{ value|round|int }}"
    } else {
        "{{ (value * 1000)|round|int }}"
    };
    member(w, "cmd_tpl", template)?;
    match class {
        Class::Limit => {
            write!(w, ",\"min\":6,\"max\":{}", installer_max_ma / 1000)?;
            // The exact maximum: a limit of 16.5 A must not be above it.
            if !installer_max_ma.is_multiple_of(1000) {
                write!(w, ".{:03}", installer_max_ma % 1000)?;
            }
            w.write_str(",\"step\":1")
        }
        Class::Energy => w.write_str(",\"min\":0,\"max\":200,\"step\":1"),
        Class::Percent => w.write_str(",\"min\":0,\"max\":100,\"step\":1"),
        Class::DistanceLimit => w.write_str(",\"min\":0,\"max\":1000,\"step\":10"),
        _ => w.write_str(",\"min\":0,\"max\":1440,\"step\":5"),
    }
}

/// The announcement of `row` as a `component`. An error is one of `w`: the buffer is too small.
pub fn write_config(
    row: &EntityRow,
    component: Component,
    device: &Device<'_>,
    choices: Choices,
    w: &mut dyn Write,
) -> fmt::Result {
    w.write_str("{\"~\":\"")?;
    Escaped(w).write_str(device.base_topic)?;
    w.write_char('"')?;
    member(w, "name", row.name)?;
    open(w, "uniq_id")?;
    w.write_str("nova_")?;
    hex(w, &device.mac)?;
    w.write_char('_')?;
    w.write_str(row.key)?;
    w.write_char('"')?;
    open(w, "def_ent_id")?;
    w.write_str(component.name())?;
    w.write_str(".nova_")?;
    hex(w, &device.mac[3..])?;
    w.write_char('_')?;
    w.write_str(row.key)?;
    w.write_char('"')?;
    member(w, "avty_t", "~/availability")?;

    let state = match row.topic {
        Some(topic) => topic.suffix(),
        None if component == Component::Event => row.action,
        None => "",
    };
    if !state.is_empty() {
        open(w, "stat_t")?;
        w.write_str("~/")?;
        w.write_str(state)?;
        w.write_char('"')?;
    }
    let [device_class, mut unit, state_class, template] = CLASSES[row.class as usize];
    if matches!(row.class, Class::Distance | Class::DistanceLimit) {
        unit = choices.range_unit.as_str();
    }
    member(w, "val_tpl", template)?;
    member(w, "dev_cla", device_class)?;
    // A select, a binary sensor and the actions have no unit; only a sensor has a state class.
    if matches!(component, Component::Sensor | Component::Number) {
        member(w, "unit_of_meas", unit)?;
    }
    if component == Component::Sensor {
        member(w, flash!("stat_cla"), state_class)?;
    }

    if matches!(
        component,
        Component::Number
            | Component::Select
            | Component::Button
            | Component::Text
            | Component::Switch
    ) {
        open(w, "cmd_t")?;
        w.write_str("~/set/")?;
        w.write_str(row.action)?;
        w.write_char('"')?;
    }
    match component {
        Component::Number => range(row.class, choices.installer_max_ma, w)?,
        Component::Select => {
            w.write_str(",\"ops\":[\"normal\",\"off\"")?;
            if choices.solar {
                w.write_str(",\"solar\"")?;
            }
            if choices.scheduled {
                w.write_str(",\"scheduled\"")?;
            }
            w.write_char(']')?;
        }
        Component::Button => member(w, "pl_prs", "PRESS")?,
        Component::Text => member(w, flash!("ptrn"), "^(0|[0-9]{4,5} [0-9]{2,5})$")?,
        Component::Event => w.write_str(",\"evt_typ\":[\"refused\"]")?,
        // The payloads of a switch and its state are the defaults of Home Assistant, `ON` and
        // `OFF`; with a state topic it is not optimistic.
        Component::Sensor | Component::BinarySensor | Component::Switch => {}
    }

    w.write_str(",\"dev\":{\"ids\":[\"nova_")?;
    hex(w, &device.mac)?;
    w.write_str("\"],\"mf\":\"OpenEVSE\",\"mdl\":\"Nova\"")?;
    open(w, "name")?;
    Escaped(w).write_str(device.host)?;
    w.write_char('"')?;
    open(w, "sw")?;
    Escaped(w).write_str(device.version)?;
    w.write_char('"')?;
    open(w, "cu")?;
    w.write_str("http://")?;
    Escaped(w).write_str(device.host)?;
    w.write_str(".local\"}}")
}
