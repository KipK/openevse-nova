//! Commands over MQTT (change `m3-mqtt-discovery`, task 3.1, spec `mqtt-control`), L1: the scenarios
//! that need no firmware, and INV1, INV2, INV3 and INV6 on arbitrary sequences.
//!
//! [`Nova`] is a model of the glue: the admission, the `Slots` that HTTP uses, a real `Charger` on a
//! fake controller. It takes the steps in the order that `mqtt.rs` must take them.
#[path = "../../evse-core/tests/charger_support/mod.rs"]
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use api::command::Outcome;
use api::mqtt::command::{Admission, Commands, Message, COMMANDS, PAYLOAD_MAX, PER_WINDOW};
use api::mqtt::dispatch::{dispatch, vehicle_bits, Dispatched, ReadingCells, SessionRx};
use api::mqtt::publish::{observe, write_payload, Scheduler, Topic};
use api::queue::Slots;
use api::state::{
    EnergyView, ScheduleView, SheddingView, Snapshot, SolarView, StateContext, VehicleView,
};
use charger_support::house::House;
use charger_support::week::{at, car, night, waiting, BY_USER, NIGHT};
use config::clock::ClockStatus;
use config::{
    encode, validate_installer, ConfigManager, Op, OpResult, PinStatus, Record, RecordKey, Step,
    Warnings,
};
use evse_core::charger::{
    Accepted, Charger, Command, LimitValue, Mode, Rejected, PLAUSIBLE_UNIX_S,
};
use evse_core::constraints::{Gate, Gates};
use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::schedule::Schedule;
use proptest::prelude::*;

const BASE: &str = "nova";

/// What became of a message.
#[derive(Debug, PartialEq)]
enum Fate {
    NotACommand,
    Settled,
    Accepted,
    Refused,
}

/// The admission and what it works with, without a charger.
struct Gatekeeper {
    cells: ReadingCells,
    commands: Commands,
}

impl Gatekeeper {
    /// A session that runs with the option on.
    fn new() -> Gatekeeper {
        let cells = ReadingCells::new();
        let mut commands = Commands::new();
        commands.start_session(cells.rev(), true);
        Gatekeeper { cells, commands }
    }

    fn admit(&mut self, msg: &Message, limit: Option<LimitValue>, now_ms: u64) -> Admission {
        self.commands.admit(&self.cells, BASE, msg, limit, now_ms)
    }

    /// The command admitted for `payload` on `<base>/set/<name>`.
    fn command(&mut self, name: &str, payload: &[u8], now_ms: u64) -> Option<Command> {
        let topic = format!("{BASE}/set/{name}");
        let msg = Message {
            topic: &topic,
            payload,
            retained: false,
        };
        match self.admit(&msg, None, now_ms) {
            Admission::Submit(admitted) => Some(admitted.into_parts().0),
            _ => None,
        }
    }

    fn refusal(&mut self, now_ms: u64) -> Option<String> {
        self.publish(now_ms, false)
    }

    /// The refusal the task publishes, with something else due or not.
    fn publish(&mut self, now_ms: u64, other_due: bool) -> Option<String> {
        let refusal = self.commands.next_refusal(now_ms, other_due)?;
        let mut json = String::new();
        refusal.write(&mut json).unwrap();
        Some(json)
    }
}

struct Nova {
    house: House,
    slots: Slots,
    gate: Gatekeeper,
}

impl Nova {
    /// A car that charges at night in mode Normal, at 32 A on three phases, with the time known.
    fn charging() -> Nova {
        let mut nova = Nova::with(Mode::Normal);
        nova.house.run(120_000);
        assert!(nova.house.is_charging());
        nova
    }

    fn with(mode: Mode) -> Nova {
        Nova {
            house: House::with_schedule(car(), mode, night(), NIGHT, Some(at(0, 12, 0))),
            slots: Slots::new(),
            gate: Gatekeeper::new(),
        }
    }

    fn receive(&mut self, topic: &str, payload: &str, retained: bool) -> Fate {
        let now = self.house.h.now;
        let msg = Message {
            topic,
            payload: payload.as_bytes(),
            retained,
        };
        let limit = self.house.h.ch.session_limit().map(|v| v.limit.value);
        let (command, sent) = match self.gate.admit(&msg, limit, now) {
            Admission::NotACommand => return Fate::NotACommand,
            Admission::Settled => return Fate::Settled,
            Admission::Submit(admitted) => admitted.into_parts(),
        };
        // `command_path::submit`, with core 1 at once.
        let outcome = match self.slots.submit(command, now) {
            None => Outcome::QueueFull,
            Some((pending, queued)) => {
                self.slots.run(&queued, now, |command| {
                    let settings_rev = self.house.h.command(command)?;
                    Ok(Accepted { settings_rev })
                });
                pending.finish()
            }
        };
        if self.gate.commands.answered(sent, outcome) {
            Fate::Accepted
        } else {
            Fate::Refused
        }
    }

    fn set(&mut self, name: &str, payload: &str) -> Fate {
        self.receive(&format!("{BASE}/set/{name}"), payload, false)
    }

    /// The vehicle settings are stored with this unit and all four topics, then the session starts
    /// again under them.
    fn store_vehicle(&mut self, unit: RangeUnit) {
        let rev = self
            .gate
            .cells
            .vehicle_changed(vehicle_bits(["x"; 4]), unit);
        self.house.store_vehicle(unit);
        self.gate.commands.start_session(rev, true);
    }

    fn refusal(&mut self) -> Option<String> {
        self.gate.refusal(self.house.h.now)
    }

    fn mode(&self) -> Mode {
        self.house.h.ch.settings().mode
    }

    fn limit_ma(&self) -> u32 {
        self.house.h.ch.settings().permanent_ma
    }

    fn session_limit(&self) -> Option<LimitValue> {
        self.house.h.ch.session_limit().map(|v| v.limit.value)
    }

    /// The payload of `<base>/charge_enabled` now.
    fn charge_enabled(&self) -> String {
        let (now, ch) = (self.house.h.now, &self.house.h.ch);
        let o = observe(
            &Snapshot::read(ch, now),
            now,
            &context(ch),
            &Schedule::default(),
            None,
            None,
        );
        let mut payload = String::new();
        write_payload(Topic::ChargeEnabled, &o, &mut payload).unwrap();
        payload
    }
}

/// The command of the same request over HTTP.
fn http(path: &str, body: &str) -> Command {
    let policy = api::guard::HostPolicy {
        hostname: "nova",
        ipv4: &[],
        extra_host_names: &[],
    };
    let path = format!("/api/v1/commands/{path}");
    let request = api::route::Request {
        method: b"POST",
        path: path.as_bytes(),
        query: b"",
        host: Some(b"nova.local"),
        origin: None,
        content_type: Some(b"application/json"),
        authorization: None,
        websocket_upgrade: false,
        body: body.as_bytes(),
    };
    match api::route::dispatch(&policy, &request) {
        Ok(api::route::Call::Command(command)) => command,
        other => panic!("not a command: {other:?}"),
    }
}

/// Every command, in the order of the table, with the HTTP request that gives the same one.
#[test]
fn every_command_is_the_one_of_the_http_route() {
    let requests: [(&str, &str, &str, &str); 18] = [
        ("mode", "normal", "mode", r#"{"mode":"normal"}"#),
        ("mode", "off", "mode", r#"{"mode":"off"}"#),
        ("mode", "solar", "mode", r#"{"mode":"solar"}"#),
        ("mode", "scheduled", "mode", r#"{"mode":"scheduled"}"#),
        (
            "current_limit_ma",
            "10000",
            "permanent-limit",
            r#"{"limit_ma":10000}"#,
        ),
        (
            "temporary_limit",
            "8000 7200",
            "temporary-limit",
            r#"{"limit_ma":8000,"duration_s":7200}"#,
        ),
        ("temporary_limit", "0", "clear-temporary-limit", "{}"),
        ("boost_s", "7200", "boost", r#"{"duration_s":7200}"#),
        ("boost_s", "0", "stop-boost", "{}"),
        (
            "session_limit_wh",
            "10000",
            "session-limit",
            r#"{"energy_wh":10000}"#,
        ),
        (
            "session_limit_s",
            "3600",
            "session-limit",
            r#"{"duration_s":3600}"#,
        ),
        (
            "session_limit_soc_pct",
            "80",
            "session-limit",
            r#"{"soc_pct":80}"#,
        ),
        (
            "session_limit_range",
            "200",
            "session-limit",
            r#"{"range_km":200}"#,
        ),
        ("charge_enabled", "OFF", "pause", "{}"),
        ("charge_enabled", "ON", "resume", "{}"),
        ("boost", "PRESS", "boost", r#"{"duration_s":null}"#),
        ("stop_boost", "PRESS", "stop-boost", "{}"),
        ("clear_session_limit", "PRESS", "clear-session-limit", "{}"),
    ];
    let mut names: Vec<&str> = requests.iter().map(|r| r.0).collect();
    names.dedup();
    let table: Vec<&str> = COMMANDS.iter().map(|row| row.suffix).collect();
    assert_eq!(names, table);
    for (name, payload, path, body) in requests {
        let command = Gatekeeper::new().command(name, payload.as_bytes(), 0);
        assert_eq!(command, Some(http(path, body)), "{name} {payload}");
        let spaced = format!(" \t{payload}\r\n");
        let command = Gatekeeper::new().command(name, spaced.as_bytes(), 0);
        assert_eq!(command, Some(http(path, body)), "{name} {spaced:?}");
    }
}

/// The JSON of every refusal of the charger, and of the path to it, word for word.
#[test]
fn a_refusal_carries_the_members_of_the_http_answer() {
    // The two widest sets of gates that can be closed together (`m5-manual-start` I8).
    let without = |excluded: &[Gate]| {
        let mut gates = Gates::NONE;
        for gate in Gate::ALL.into_iter().filter(|g| !excluded.contains(g)) {
            gates.insert(gate);
        }
        gates
    };
    let mut lost = Gates::NONE;
    lost.insert(Gate::HeartbeatUnavailable);
    let rejected = |r| Outcome::Replied(Err(r));
    for (outcome, members) in [
        (
            rejected(Rejected::LimitOutOfRange {
                min_ma: 6_000,
                max_ma: 16_000,
            }),
            r#""limit_out_of_range","min_ma":6000,"max_ma":16000"#,
        ),
        (
            rejected(Rejected::DurationOutOfRange {
                min_s: 900,
                max_s: 86_400,
            }),
            r#""duration_out_of_range","min_s":900,"max_s":86400"#,
        ),
        (
            rejected(Rejected::EnergyOutOfRange {
                min_wh: 1_000,
                max_wh: 200_000,
            }),
            r#""energy_out_of_range","min_wh":1000,"max_wh":200000"#,
        ),
        (
            rejected(Rejected::SocOutOfRange {
                min_pct: 1,
                max_pct: 100,
            }),
            r#""soc_out_of_range","min_pct":1,"max_pct":100"#,
        ),
        (
            rejected(Rejected::RangeOutOfRange {
                unit: RangeUnit::Km,
                min: 10,
                max: 1_000,
            }),
            r#""range_out_of_range","min_km":10,"max_km":1000"#,
        ),
        (
            rejected(Rejected::RangeOutOfRange {
                unit: RangeUnit::Mi,
                min: 10,
                max: 1_000,
            }),
            r#""range_out_of_range","min_mi":10,"max_mi":1000"#,
        ),
        (
            rejected(Rejected::VehicleValueUnavailable),
            r#""vehicle_value_unavailable""#,
        ),
        (rejected(Rejected::ClockNotSet), r#""clock_not_set""#),
        (rejected(Rejected::ModeOff), r#""mode_off""#),
        (rejected(Rejected::SolarOff), r#""solar_off""#),
        (rejected(Rejected::ScheduleOff), r#""schedule_off""#),
        (rejected(Rejected::BoostNotNeeded), r#""boost_not_needed""#),
        (
            rejected(Rejected::GateClosed(lost)),
            r#""gate_closed","gates":["heartbeat_unavailable"]"#,
        ),
        (
            rejected(Rejected::ControllerDisabled),
            r#""controller_disabled""#,
        ),
        (
            rejected(Rejected::TooSoon { retry_after_s: 20 }),
            r#""too_soon","retry_after_s":20"#,
        ),
        (Outcome::QueueFull, r#""busy""#),
        (Outcome::NoReply, r#""outcome_unknown""#),
    ] {
        assert_eq!(
            refusal_of(outcome),
            format!(
                r#"{{"event_type":"refused","command":"clear_session_limit","reason":{members}}}"#
            )
        );
    }
    // The longest one, on the longest topic: far from the 1,024 B of a publish.
    for (excluded, last) in [
        (&[Gate::ManualStart][..], r#""schedule","rfid"]}"#),
        (&[Gate::Rfid, Gate::Schedule][..], r#""manual_start"]}"#),
    ] {
        let longest = refusal_of(rejected(Rejected::GateClosed(without(excluded))));
        assert!(longest.ends_with(last), "{longest}");
        assert!(longest.len() <= 320, "{}", longest.len());
    }
}

/// The refusal of a command that got `outcome`.
fn refusal_of(outcome: Outcome) -> String {
    let mut gate = Gatekeeper::new();
    let msg = Message {
        topic: "nova/set/clear_session_limit",
        payload: b"PRESS",
        retained: false,
    };
    let Admission::Submit(admitted) = gate.admit(&msg, None, 0) else {
        panic!("not admitted");
    };
    let (_, sent) = admitted.into_parts();
    assert!(!gate.commands.answered(sent, outcome));
    gate.refusal(0).unwrap()
}

// "Commands over MQTT are off until the installer accepts them"

#[test]
fn scenario_option_off() {
    let mut nova = Nova::charging();
    let rev = nova.gate.cells.rev();
    nova.gate.commands.start_session(rev, false);
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::NotACommand);
    // Nor before any session.
    nova.gate.commands = Commands::new();
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::NotACommand);
    nova.house.run(60_000);
    assert!(nova.house.is_charging());
    assert_eq!(nova.refusal(), None);
}

#[test]
fn scenario_option_turned_off() {
    let mut nova = Nova::charging();
    // Stored: the session has not seen it yet, and still has the option on.
    nova.gate.cells.settings_changed(0);
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Settled);
    assert_eq!(nova.set("mode", "off"), Fate::Settled);
    assert_eq!(nova.refusal(), None);
    nova.house.run(60_000);
    assert!(nova.house.is_charging());
    assert_eq!(nova.mode(), Mode::Normal);
    // The next session.
    let rev = nova.gate.cells.rev();
    nova.gate.commands.start_session(rev, false);
    assert_eq!(nova.set("mode", "off"), Fate::NotACommand);
}

// "Each command has its own topic under the base topic"

#[test]
fn scenario_mode() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("mode", "off"), Fate::Accepted);
    assert_eq!(nova.mode(), Mode::Off);
}

#[test]
fn scenario_current_limit() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("current_limit_ma", "10000"), Fate::Accepted);
    assert_eq!(nova.limit_ma(), 10_000);
}

#[test]
fn scenario_boost_for_a_time() {
    let mut nova = Nova::with(Mode::Solar);
    assert_eq!(nova.set("boost_s", "7200"), Fate::Accepted);
    let boost = nova.house.h.ch.boost().unwrap();
    assert_eq!(boost.until_ms, Some(nova.house.h.now + 7_200_000));
}

#[test]
fn scenario_boost_until_unplugged() {
    let mut nova = Nova::with(Mode::Scheduled);
    assert_eq!(nova.set("boost", "PRESS"), Fate::Accepted);
    assert_eq!(nova.house.h.ch.boost().unwrap().until_ms, None);
}

#[test]
fn scenario_unknown_command() {
    let mut nova = Nova::charging();
    let before = nova.house.h.ch.settings();
    let msg = "installer_max_ma";
    assert_eq!(nova.set(msg, "48000"), Fate::NotACommand);
    // What the task does with it: counted as an unknown topic.
    let cells = &nova.gate.cells;
    let mut rx = api::mqtt::dispatch::SessionRx::new(cells.rev(), true);
    let topic = format!("{BASE}/set/{msg}");
    api::mqtt::dispatch::dispatch(cells, &mut rx, &[], &topic, b"48000", false, 0);
    assert_eq!(cells.counters().unknown_topic, 1);
    assert_eq!(nova.house.h.ch.settings(), before);
    assert_eq!(nova.house.h.ch.config().installer_max_ma, 32_000);
    assert_eq!(nova.refusal(), None);
}

// "A command over MQTT follows the rules of the same command over HTTP"

#[test]
fn scenario_above_the_installer_maximum() {
    let mut nova = Nova::charging();
    nova.house.h.set_installer_max(16_000);
    let before = nova.limit_ma();
    assert_eq!(nova.set("current_limit_ma", "32000"), Fate::Refused);
    assert_eq!(nova.limit_ma(), before);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"current_limit_ma","reason":"limit_out_of_range","min_ma":6000,"max_ma":16000}"#
    );
}

#[test]
fn scenario_resume_too_soon() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    nova.house.run(10_000);
    let from = nova.house.h.sent.len();
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Refused);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"charge_enabled","reason":"too_soon","retry_after_s":20}"#
    );
    nova.house.run(60_000);
    assert_eq!(nova.house.wakes(from), 0);
    assert_eq!(nova.house.h.status(), BY_USER);
}

/// Counts the writes of the user record.
fn follow(m: &mut ConfigManager, writes: &mut usize, house: &House) {
    let now = house.h.now;
    let state = house.h.ch.state(now);
    let limit = house.h.ch.session_limit().map(|v| v.limit);
    m.observe_user(now, &state.settings, limit, house.h.ch.start_given());
    while let Some(step) = m.poll_write(now) {
        if let Step::Run(op @ (Op::Write { .. } | Op::Erase { .. })) = step {
            *writes += usize::from(op.key() == RecordKey::User);
            m.done(now, op.key(), OpResult::unlatched(true));
        }
    }
}

/// The user record writes of a command every second for 600 s, then ten quiet minutes.
fn writes_of(mut give: impl FnMut(&mut Nova, u32)) -> usize {
    let mut nova = Nova::charging();
    // Commissioned: limits are not stored before.
    let installer = Record::Installer(validate_installer(32_000, 3).unwrap());
    let installer = encode(&installer).unwrap();
    let mut m = ConfigManager::load(&[(RecordKey::Installer, &installer)], [0xa1, 0xb2, 0xc3]);
    m.image_confirmed();
    let mut writes = 0;
    nova.house
        .run_with(600_000, |house| follow(&mut m, &mut writes, house));
    writes = 0;
    for second in 0..600 {
        let limit_ma = 6_000 + (second * 137) % 26_000;
        give(&mut nova, limit_ma);
        assert_eq!(nova.limit_ma(), limit_ma);
        nova.house
            .run_with(1_000, |house| follow(&mut m, &mut writes, house));
    }
    nova.house
        .run_with(600_000, |house| follow(&mut m, &mut writes, house));
    writes
}

#[test]
fn scenario_automation_that_moves_the_limit() {
    let over_mqtt = writes_of(|nova, limit_ma| {
        let fate = nova.set("current_limit_ma", &limit_ma.to_string());
        assert_eq!(fate, Fate::Accepted);
    });
    let over_http = writes_of(|nova, limit_ma| {
        let command = http("permanent-limit", &format!(r#"{{"limit_ma":{limit_ma}}}"#));
        nova.house.command(command);
    });
    assert_eq!(over_mqtt, over_http);
    assert!((1..600).contains(&over_mqtt), "{over_mqtt}");
}

// "Zero removes the limit or the Boost of its topic"

#[test]
fn scenario_same_limit_again() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("session_limit_wh", "10000"), Fate::Accepted);
    let used = |nova: &Nova| nova.house.h.ch.session_limit().unwrap().used;
    while used(&nova) < 4_000 {
        nova.house.run(1_000);
    }
    assert_eq!(nova.set("session_limit_wh", "10000"), Fate::Accepted);
    assert_eq!(nova.session_limit(), Some(LimitValue::EnergyWh(10_000)));
    assert_eq!(used(&nova), 0);
}

#[test]
fn scenario_limit_of_the_other_kind() {
    let mut nova = Nova::charging();
    nova.set("session_limit_wh", "10000");
    assert_eq!(nova.set("session_limit_s", "0"), Fate::Settled);
    assert_eq!(nova.session_limit(), Some(LimitValue::EnergyWh(10_000)));
    assert_eq!(nova.set("session_limit_wh", "0"), Fate::Accepted);
    assert_eq!(nova.session_limit(), None);

    nova.house.run(1_000);
    nova.set("session_limit_s", "3600");
    assert_eq!(nova.set("session_limit_wh", "0"), Fate::Settled);
    assert_eq!(nova.session_limit(), Some(LimitValue::DurationS(3_600)));
    assert_eq!(nova.set("session_limit_s", "0"), Fate::Accepted);
    assert_eq!(nova.session_limit(), None);
    assert_eq!(nova.refusal(), None);
}

#[test]
fn scenario_boost_stopped() {
    let mut nova = Nova::with(Mode::Solar);
    nova.set("boost_s", "7200");
    assert_eq!(nova.set("boost_s", "0"), Fate::Accepted);
    assert_eq!(nova.house.h.ch.boost(), None);
    assert_eq!(nova.mode(), Mode::Solar);
}

#[test]
fn zero_with_nothing_to_remove_is_accepted_and_changes_nothing() {
    let mut nova = Nova::charging();
    let before = nova.house.h.ch.state(nova.house.h.now).settings_rev;
    for name in [
        "session_limit_wh",
        "session_limit_s",
        "session_limit_soc_pct",
        "session_limit_range",
    ] {
        assert_eq!(nova.set(name, "0"), Fate::Settled);
    }
    for name in ["boost_s", "temporary_limit"] {
        assert_eq!(nova.set(name, "0"), Fate::Accepted);
    }
    let now = nova.house.h.now;
    assert_eq!(nova.house.h.ch.state(now).settings_rev, before);
    assert_eq!(nova.refusal(), None);
}

/// "whatever its unit": the unit may have changed since the limit was set.
#[test]
fn zero_removes_a_limit_of_its_own_kind_whatever_its_unit() {
    for (limit, removed_by) in [
        (LimitValue::EnergyWh(10_000), "session_limit_wh"),
        (LimitValue::DurationS(3_600), "session_limit_s"),
        (LimitValue::SocPct(80), "session_limit_soc_pct"),
        (LimitValue::RangeKm(300), "session_limit_range"),
        (LimitValue::RangeMi(300), "session_limit_range"),
    ] {
        for name in [
            "session_limit_wh",
            "session_limit_s",
            "session_limit_soc_pct",
            "session_limit_range",
        ] {
            let topic = format!("{BASE}/set/{name}");
            let msg = Message {
                topic: &topic,
                payload: b"0",
                retained: false,
            };
            let mut gate = Gatekeeper::new();
            let command = match gate.admit(&msg, Some(limit), 0) {
                Admission::Submit(admitted) => Some(admitted.into_parts().0),
                _ => None,
            };
            let expected = (name == removed_by).then_some(Command::ClearSessionLimit);
            assert_eq!(command, expected, "{limit:?} {name}");
            assert_eq!(gate.refusal(0), None);
        }
    }
}

// "Vehicle limits can be set over MQTT"

#[test]
fn scenario_eighty_percent() {
    let mut nova = Nova::charging();
    nova.store_vehicle(RangeUnit::Km);
    nova.house.car_tells(Quantity::VehicleSoc, "62");
    assert_eq!(nova.set("session_limit_soc_pct", "80"), Fate::Accepted);
    assert_eq!(nova.session_limit(), Some(LimitValue::SocPct(80)));
    assert_eq!(nova.refusal(), None);
}

#[test]
fn scenario_range_in_miles() {
    let mut nova = Nova::charging();
    nova.store_vehicle(RangeUnit::Mi);
    nova.house.car_tells(Quantity::VehicleRange, "150");
    assert_eq!(nova.set("session_limit_range", "200"), Fate::Accepted);
    assert_eq!(nova.session_limit(), Some(LimitValue::RangeMi(200)));
}

#[test]
fn scenario_car_silent() {
    let mut nova = Nova::charging();
    nova.store_vehicle(RangeUnit::Km);
    nova.set("session_limit_wh", "10000");
    assert_eq!(nova.set("session_limit_soc_pct", "80"), Fate::Refused);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"session_limit_soc_pct","reason":"vehicle_value_unavailable"}"#
    );
    assert_eq!(nova.session_limit(), Some(LimitValue::EnergyWh(10_000)));
}

#[test]
fn scenario_automation_that_repeats_the_limit() {
    let mut nova = Nova::charging();
    nova.store_vehicle(RangeUnit::Km);
    nova.house.car_tells(Quantity::VehicleSoc, "79");
    assert_eq!(nova.set("session_limit_soc_pct", "80"), Fate::Accepted);
    nova.house.car_tells(Quantity::VehicleSoc, "80");
    nova.house.run(60_000);
    assert!(!nova.house.is_charging());
    let from = nova.house.h.sent.len();
    for value in ["80", "unavailable"] {
        nova.house.car_tells(Quantity::VehicleSoc, value);
        assert_eq!(nova.set("session_limit_soc_pct", "80"), Fate::Accepted);
        nova.house.run(60_000);
        assert_eq!(nova.refusal(), None, "{value}");
        let limit = nova.house.h.ch.session_limit().unwrap().limit;
        assert_eq!(limit.value, LimitValue::SocPct(80));
        assert!(limit.reached, "{value}");
    }
    assert_eq!(nova.house.wakes(from), 0);
    assert!(!nova.house.is_charging());
}

#[test]
fn scenario_removed_without_a_value() {
    let mut nova = Nova::charging();
    nova.store_vehicle(RangeUnit::Km);
    nova.house.car_tells(Quantity::VehicleSoc, "62");
    assert_eq!(nova.set("session_limit_soc_pct", "80"), Fate::Accepted);
    nova.house.car_tells(Quantity::VehicleSoc, "unavailable");
    assert_eq!(nova.set("session_limit_soc_pct", "0"), Fate::Accepted);
    assert_eq!(nova.session_limit(), None);
    assert_eq!(nova.refusal(), None);
}

/// Of the spec `mqtt`: the settings of MQTT or of the car are stored while a session runs. What it
/// still receives is worth nothing, a command as well as a value.
#[test]
fn scenario_message_of_the_earlier_session() {
    let topics = [("car/range", Quantity::VehicleRange)];
    for vehicle_store in [false, true] {
        let mut nova = Nova::charging();
        nova.store_vehicle(RangeUnit::Km);
        let cells = &nova.gate.cells;
        let mut rx = SessionRx::new(cells.rev(), false);
        let bits = vehicle_bits(["", "car/range", "", ""]);
        if vehicle_store {
            cells.vehicle_changed(bits, RangeUnit::Mi);
        } else {
            cells.settings_changed(bits);
        }
        let told = dispatch(cells, &mut rx, &topics, "car/range", b"200", false, 10);
        assert_eq!(told, Dispatched::StaleSession);
        assert!(cells.snapshot().readings.iter().all(Option::is_none));
        for (name, payload) in [("session_limit_range", "300"), ("charge_enabled", "OFF")] {
            assert_eq!(nova.set(name, payload), Fate::Settled);
        }
        assert_eq!(nova.refusal(), None);
        // The next session has the unit that is stored.
        let rev = nova.gate.cells.rev();
        nova.gate.commands.start_session(rev, true);
        let expected = if vehicle_store {
            LimitValue::RangeMi(300)
        } else {
            LimitValue::RangeKm(300)
        };
        assert_eq!(
            nova.gate.command("session_limit_range", b"300", 0),
            Some(Command::SetSessionLimit(expected))
        );
    }
}

// "The temporary limit takes a current and a duration in one message"

#[test]
fn scenario_two_hours_at_8_a() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("temporary_limit", "8000 7200"), Fate::Accepted);
    let limit = nova.house.h.ch.settings().temporary.unwrap();
    assert_eq!(limit.limit_ma, 8_000);
    assert_eq!(limit.until_unix_s - limit.set_at_unix_s, 7_200);
    assert!(limit.set_at_unix_s > PLAUSIBLE_UNIX_S);
    assert_eq!(nova.set("temporary_limit", "0"), Fate::Accepted);
    assert_eq!(nova.house.h.ch.settings().temporary, None);
}

#[test]
fn scenario_duration_missing() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("temporary_limit", "8000"), Fate::Settled);
    assert_eq!(nova.house.h.ch.settings().temporary, None);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"temporary_limit","reason":"invalid_payload"}"#
    );
}

// "Malformed commands change nothing"

/// `payload` on `<base>/set/<name>` is refused as invalid during a charge that goes on.
fn invalid(name: &str, payload: &str) {
    let mut nova = Nova::charging();
    let before = nova.house.h.ch.settings();
    assert_eq!(nova.set(name, payload), Fate::Settled, "{name} {payload:?}");
    let expected =
        format!(r#"{{"event_type":"refused","command":"{name}","reason":"invalid_payload"}}"#);
    assert_eq!(nova.refusal(), Some(expected), "{name} {payload:?}");
    nova.house.run(10_000);
    assert!(nova.house.is_charging());
    assert_eq!(nova.house.h.ch.settings(), before);
    assert_eq!(nova.session_limit(), None);
}

#[test]
fn scenario_number_too_large() {
    invalid("session_limit_wh", "4294967297");
    let mut gate = Gatekeeper::new();
    let most = LimitValue::EnergyWh(u32::MAX);
    assert_eq!(
        gate.command("session_limit_wh", b"4294967295", 0),
        Some(Command::SetSessionLimit(most))
    );
    assert_eq!(gate.command("session_limit_wh", b"4294967296", 0), None);
}

#[test]
fn scenario_decimal_value() {
    invalid("current_limit_ma", "10.5");
}

#[test]
fn scenario_empty_payload() {
    invalid("charge_enabled", "");
}

#[test]
fn other_malformed_payloads_are_refused() {
    let spaces = " ".repeat(PAYLOAD_MAX - 4);
    let mut gate = Gatekeeper::new();
    let at_most = format!("{spaces}8000");
    assert!(gate
        .command("current_limit_ma", at_most.as_bytes(), 0)
        .is_some());
    for (name, payload) in [
        ("current_limit_ma", format!("{spaces} 8000").as_str()),
        ("current_limit_ma", "+8000"),
        ("current_limit_ma", "-8000"),
        ("current_limit_ma", "8 000"),
        ("current_limit_ma", ""),
        ("boost_s", "None"),
        ("session_limit_soc_pct", "80.5"),
        ("session_limit_soc_pct", "None"),
        ("session_limit_range", "200 km"),
        ("temporary_limit", "8000  7200"),
        ("temporary_limit", "8000\t7200"),
        ("temporary_limit", "8000 7200 1"),
        ("temporary_limit", "8000,7200"),
        ("mode", "Off"),
        ("mode", ""),
        ("mode", "None"),
        ("charge_enabled", "on"),
        ("charge_enabled", "PRESS"),
        ("charge_enabled", "1"),
        ("boost", "press"),
        ("boost", "ON"),
    ] {
        invalid(name, payload);
    }
}

proptest! {
    /// Against `str::parse`: a number is taken exactly when it is digits alone, up to `u32::MAX`.
    #[test]
    fn scenario_arbitrary_bytes(
        payload in prop_oneof![
            proptest::collection::vec(any::<u8>(), 0..600),
            "[ \t\r\n]{0,3}[0-9]{0,12}[ \t\r\n]{0,3}([0-9]{1,6})?".prop_map(String::into_bytes),
            "[ +.0-9A-Zoff-]{0,34}".prop_map(String::into_bytes),
        ],
        limit in proptest::option::of(prop_oneof![
            any::<u32>().prop_map(LimitValue::EnergyWh),
            any::<u32>().prop_map(LimitValue::DurationS),
        ]),
    ) {
        for row in &COMMANDS {
            let mut gate = Gatekeeper::new();
            let topic = format!("{BASE}/set/{}", row.suffix);
            let msg = Message { topic: &topic, payload: &payload, retained: false };
            let admission = gate.admit(&msg, limit, 0);
            let refused = gate.refusal(0).is_some();
            let command = match admission {
                Admission::Submit(admitted) => Some(admitted.into_parts().0),
                _ => None,
            };
            prop_assert!(!(refused && command.is_some()));
            if row.suffix != "current_limit_ma" {
                continue;
            }
            let digits = std::str::from_utf8(&payload)
                .ok()
                .map(|s| s.trim_matches([' ', '\t', '\r', '\n', '\x0c']))
                .filter(|s| payload.len() <= 32 && !s.starts_with('+'));
            let expected = digits
                .and_then(|s| s.parse().ok())
                .map(|limit_ma| Command::SetPermanentLimit { limit_ma });
            prop_assert_eq!(command, expected);
            prop_assert_eq!(refused, expected.is_none());
        }
    }
}

// "A retained command is never applied"

#[test]
fn scenario_old_resume_kept_by_the_broker() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    nova.house.run(60_000);
    let rev = nova.gate.cells.rev();
    nova.gate.commands.start_session(rev, true);
    let topic = "nova/set/charge_enabled";
    assert_eq!(nova.receive(topic, "ON", true), Fate::Settled);
    nova.house.run(60_000);
    assert_eq!(nova.house.h.status(), BY_USER);
    assert_eq!(nova.gate.cells.counters().retained_dropped, 1);
    assert_eq!(nova.refusal(), None);
    // The same message, live: the resume was possible.
    assert_eq!(nova.receive(topic, "ON", false), Fate::Accepted);
}

/// The admission is not given the option "use retained values": on or off, it is the same.
#[test]
fn scenario_retained_option_on() {
    let mut nova = Nova::with(Mode::Off);
    let fate = nova.receive("nova/set/mode", "normal", true);
    assert_eq!(fate, Fate::Settled);
    assert_eq!(nova.mode(), Mode::Off);
    assert_eq!(nova.gate.cells.counters().retained_dropped, 1);
}

// "Commands apply in order and their rate is bounded"

#[test]
fn scenario_two_commands_together() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("mode", "solar"), Fate::Accepted);
    assert_eq!(nova.set("boost", "PRESS"), Fate::Accepted);
    assert_eq!(nova.mode(), Mode::Solar);
    assert!(nova.house.h.ch.boost().is_some());
}

#[test]
fn scenario_control_loop_silent() {
    let mut nova = Nova::charging();
    let now = nova.house.h.now;
    let msg = Message {
        topic: "nova/set/charge_enabled",
        payload: b"OFF",
        retained: false,
    };
    let Admission::Submit(admitted) = nova.gate.admit(&msg, None, now) else {
        panic!("not admitted");
    };
    let (command, sent) = admitted.into_parts();
    let (pending, queued) = nova.slots.submit(command, now).unwrap();
    // Core 1 does not run before the deadline.
    let outcome = pending.finish();
    assert!(!nova.gate.commands.answered(sent, outcome));
    assert_eq!(
        nova.gate.refusal(queued.deadline_ms).unwrap(),
        r#"{"event_type":"refused","command":"charge_enabled","reason":"outcome_unknown"}"#
    );
    let ran = nova
        .slots
        .run(&queued, now + 1, |c| panic!("{c:?} applied"));
    assert!(!ran);
    assert_eq!(nova.slots.free_count(), api::queue::SLOTS);
}

/// Four commands wait for the control loop: over HTTP here, for the MQTT task submits one at a time.
#[test]
fn scenario_stop_while_other_commands_wait() {
    let Nova {
        mut house,
        slots,
        mut gate,
    } = Nova::charging();
    let now = house.h.now;
    let _waiting: Vec<_> = (0..4)
        .map(|_| slots.submit(Command::StopBoost, now).unwrap())
        .collect();
    let limit = gate.command("current_limit_ma", b"16000", now).unwrap();
    assert!(slots.submit(limit, now).is_none(), "busy");
    let pause = gate.command("charge_enabled", b"OFF", now).unwrap();
    let (pending, queued) = slots.submit(pause, now).unwrap();
    assert!(slots.run(&queued, now, |command| {
        let settings_rev = house.h.command(command)?;
        Ok(Accepted { settings_rev })
    }));
    assert!(matches!(pending.finish(), Outcome::Replied(Ok(_))));
    house.run(5_000);
    assert_eq!(house.h.status(), BY_USER);
}

#[test]
fn scenario_factory_reset_under_way() {
    let busy = r#"{"event_type":"refused","command":"charge_enabled","reason":"busy"}"#;
    let mut nova = Nova::with(Mode::Normal);
    let latch = nova.slots.submit_exclusive(Command::Pause, 0).unwrap();
    // `Nova::receive` borrows everything, the latch included: the steps are written out.
    let msg = Message {
        topic: "nova/set/charge_enabled",
        payload: b"ON",
        retained: false,
    };
    let Admission::Submit(admitted) = nova.gate.admit(&msg, None, 0) else {
        panic!("not admitted");
    };
    let (command, sent) = admitted.into_parts();
    assert!(nova.slots.submit(command, 0).is_none());
    assert!(!nova.gate.commands.answered(sent, Outcome::QueueFull));
    assert_eq!(nova.gate.refusal(0).as_deref(), Some(busy));
    drop(latch);

    // A command queued just before the latch.
    let Admission::Submit(admitted) = nova.gate.admit(&msg, None, 1_000) else {
        panic!("not admitted");
    };
    let (command, sent) = admitted.into_parts();
    let (pending, queued) = nova.slots.submit(command, 1_000).unwrap();
    let _latch = nova.slots.submit_exclusive(Command::Pause, 1_000).unwrap();
    let ran = nova.slots.run(&queued, 1_001, |c| panic!("{c:?} applied"));
    assert!(!ran);
    assert!(!nova.gate.commands.answered(sent, pending.finish()));
    assert_eq!(nova.gate.refusal(1_001).as_deref(), Some(busy));
}

#[test]
fn scenario_pause_after_a_burst() {
    let mut nova = Nova::charging();
    for n in 0..10u32 {
        let fate = nova.set("current_limit_ma", &(20_000 + n).to_string());
        let admitted = (n as usize) < PER_WINDOW;
        assert_eq!(
            fate,
            if admitted {
                Fate::Accepted
            } else {
                Fate::Settled
            }
        );
    }
    assert_eq!(nova.limit_ma(), 20_003);
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"current_limit_ma","reason":"busy"}"#
    );
    nova.house.run(5_000);
    assert_eq!(nova.house.h.status(), BY_USER);
}

// "A refused command is reported with its reason"

#[test]
fn scenario_closed_gate() {
    let mut nova = Nova::charging();
    nova.set("charge_enabled", "OFF");
    nova.house.run(60_000);
    nova.house.h.ctl.mute = true;
    nova.house.run(60_000);
    // A controller that says nothing is not known to be free of a fault either.
    assert_eq!(
        nova.house.closed(),
        [Gate::ControllerFault, Gate::HeartbeatUnavailable]
    );
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Refused);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"charge_enabled","reason":"gate_closed","gates":["controller_fault","heartbeat_unavailable"]}"#
    );
}

/// A stop that the path refused.
fn refuse_a_stop(gate: &mut Gatekeeper, now_ms: u64) {
    let msg = Message {
        topic: "nova/set/charge_enabled",
        payload: b"OFF",
        retained: false,
    };
    let Admission::Submit(admitted) = gate.admit(&msg, None, now_ms) else {
        panic!("not admitted");
    };
    let (_, sent) = admitted.into_parts();
    assert!(!gate.commands.answered(sent, Outcome::NoReply));
}

/// The command and the reason of a refusal.
fn said(json: Option<String>) -> Option<(String, String)> {
    let json = json?;
    let mut parts = json.split('"');
    Some((parts.nth(7)?.to_owned(), parts.nth(3)?.to_owned()))
}

fn of(name: &str, reason: &str) -> Option<(String, String)> {
    Some((name.to_owned(), reason.to_owned()))
}

/// A refusal of a stop is not hidden by those of other commands, and each kind has its second. An
/// invalid payload is not a stop, on the switch either.
#[test]
fn at_most_one_refusal_of_each_kind_per_second() {
    let mut gate = Gatekeeper::new();
    refuse_a_stop(&mut gate, 0);
    for name in ["charge_enabled", "current_limit_ma", "boost_s"] {
        assert_eq!(gate.command(name, b"x", 0), None);
    }
    let stop = of("charge_enabled", "outcome_unknown");
    assert_eq!(said(gate.refusal(0)), stop);
    // The latest one of its kind.
    assert_eq!(said(gate.refusal(0)), of("boost_s", "invalid_payload"));
    assert_eq!(gate.refusal(0), None);
    gate.command("charge_enabled", b"x", 1);
    refuse_a_stop(&mut gate, 500);
    assert_eq!(gate.refusal(999), None);
    assert_eq!(said(gate.refusal(1_000)), stop);
    assert_eq!(
        said(gate.refusal(1_000)),
        of("charge_enabled", "invalid_payload")
    );
    // Nothing of an earlier session.
    gate.command("charge_enabled", b"x", 1_001);
    let rev = gate.cells.rev();
    gate.commands.start_session(rev, true);
    assert_eq!(gate.refusal(5_000), None);
}

/// While a value is due, it goes out between two refusals; when none is, both go at once.
#[test]
fn a_value_due_goes_between_two_refusals() {
    let mut gate = Gatekeeper::new();
    let refuse_both = |gate: &mut Gatekeeper, now| {
        refuse_a_stop(gate, now);
        gate.command("boost", b"x", now);
    };
    refuse_both(&mut gate, 0);
    let sent: Vec<bool> = (0..4).map(|_| gate.publish(0, true).is_some()).collect();
    assert_eq!(sent, [true, false, true, false]);
    refuse_both(&mut gate, 1_000);
    let sent: Vec<bool> = (0..3)
        .map(|_| gate.publish(1_000, false).is_some())
        .collect();
    assert_eq!(sent, [true, true, false]);
    // A value that comes due after a refusal goes first, even if nothing was due meanwhile.
    refuse_both(&mut gate, 2_000);
    let sent: Vec<bool> = (0..2)
        .map(|_| gate.publish(2_000, true).is_some())
        .collect();
    assert_eq!(sent, [false, true]);
}

/// What core 0 knows besides the snapshot.
fn context(ch: &Charger) -> StateContext {
    StateContext {
        safety_check_disabled: false,
        clock: ClockStatus::Unset,
        clock_jumped: false,
        storage_read_only: false,
        last_update_failed: false,
        pin_status: PinStatus::Claimed,
        commissioned: true,
        warnings: Warnings::default(),
        firmware_update: None,
        limits_rev: 0,
        system_rev: 0,
        shedding_rev: 0,
        shedding: SheddingView::EMPTY,
        solar_rev: 0,
        solar: SolarView::EMPTY,
        session_limit: ch.session_limit(),
        schedule_enabled: false,
        schedule_rev: 0,
        schedule: ScheduleView::read(ch),
        vehicle: VehicleView::EMPTY,
        energy: EnergyView::default(),
        rfid: api::state::RfidView::FREE,
    }
}

/// What the task publishes, looked at once per second as [`Scheduler`] asks.
struct Publisher {
    scheduler: Scheduler,
}

impl Publisher {
    fn look(&mut self, nova: &Nova) -> Vec<(Topic, String)> {
        let (now, ch) = (nova.house.h.now, &nova.house.h.ch);
        let ctx = context(ch);
        let schedule = Schedule::default();
        let o = observe(&Snapshot::read(ch, now), now, &ctx, &schedule, None, None);
        let mut out = Vec::new();
        while let Some(topic) = self.scheduler.next_due(now, &o) {
            let mut payload = String::new();
            self.scheduler.write(topic, now, &o, &mut payload).unwrap();
            out.push((topic, payload));
        }
        out
    }
}

/// The settings are published within 2000 ms of their command, and no refusal.
#[test]
fn scenario_accepted_command() {
    let mut nova = Nova::charging();
    let mut publisher = Publisher {
        scheduler: Scheduler::new(),
    };
    publisher.look(&nova);
    // Published half a second ago, then the command.
    nova.house.run(500);
    for (name, payload, topic, expected) in [
        ("session_limit_wh", "10000", Topic::SessionLimitWh, "10000"),
        ("current_limit_ma", "10000", Topic::CurrentLimitMa, "10000"),
        ("mode", "off", Topic::Mode, "off"),
    ] {
        assert_eq!(nova.set(name, payload), Fate::Accepted);
        publisher.scheduler.free_settings();
        assert_eq!(nova.refusal(), None);
        let mut published = Vec::new();
        for _ in 0..2 {
            nova.house.run(1_000);
            published.extend(publisher.look(&nova));
        }
        let of_topic: Vec<&str> = published
            .iter()
            .filter(|(t, _)| *t == topic)
            .map(|(_, p)| p.as_str())
            .collect();
        assert_eq!(of_topic, [expected], "{name}");
    }
}

/// Of the spec `mqtt`: the slider of a card does not jump back.
#[test]
fn scenario_two_limits_in_a_row() {
    let mut nova = Nova::charging();
    let mut publisher = Publisher {
        scheduler: Scheduler::new(),
    };
    publisher.look(&nova);
    nova.house.run(10_000);
    for limit in ["16000", "20000"] {
        assert_eq!(nova.set("current_limit_ma", limit), Fate::Accepted);
        publisher.scheduler.free_settings();
        let mut published = Vec::new();
        for _ in 0..2 {
            nova.house.run(1_000);
            published.extend(publisher.look(&nova));
        }
        let limits: Vec<&str> = published
            .iter()
            .filter(|(t, _)| *t == Topic::CurrentLimitMa)
            .map(|(_, p)| p.as_str())
            .collect();
        assert_eq!(limits, [limit]);
    }
}

// Spec `mqtt`, "The charge enabled state" (change `m3-mqtt-discovery`).

#[test]
fn scenario_user_pause_reads_off() {
    // With a car, inside the minimum off time and after it.
    let mut nova = Nova::charging();
    assert_eq!(nova.charge_enabled(), "ON");
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    nova.house.run(60_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    // Behind a closed gate, then with it open again.
    nova.house.gate(true);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    nova.house.gate(false);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    // Without a car: paused while unplugged, and unplugged while paused.
    let mut nova = Nova::charging();
    nova.house.plug(false);
    nova.house.run(60_000);
    assert_eq!(nova.charge_enabled(), "ON");
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    nova.house.plug(true);
    nova.house.run(60_000);
    assert_eq!(nova.charge_enabled(), "OFF");
}

#[test]
fn scenario_stopped_by_something_else() {
    let mut nova = Nova::charging();
    nova.house.stop_by_itself();
    assert_eq!(nova.charge_enabled(), "OFF");

    let mut nova = Nova::charging();
    assert_eq!(nova.set("mode", "off"), Fate::Accepted);
    assert_eq!(nova.charge_enabled(), "OFF");
    nova.house.run(60_000);
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Refused);
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"charge_enabled","reason":"mode_off"}"#
    );
    assert_eq!(nova.charge_enabled(), "OFF");

    let mut nova = Nova::charging();
    assert_eq!(nova.set("session_limit_s", "300"), Fate::Accepted);
    nova.house.run(400_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Accepted);
    assert_eq!(nova.charge_enabled(), "ON");
}

#[test]
fn scenario_refused_action() {
    let mut nova = Nova::charging();
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    nova.house.run(10_000);
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Refused);
    assert_eq!(nova.charge_enabled(), "OFF");
    nova.house.gate(true);
    nova.house.run(60_000);
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Refused);
    assert_eq!(nova.charge_enabled(), "OFF");
}

#[test]
fn scenario_nova_waits_by_itself() {
    let mut nova = Nova::charging();
    nova.house.gate(true);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "ON");
    // The minimum off time.
    nova.house.gate(false);
    nova.house.run(5_000);
    assert!(!nova.house.is_charging());
    assert_eq!(nova.charge_enabled(), "ON");
    // A schedule.
    let nova = Nova {
        house: waiting(),
        ..Nova::charging()
    };
    assert_eq!(nova.charge_enabled(), "ON");
}

#[test]
fn scenario_controller_unknown() {
    let mut nova = Nova::charging();
    nova.house.h.ctl.mute = true;
    nova.house.run(60_000);
    assert_eq!(nova.charge_enabled(), "None");
}

// The invariants, on arbitrary sequences.

#[derive(Clone, Debug)]
enum Event {
    Message {
        topic: String,
        payload: Vec<u8>,
        retained: bool,
    },
    /// Settings stored, with this option.
    Store(bool),
    /// The session ends and another one starts under the stored settings.
    Reconnect,
    /// A few messages, with something else due for each, or never.
    Publish(bool),
    Wait(u64),
}

/// The names the spec gives, not those of the table.
const NAMES: [&str; 12] = [
    "mode",
    "current_limit_ma",
    "temporary_limit",
    "boost_s",
    "session_limit_wh",
    "session_limit_s",
    "session_limit_soc_pct",
    "session_limit_range",
    "charge_enabled",
    "boost",
    "stop_boost",
    "clear_session_limit",
];

fn event() -> impl Strategy<Value = Event> {
    let command = proptest::sample::select(&NAMES[..]).prop_map(|n| format!("nova/set/{n}"));
    let stop = proptest::sample::select(&["nova/set/charge_enabled", "nova/set/mode"][..]);
    let other = prop_oneof![
        proptest::sample::select(
            &[
                "meter/power",
                "homeassistant/status",
                "nova/charge_enabled",
                "nova/set/",
                "nova/set",
                "nova/set/charge_enabled/x",
                "nova/set/installer_max_ma",
                "Nova/set/pause",
                "nova2/set/pause",
                "x/nova/set/charge_enabled",
                "set/charge_enabled",
                "",
            ][..]
        )
        .prop_map(str::to_owned),
        ".{0,20}",
        "nova/set/[a-z_/]{0,12}",
    ];
    let topic = prop_oneof![4 => command, 3 => stop.prop_map(str::to_owned), 1 => other];
    let payload = prop_oneof![
        4 => Just(b"PRESS".to_vec()),
        4 => Just(b"OFF".to_vec()),
        2 => Just(b"ON".to_vec()),
        4 => Just(b"off".to_vec()),
        1 => Just(b"solar".to_vec()),
        2 => Just(b"7200".to_vec()),
        1 => Just(b"8000 7200".to_vec()),
        1 => Just(b"0".to_vec()),
        1 => proptest::collection::vec(any::<u8>(), 0..40),
    ];
    prop_oneof![
        12 => (topic, payload, proptest::bool::weighted(0.1)).prop_map(
            |(topic, payload, retained)| Event::Message { topic, payload, retained }
        ),
        1 => proptest::bool::weighted(0.8).prop_map(Event::Store),
        1 => Just(Event::Reconnect),
        2 => any::<bool>().prop_map(Event::Publish),
        3 => prop_oneof![0u64..400, Just(999), Just(1_000), Just(1_001)].prop_map(Event::Wait),
    ]
}

/// No more than `most` of `times` in any window of 1000 ms.
fn bounded(times: &[u64], most: usize) -> bool {
    times.windows(most + 1).all(|w| w[most] - w[0] >= 1_000)
}

proptest! {
    /// INV1, INV2, INV3 and INV6, and that a command that breaks none of them is submitted.
    #[test]
    fn only_a_live_command_of_the_current_settings_is_submitted_at_a_bounded_rate(
        events in proptest::collection::vec(event(), 1..200),
        limit in proptest::option::of(Just(LimitValue::DurationS(3_600))),
    ) {
        let mut gate = Gatekeeper::new();
        let (mut stored, mut option, mut current) = (true, true, true);
        let mut now = 0;
        let mut refusal_went_last = false;
        let (mut stops, mut others) = (Vec::new(), Vec::new());
        let (mut refusals, mut of_others) = (Vec::new(), Vec::new());
        for event in events {
            match event {
                Event::Store(on) => {
                    gate.cells.settings_changed(0);
                    stored = on;
                    current = false;
                }
                Event::Reconnect => {
                    gate.commands.start_session(gate.cells.rev(), stored);
                    option = stored;
                    current = true;
                }
                Event::Wait(ms) => now += ms,
                Event::Publish(other_due) => for _ in 0..3 {
                    let json = gate.publish(now, other_due);
                    prop_assert!(!(refusal_went_last && other_due && json.is_some()));
                    refusal_went_last = json.is_some() || (refusal_went_last && !other_due);
                    if let Some(json) = json {
                        let name = json.split('"').nth(7).unwrap();
                        refusals.push(now);
                        // A refused `mode` or `charge_enabled` is of either kind.
                        if !matches!(name, "mode" | "charge_enabled") {
                            of_others.push(now);
                        }
                    }
                }
                Event::Message { topic, payload, retained } => {
                    let name = topic.strip_prefix("nova/set/").filter(|n| NAMES.contains(n));
                    let msg = Message { topic: &topic, payload: &payload, retained };
                    let admission = gate.admit(&msg, limit, now);
                    let allowed = name.is_some() && !retained && current && option;
                    let is_stop = matches!(
                        (name, payload.as_slice()),
                        (Some("charge_enabled"), b"OFF") | (Some("mode"), b"off")
                    );
                    match admission {
                        Admission::Submit(admitted) => {
                            prop_assert!(allowed, "{:?}", msg);
                            let (command, _) = admitted.into_parts();
                            let stop = matches!(command, Command::Pause | Command::SetMode(Mode::Off));
                            prop_assert_eq!(stop, is_stop);
                            if stop { &mut stops } else { &mut others }.push(now);
                        }
                        Admission::NotACommand => prop_assert!(name.is_none() || !option),
                        // Only four stops in the last second refuse a stop.
                        Admission::Settled => if allowed && is_stop {
                            let recent = stops.iter().filter(|at| now - **at < 1_000).count();
                            prop_assert_eq!(recent, 4);
                        },
                    }
                }
            }
        }
        prop_assert!(bounded(&stops, 4), "{:?}", stops);
        prop_assert!(bounded(&others, 4), "{:?}", others);
        prop_assert!(bounded(&refusals, 2), "{:?}", refusals);
        prop_assert!(bounded(&of_others, 1), "{:?}", of_others);
    }
}

// ---- m4-rfid 3.4: "The charge enabled state" -----------------------------------------------

/// A connected car that waits for a badge, past the minimum off time.
fn needing_a_badge(remote_start: bool) -> Nova {
    let mut nova = Nova::charging();
    nova.house.h.set_access(true, remote_start);
    nova.house.run(60_000);
    assert!(nova.house.closed() == [Gate::Rfid]);
    nova
}

#[test]
fn scenario_home_assistant_start_with_remote_start_off() {
    let mut nova = needing_a_badge(false);
    assert_eq!(nova.charge_enabled(), "OFF");
    let from = nova.house.h.sent.len();
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Refused);
    // The same code and gates as the HTTP answer.
    assert_eq!(
        nova.refusal().unwrap(),
        r#"{"event_type":"refused","command":"charge_enabled","reason":"gate_closed","gates":["rfid"]}"#
    );
    assert_eq!(
        nova.house.h.command(http("resume", "{}")),
        Err(Rejected::GateClosed(rfid_gate()))
    );
    nova.house.run(60_000);
    assert_eq!(nova.house.wakes(from), 0);
    assert_eq!(nova.charge_enabled(), "OFF");
}

#[test]
fn scenario_home_assistant_start_with_remote_start_on() {
    let mut nova = needing_a_badge(true);
    assert_eq!(nova.charge_enabled(), "OFF");
    // A retained ON grants nothing.
    let topic = format!("{BASE}/set/charge_enabled");
    let _ = nova.receive(&topic, "ON", true);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Accepted);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "ON");
    // OFF pauses, and ON resumes on the permission given.
    assert_eq!(nova.set("charge_enabled", "OFF"), Fate::Accepted);
    nova.house.run(60_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Accepted);
    nova.house.run(5_000);
    assert_eq!(nova.charge_enabled(), "ON");
}

fn rfid_gate() -> Gates {
    let mut gates = Gates::NONE;
    gates.insert(Gate::Rfid);
    gates
}

// ---- m5-manual-start 3.3: "The charge enabled state" ----------------------------------------

/// A car plugged in with the manual start on, past the minimum off time.
fn waiting_for_a_start() -> Nova {
    let mut nova = Nova::charging();
    nova.house.h.set_manual_start(true);
    nova.house.plug(false);
    nova.house.run(60_000);
    nova.house.plug(true);
    nova.house.run(60_000);
    assert!(nova.house.closed() == [Gate::ManualStart]);
    nova
}

#[test]
fn scenario_waiting_for_a_manual_start() {
    let mut nova = waiting_for_a_start();
    assert_eq!(nova.charge_enabled(), "OFF");
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Accepted);
    assert_eq!(nova.charge_enabled(), "ON");
    assert_eq!(nova.refusal(), None);
    nova.house.run(30_000);
    assert!(nova.house.is_charging());
}

#[test]
fn scenario_retained_start() {
    let mut nova = waiting_for_a_start();
    let from = nova.house.h.sent.len();
    let topic = format!("{BASE}/set/charge_enabled");
    assert_eq!(nova.receive(&topic, "ON", true), Fate::Settled);
    nova.house.run(60_000);
    assert_eq!(nova.charge_enabled(), "OFF");
    assert!(nova.house.closed() == [Gate::ManualStart]);
    assert_eq!(nova.house.h.index_of(from, "FE"), None);
}

/// Under the boot lock the presence is not known, and the start is accepted.
#[test]
fn scenario_start_with_an_unknown_presence() {
    let mut nova = waiting_for_a_start();
    nova.house.power_cut(60_000, 0, 0);
    nova.house.run(5_000);
    let (now, ch) = (nova.house.h.now, &nova.house.h.ch);
    assert_eq!(ch.state(now).vehicle_connected, None);
    assert_eq!(nova.charge_enabled(), "OFF");
    // The session of the new run.
    let rev = nova.gate.cells.rev();
    nova.gate.commands.start_session(rev, true);
    assert_eq!(nova.set("charge_enabled", "ON"), Fate::Accepted);
    nova.house.run(60_000);
    assert!(nova.house.is_charging());
}
