//! Spec `config` "Restarts never raise settings", scenario "Random power cuts" (task 5.1).
//!
//! Random commands, installer, system and credentials changes, clock samples, factory
//! resets, write failures and power cuts. The simulated flash writer is lazy: it runs at
//! most `n` operations per `Flush`/`Advance` and leaves the next one started, so a
//! `PowerCut` hits the operation actually in flight, which completes, is dropped, or is
//! torn (a violation of the backend contract that the CRC must turn into "unreadable").
//! After each cut a new manager and `Charger` boot from the flash.
//!
//! The energy meter (key 6, change `m2-phases-energy-meter` task 2.7) runs alongside: image
//! marks, plug-ins, charging and meter resets and imports. Its oracles: no meter store starts
//! before the image mark or during a factory reset, the erases follow `RESET_ORDER` (or
//! `LOST_CREDENTIALS_RESET_ORDER`) after the Off, a boot restores exactly a record that was written
//! (or nothing), and a completed reset leaves no meter.
//!
//! The MQTT settings (key 7, change `m2-mqtt-client` task 2.5) run alongside: stores need the
//! image mark, a store never starts during a factory reset, a staged job a reset drops is never
//! applied (`MqttStored` is never delivered while it runs: `mqtt_rev` does not move, F7), a boot
//! gives exactly a record that was written (or the disabled defaults), and a completed reset
//! leaves no MQTT record.
//!
//! The load shedding settings (in the installer record, change `m2-load-shedding` task 2.3) run
//! alongside: a boot gives exactly those of the record ("enabled with no limit" when it is
//! unreadable), every installer record written holds the settings in force or the staged ones, so
//! no limits write drops them, and before the mark none is written over an unreadable one.
//!
//! The solar settings (same record, change `m2-solar-divert` task 2.4) follow the same rules, their
//! defaults standing for a lost record; a solar store changes only the refresh delay of the
//! shedding settings, and none turns the option off while mode Solar is observed.
//!
//! The schedule (user record, change `m2-schedule-boost` D8) runs alongside: a user record holds
//! exactly the schedule in force, before the image mark as after it, a boot gives the schedule of the
//! record, and no record pairs mode Scheduled with a schedule that is not on. Core 1
//! publishes mode Scheduled whatever the schedule is, as when both change in one turn.
//!
//! Oracles never use the crate's decoder: an own parser (`common` CRC, own varints, own
//! D3 ranges and D4 table) checks every boot, every operation when it starts, and the
//! flash after every step. A coverage table asserts that cuts hit every kind of operation
//! with every in-flight outcome.
mod common;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use common::{crc32, energy_value, mqtt_host, Core1, ScheduleFields, SheddingFields, SolarFields};
use config::{
    validate_mqtt, validate_shedding, validate_solar, validate_system, Completion, ConfigManager,
    Credentials, MqttInput, MqttMeasurements, MqttMeasurementsInput, Op, OpResult, Pages,
    PinRecord, PinStatus, RecordKey, ScheduleError, SheddingInput, SolarInput, StageError, Step,
    SystemInput, LOST_CREDENTIALS_RESET_ORDER, RESET_ORDER,
};
use evse_core::charger::{Charger, Command, Mode, TemporarySetting, UserSettings};
use evse_core::constraints::Gate;
use proptest::prelude::*;
use proptest::test_runner::{Config, TestRunner};

const BUILD_S: u64 = 1_767_225_600;
const CASES: u32 = 10_000;
const HOSTS: [&str; 3] = ["garage", "barn", "shed"];
/// (grid power topic, power limit topic); an empty limit topic clears it.
const METERS: [(&str, &str); 3] = [
    ("a/power", "a/limit"),
    ("b/power", ""),
    ("c/power", "c/limit"),
];
const SCHEDULES: usize = 4;
/// Mode Scheduled as stored.
const SCHEDULED: u8 = 3;

/// The schedules of this model; 0 is none at all.
fn schedule(i: usize) -> ScheduleFields {
    let nights = ScheduleFields::nights();
    match i {
        0 => ScheduleFields::default(),
        1 => ScheduleFields {
            enabled: false,
            ..nights
        },
        2 => nights,
        _ => ScheduleFields {
            sun_outside: true,
            goal_wh: Some(20_000),
            ..nights
        },
    }
}

/// 230 V × 16 A, µW: what core 1 counts while a vehicle is present.
const POWER_UW: u64 = 230_000 * 16_000;

type EnergyValue = (u64, u64, u32, bool, bool);

type Flash = BTreeMap<u8, Vec<u8>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    Completes,
    Dropped,
    Torn,
}

#[derive(Clone, Debug)]
enum Action {
    Mode(Mode),
    Permanent(u32),
    Temporary(u32, u32),
    ClearTemporary,
    Installer(u32),
    System(usize),
    Clock(u64),
    Pin(u8),
    FactoryReset,
    Fail(u8),
    /// Run at most this many flash operations.
    Flush(usize),
    /// Advance time, running at most this many flash operations.
    Advance(u64, usize),
    PowerCut(Outcome),
    /// The image is marked: energy writes may start.
    Mark,
    /// One status reading with (true) or without a vehicle.
    Reading(bool),
    EnergyReset,
    EnergyImport(u64),
    /// Stage MQTT settings for this broker host.
    Mqtt(usize),
    /// Stage the measurement part with this meter's topics.
    Measurements(usize),
    /// Stage shedding settings with this power limit, W; 0: disabled.
    Shedding(u32),
    /// Stage solar settings: the option, the hold and the shared refresh delay, s.
    Solar(bool, u32, u32),
    /// Save [`schedule`] of this number.
    Schedule(usize),
    /// A restart waits: user writes are due at once for this long.
    RestartWaits(u64),
    /// Core 1 publishes this start (`m5-manual-start`): the model has no controller link, so the
    /// charger cannot give one.
    Start(bool),
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        4 => prop_oneof![
            Just(Mode::Normal),
            Just(Mode::Off),
            Just(Mode::Solar),
            Just(Mode::Scheduled)
        ]
        .prop_map(Action::Mode),
        3 => (0..SCHEDULES).prop_map(Action::Schedule),
        3 => (6_000u32..=40_000).prop_map(Action::Permanent),
        2 => (6_000u32..=40_000, 30u32..=4_000).prop_map(|(l, d)| Action::Temporary(l, d)),
        1 => Just(Action::ClearTemporary),
        3 => prop_oneof![0u32..=90_000, 6_000u32..=40_000].prop_map(Action::Installer),
        2 => (0..HOSTS.len()).prop_map(Action::System),
        1 => (0u64..=100_000).prop_map(|s| Action::Clock(BUILD_S + s)),
        2 => (1u8..=3).prop_map(Action::Pin),
        3 => Just(Action::FactoryReset),
        2 => any::<u8>().prop_map(Action::Fail),
        4 => (0usize..=3).prop_map(Action::Flush),
        4 => (0u64..=35_000, 0usize..=11).prop_map(|(ms, n)| Action::Advance(ms, n)),
        4 => prop_oneof![
            Just(Outcome::Completes),
            Just(Outcome::Dropped),
            Just(Outcome::Torn)
        ]
        .prop_map(Action::PowerCut),
        2 => Just(Action::Mark),
        3 => any::<bool>().prop_map(Action::Reading),
        2 => Just(Action::EnergyReset),
        1 => (1u64..=500_000).prop_map(Action::EnergyImport),
        2 => (0..HOSTS.len()).prop_map(Action::Mqtt),
        2 => (0..METERS.len()).prop_map(Action::Measurements),
        3 => prop_oneof![Just(0u32), 1_000u32..=500_000].prop_map(Action::Shedding),
        3 => (any::<bool>(), prop_oneof![Just(300u32), 0u32..=3_600], 5u32..=600)
            .prop_map(|(on, hold, delay)| Action::Solar(on, hold, delay)),
        2 => (0u64..=5_000).prop_map(Action::RestartWaits),
        5 => any::<bool>().prop_map(Action::Start),
    ]
}

// ---- independent oracle ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Parsed<T> {
    Absent,
    Unreadable,
    Valid(T),
}

fn take_varint(b: &mut &[u8]) -> Option<u64> {
    let mut v: u64 = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = b.split_first()?;
        *b = rest;
        v |= u64::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// Payload of a record of the current format under `key`, if the CRC, key and version hold.
fn payload(key: u8, bytes: &[u8]) -> Option<&[u8]> {
    if bytes.len() < 6 {
        return None;
    }
    let (body, crc) = bytes.split_at(bytes.len() - 4);
    let crc_ok = crc32(body).to_le_bytes() == crc;
    (crc_ok && body[..2] == [key, 0x80]).then(|| &body[2..])
}

fn limit_ok(ma: u64) -> bool {
    (6_000..=80_000).contains(&ma)
}

fn parse<T>(flash: &Flash, key: u8, f: impl Fn(&[u8]) -> Option<T>) -> Parsed<T> {
    match flash.get(&key) {
        None => Parsed::Absent,
        Some(bytes) => f(bytes).map_or(Parsed::Unreadable, Parsed::Valid),
    }
}

/// A single-phase installer record (this model stages one phase only).
#[derive(Clone, Copy, Debug, PartialEq)]
struct InstallerFields {
    max_ma: u32,
    settings: SettingsFields,
}

/// The shedding and solar settings of an installer record.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SettingsFields {
    shedding: SheddingFields,
    solar: SolarFields,
}

impl SettingsFields {
    const NEVER_SET: SettingsFields = SettingsFields {
        shedding: SheddingFields::OFF,
        solar: SolarFields::DEFAULT,
    };
    const LOST: SettingsFields = SettingsFields {
        shedding: SheddingFields::LOST,
        solar: SolarFields::DEFAULT,
    };

    fn of(m: &ConfigManager) -> SettingsFields {
        SettingsFields {
            shedding: m.shedding().into(),
            solar: m.solar().into(),
        }
    }
}

fn installer_fields(bytes: &[u8]) -> Option<InstallerFields> {
    let mut p = payload(2, bytes)?;
    let max_ma = take_varint(&mut p).filter(|ma| limit_ok(*ma))? as u32;
    let [1, enabled @ (0 | 1), rest @ ..] = p else {
        return None;
    };
    p = rest;
    let shedding = SheddingFields {
        enabled: *enabled == 1,
        power_limit_w: u32::try_from(take_varint(&mut p)?).ok()?,
        current_limit_ma: u32::try_from(take_varint(&mut p)?).ok()?,
        refresh_delay_s: u16::try_from(take_varint(&mut p)?).ok()?,
        fallback: u8::try_from(take_varint(&mut p)?).ok()?,
        rise_filter_s: u16::try_from(take_varint(&mut p)?).ok()?,
    };
    let [enabled @ (0 | 1), reference @ (0 | 1), rest @ ..] = p else {
        return None;
    };
    p = rest;
    let solar = SolarFields {
        enabled: *enabled == 1,
        reference: *reference,
        accepted_w: u32::try_from(take_varint(&mut p)?).ok()?,
        hold_s: u16::try_from(take_varint(&mut p)?).ok()?,
        battery: u8::try_from(take_varint(&mut p)?).ok()?,
    };
    p.is_empty().then_some(InstallerFields {
        max_ma,
        settings: SettingsFields { shedding, solar },
    })
}

fn installer_value(bytes: &[u8]) -> Option<u32> {
    installer_fields(bytes).map(|i| i.max_ma)
}

fn user_value(bytes: &[u8]) -> Option<UserSettings> {
    user_fields(bytes).map(|(settings, ..)| settings)
}

/// Entry 3 of the user record, set: the only entry that this model writes after the fixed part.
const STARTED: [u8; 4] = [3, 1, 0, 1];

/// The settings, the number of the schedule and the start of a user record (this model has no session limit).
/// Mode Scheduled without a schedule that is on is no record.
fn user_fields(bytes: &[u8]) -> Option<(UserSettings, usize, bool)> {
    let mut p = payload(1, bytes)?;
    let mode = match take_varint(&mut p)? {
        0 => Mode::Normal,
        1 => Mode::Off,
        2 => Mode::Solar,
        3 => Mode::Scheduled,
        _ => return None,
    };
    let permanent = take_varint(&mut p).filter(|ma| limit_ok(*ma))?;
    let (&tag, rest) = p.split_first()?;
    p = rest;
    let temporary = match tag {
        0 => None,
        1 => {
            let limit = take_varint(&mut p).filter(|ma| limit_ok(*ma))?;
            let set_at = take_varint(&mut p).filter(|s| *s >= BUILD_S)?;
            let until = take_varint(&mut p)?;
            let d = until.checked_sub(set_at)?;
            if !(60..=86_400).contains(&d) {
                return None;
            }
            Some(TemporarySetting {
                limit_ma: limit as u32,
                set_at_unix_s: set_at,
                until_unix_s: until,
            })
        }
        _ => return None,
    };
    // The 0 is no session limit.
    let [0, rest @ ..] = p else {
        return None;
    };
    let (rest, start) = match rest.strip_suffix(&STARTED) {
        Some(fixed) => (fixed, true),
        None => (rest, false),
    };
    let number = (0..SCHEDULES).find(|i| common::schedule_payload(&schedule(*i)) == rest)?;
    if mode == Mode::Scheduled && !schedule(number).enabled {
        return None;
    }
    let settings = UserSettings {
        mode,
        permanent_ma: permanent as u32,
        temporary,
    };
    Some((settings, number, start))
}

/// INV9: a whole user record in mode Scheduled has a schedule that is on. A torn one has no check.
fn assert_no_pair(flash: &Flash) {
    let Some(bytes) = flash.get(&1) else { return };
    if let Some([SCHEDULED, ..]) = payload(1, bytes) {
        assert!(user_fields(bytes).is_some(), "a pair in flash: {bytes:?}");
    }
}

/// The hostname (second field) of a system record.
fn system_hostname(bytes: &[u8]) -> Option<String> {
    let mut p = payload(3, bytes)?;
    take_varint(&mut p)?;
    let len = usize::try_from(take_varint(&mut p)?).ok()?;
    let host = p.get(..len)?;
    String::from_utf8(host.to_vec()).ok()
}

/// Grid power, current L1, L2, L3, voltage, dynamic power limit.
type MqttTopics = [String; 6];

/// Broker host and topics of an MQTT record.
fn mqtt_record(bytes: &[u8]) -> Option<(String, MqttTopics)> {
    fn string(p: &mut &[u8]) -> Option<String> {
        let len = usize::try_from(take_varint(p)?).ok()?;
        let (s, rest) = (p.get(..len)?, p.get(len..)?);
        *p = rest;
        String::from_utf8(s.to_vec()).ok()
    }
    let host = mqtt_host(bytes)?;
    let mut p = payload(7, bytes)?.get(1..)?; // enabled
    string(&mut p)?; // host
    take_varint(&mut p)?; // port
    take_varint(&mut p)?; // protocol
    for _ in 0..4 {
        string(&mut p)?; // client id, user, password, base topic
    }
    let mut topics = MqttTopics::default();
    for t in topics.iter_mut().take(5) {
        *t = string(&mut p)?;
    }
    p = p.get(1..)?; // use_retained
    topics[5] = string(&mut p)?;
    Some((host, topics))
}

fn topics_of(t: &MqttMeasurements) -> MqttTopics {
    [
        &t.grid_power_topic,
        &t.grid_current_l1_topic,
        &t.grid_current_l2_topic,
        &t.grid_current_l3_topic,
        &t.grid_voltage_topic,
        &t.grid_power_limit_topic,
    ]
    .map(|t| t.as_str().to_string())
}

fn credentials_valid(bytes: &[u8]) -> Option<()> {
    let (&alg, mut rest) = payload(4, bytes)?.split_first()?;
    let it = take_varint(&mut rest)?;
    (alg == 1 && (1_000..=100_000).contains(&it) && rest.len() == 48).then_some(())
}

fn clamp(ma: u32, max_ma: u32) -> u32 {
    ma.clamp(6_000, max_ma.max(6_000))
}

/// Flash invariant after every step: an installer record never exists without a
/// credentials record (commissioning needs a claim; a reset erases credentials last), except
/// from a reset that began with the credentials lost: it erases the installer record last.
fn check_flash(flash: &Flash, allowed: &Allowed) {
    let without_credentials = flash.contains_key(&2) && !flash.contains_key(&4);
    assert!(
        !without_credentials || allowed.lost_credentials_reset,
        "installer without credentials: {flash:?}"
    );
}

// ---- system under test ----

/// Values the oracle accepts in flash, gathered from what the manager reported or what
/// Nova staged and observed.
#[derive(Default)]
struct Allowed {
    /// Installer maxima that completed as `InstallerStored` (or were there at start).
    installer_stored: BTreeSet<u32>,
    /// Installer maxima staged and accepted for staging.
    installer_staged: BTreeSet<u32>,
    /// Live charger settings observed by the manager.
    settings_seen: Vec<UserSettings>,
    /// User records written so far (or there at start): limits a mode-only write keeps.
    users_written: Vec<UserSettings>,
    hosts: BTreeSet<String>,
    /// Energy records whose write started (or were there at start).
    energy_written: BTreeSet<EnergyValue>,
    /// Broker host and topics of the MQTT records staged (or there at start).
    mqtt_records: BTreeSet<(String, MqttTopics)>,
    /// The last factory reset began in "recovery required".
    lost_credentials_reset: bool,
}

struct Sim {
    flash: Flash,
    m: ConfigManager,
    ch: Charger,
    now: u64,
    failing: BTreeSet<u8>,
    in_flight: Option<Op>,
    /// The operation in flight is the Off write of a factory reset.
    in_flight_reset_off: bool,
    /// A factory reset stored its Off user record.
    reset_off_done: bool,
    /// Erases of the running factory reset that succeeded, and the order they follow.
    erased_ok: usize,
    erase_order: &'static [RecordKey],
    /// Core 1's counters of this boot.
    core1: Core1,
    /// The image was marked in this boot.
    marked: bool,
    /// The installer record at boot.
    installer_at_boot: Parsed<InstallerFields>,
    /// The shedding and solar settings that must be in force, and the ones a store staged.
    settings: SettingsFields,
    settings_staged: Option<SettingsFields>,
    /// The number of the schedule in force.
    schedule: usize,
    /// Core 1 publishes mode Scheduled in the place of the charger's.
    scheduled: bool,
    /// The start that core 1 publishes.
    start: bool,
}

fn boot(flash: Flash, now: u64, allowed: &mut Allowed) -> Sim {
    let keys: Vec<(RecordKey, &[u8])> = flash
        .iter()
        .filter_map(|(k, b)| Some((RecordKey::from_u8(*k)?, b.as_slice())))
        .collect();
    let m = ConfigManager::load(&keys, [0; 3]);
    let mut ch = Charger::new(m.charger_config(), m.boot_settings());
    ch.handle_tick(now);
    check_boot(&flash, &m, &ch, now, allowed);
    // I4: the start of the last completed write.
    let (schedule, start) = match parse(&flash, 1, user_fields) {
        Parsed::Valid((u, number, start)) => {
            allowed.users_written.push(u);
            (number, start)
        }
        _ => (0, false),
    };
    assert_eq!(m.boot_start_given(), start);
    let installer_at_boot = parse(&flash, 2, installer_fields);
    let settings = match installer_at_boot {
        Parsed::Valid(i) => i.settings,
        Parsed::Unreadable => SettingsFields::LOST,
        Parsed::Absent => SettingsFields::NEVER_SET,
    };
    assert_eq!(SettingsFields::of(&m), settings);
    assert_eq!(
        m.installer_phases_defaulted(),
        installer_at_boot == Parsed::Unreadable
    );
    Sim {
        installer_at_boot,
        settings,
        settings_staged: None,
        flash,
        m,
        ch,
        now,
        failing: BTreeSet::new(),
        in_flight: None,
        in_flight_reset_off: false,
        reset_off_done: false,
        erased_ok: 0,
        erase_order: &RESET_ORDER,
        core1: Core1::default(),
        marked: false,
        schedule,
        scheduled: false,
        start,
    }
}

/// What a boot from `flash` must give (design D4, then the charger clamp); the stored
/// installer value must be one that completed as stored, or was written by a cut.
fn check_boot(flash: &Flash, m: &ConfigManager, ch: &Charger, now: u64, allowed: &Allowed) {
    check_flash(flash, allowed);
    assert_no_pair(flash);
    let installer = parse(flash, 2, installer_value);
    let user = parse(flash, 1, user_fields);
    if let Parsed::Valid(ma) = installer {
        assert!(
            allowed.installer_stored.contains(&ma),
            "stored installer {ma} never completed"
        );
    }
    let max_ma = match installer {
        Parsed::Valid(ma) => ma,
        _ => 0,
    };
    let mut expect = match (user, installer) {
        (Parsed::Valid((u, ..)), _) => u,
        (Parsed::Absent, Parsed::Absent) => UserSettings {
            mode: Mode::Normal,
            permanent_ma: 6_000,
            temporary: None,
        },
        _ => UserSettings {
            mode: Mode::Off,
            permanent_ma: 6_000,
            temporary: None,
        },
    };
    expect.permanent_ma = clamp(expect.permanent_ma, max_ma);
    if let Some(t) = expect.temporary.as_mut() {
        t.limit_ma = clamp(t.limit_ma, max_ma);
    }
    // Charge-control D7: a restored raising limit (clamped temporary above the clamped permanent
    // limit) is dropped at the restart.
    if expect
        .temporary
        .is_some_and(|t| t.limit_ma > expect.permanent_ma)
    {
        expect.temporary = None;
    }
    let st = ch.state(now);
    assert_eq!(st.settings, expect, "flash {flash:?}");
    let number = match user {
        Parsed::Valid((_, number, _)) => number,
        _ => 0,
    };
    assert_eq!(Some(*m.schedule()), schedule(number).value());
    assert_eq!(ch.config().installer_max_ma, max_ma);
    if st.settings.mode != Mode::Off {
        let fresh = user == Parsed::Absent && installer == Parsed::Absent;
        assert!(
            matches!(user, Parsed::Valid(_)) || fresh,
            "{:?} from {user:?}",
            st.settings.mode
        );
    }
    assert!(st.user_limit_ma <= max_ma.max(6_000));
    assert!(st.permitted_ma <= max_ma.max(6_000));
    if max_ma == 0 {
        assert!(st.closed.contains(Gate::InstallerConfigInvalid));
    }
    let present = installer != Parsed::Absent;
    let pin = match (parse(flash, 4, credentials_valid), present) {
        (Parsed::Valid(()), _) => PinStatus::Claimed,
        (Parsed::Absent, false) => PinStatus::Unclaimed,
        _ => PinStatus::RecoveryRequired,
    };
    assert_eq!(m.pin_status(), pin);
    assert_eq!(m.is_commissioned(), present);
    match parse(flash, 3, system_hostname) {
        Parsed::Valid(h) => {
            assert!(allowed.hosts.contains(&h), "host {h}");
            assert_eq!(m.system().hostname.as_str(), h);
        }
        _ => assert_eq!(m.system().hostname.as_str(), "nova-000000"),
    }
    // The MQTT settings: exactly a record that was written, else disabled with the warning
    // when unreadable.
    let mqtt = m.mqtt();
    match parse(flash, 7, mqtt_record) {
        Parsed::Valid(r) => {
            assert!(
                allowed.mqtt_records.contains(&r),
                "MQTT record {r:?} never staged"
            );
            assert_eq!(
                (mqtt.host.as_str(), topics_of(&m.mqtt().measurements)),
                (&*r.0, r.1)
            );
            assert!(!m.warnings().mqtt_config_unreadable);
        }
        other => {
            assert!(!mqtt.enabled && mqtt.host.is_empty() && !mqtt.password_set());
            assert_eq!(topics_of(&m.mqtt().measurements), MqttTopics::default());
            assert_eq!(
                m.warnings().mqtt_config_unreadable,
                other == Parsed::Unreadable
            );
        }
    }
    // The meter: exactly a record that was written, else 0 (with the warning when unreadable).
    let meter = m.energy_meter();
    let unreadable = m.warnings().energy_meter_unreadable;
    match parse(flash, 6, energy_value) {
        Parsed::Valid(e) => {
            assert!(
                allowed.energy_written.contains(&e),
                "meter {e:?} never written"
            );
            assert_eq!((meter.total_wh(), meter.session_open()), (e.0 / 1000, e.3));
            assert!(!unreadable);
        }
        Parsed::Unreadable => assert!(meter.total_wh() == 0 && unreadable),
        Parsed::Absent => assert!(meter.total_wh() == 0 && !unreadable),
    }
}

fn op_kind(op: &Op) -> &'static str {
    match op {
        Op::Write { key, bytes } => match key {
            RecordKey::User if user_fields(bytes).is_some_and(|(_, number, _)| number > 0) => {
                "write user with a schedule"
            }
            RecordKey::User => "write user",
            RecordKey::Installer
                if installer_fields(bytes)
                    .is_some_and(|i| i.settings.solar != SolarFields::DEFAULT) =>
            {
                "write installer with solar"
            }
            RecordKey::Installer => "write installer",
            RecordKey::System => "write system",
            RecordKey::Credentials => "write credentials",
            RecordKey::Provisioning => "write provisioning",
            RecordKey::Energy => "write energy",
            RecordKey::Mqtt => "write mqtt",
            RecordKey::Vehicle => "write vehicle",
            RecordKey::Rfid => "write rfid",
            RecordKey::InputToken => "write input token",
        },
        Op::Erase { key } => match key {
            RecordKey::User => "erase user",
            RecordKey::Installer => "erase installer",
            RecordKey::System => "erase system",
            RecordKey::Credentials => "erase credentials",
            RecordKey::Provisioning => "erase provisioning",
            RecordKey::Energy => "erase energy",
            RecordKey::Mqtt => "erase mqtt",
            RecordKey::Vehicle => "erase vehicle",
            RecordKey::Rfid => "erase rfid",
            RecordKey::InputToken => "erase input token",
        },
    }
}

impl Sim {
    fn apply_to_flash(&mut self, op: &Op, torn: bool) {
        let key = op.key() as u8;
        match op {
            Op::Write { bytes, .. } => {
                let mut b = bytes.to_vec();
                if torn {
                    b.truncate(b.len() / 2 + 1);
                }
                self.flash.insert(key, b);
            }
            Op::Erase { .. } if torn => {
                if let Some(b) = self.flash.get_mut(&key) {
                    b.truncate(b.len() / 2);
                }
            }
            Op::Erase { .. } => {
                self.flash.remove(&key);
            }
        }
    }

    /// The installer applier (`m1-api-v1` D3) and the oracle's record of verdicts.
    fn deliver(&mut self, c: Completion, allowed: &mut Allowed) {
        match c {
            Completion::InstallerStored {
                max_ma,
                phases,
                commissioning,
                ..
            } => {
                allowed.installer_stored.insert(max_ma);
                self.ch.set_installer(self.now, max_ma, phases);
                if commissioning {
                    let cmd = Command::SetPermanentLimit { limit_ma: max_ma };
                    assert!(self.ch.command(self.now, cmd).is_ok());
                }
            }
            Completion::InstallerUnsaved { max_ma, phases, .. } => {
                self.ch.set_installer(self.now, max_ma, phases)
            }
            Completion::SheddingStored | Completion::SolarStored => {
                assert!(!self.m.is_resetting(), "settings applied during a reset");
                self.settings = self.settings_staged.take().expect("one completion per job");
                // The write carried the accepted maximum: nothing is left unsaved.
                assert!(!self.m.warnings().installer_not_saved);
                allowed
                    .installer_stored
                    .insert(self.m.accepted_installer_max_ma());
            }
            Completion::SheddingRefused | Completion::SolarRefused => {
                assert!(
                    self.settings_staged.take().is_some(),
                    "one completion per job"
                );
            }
            Completion::MqttStored => {
                assert!(
                    !self.m.is_resetting(),
                    "MQTT settings applied during a reset"
                );
            }
            _ => {}
        }
    }

    /// The settings that core 1 publishes.
    fn published(&self) -> UserSettings {
        let settings = self.ch.state(self.now).settings;
        if !self.scheduled {
            return settings;
        }
        UserSettings {
            mode: Mode::Scheduled,
            ..settings
        }
    }

    fn observe(&mut self, allowed: &mut Allowed) {
        let s = self.published();
        if !allowed.settings_seen.contains(&s) {
            allowed.settings_seen.push(s);
        }
        self.m.observe_user(self.now, &s, None, self.start);
        // Ignored while a factory reset runs; a snapshot seen twice is stale, also harmless.
        let _ = self
            .m
            .observe_energy(self.now, self.now, &self.core1.c.clone(), None);
    }

    /// Oracle on an operation when it starts.
    fn check_started(&self, op: &Op, allowed: &mut Allowed) {
        let Op::Write { key, bytes } = op else {
            assert!(self.m.is_resetting(), "erase outside a reset");
            // Off first, then `RESET_ORDER`, a failed step retried before the next one.
            assert!(self.reset_off_done, "erase before the Off is stored");
            assert_eq!(
                Some(&op.key()),
                self.erase_order.get(self.erased_ok),
                "erase order"
            );
            return;
        };
        match key {
            RecordKey::Installer => {
                let ma = installer_value(bytes).expect("valid installer record");
                assert!(allowed.installer_staged.contains(&ma), "{ma} never staged");
                let i = installer_fields(bytes).expect("valid installer record");
                if i.settings != self.settings {
                    assert_eq!(
                        Some(i.settings),
                        self.settings_staged,
                        "settings overwritten"
                    );
                    assert_eq!(ma, self.m.accepted_installer_max_ma());
                    assert!(
                        !self.m.installer_phases_defaulted(),
                        "over a count never chosen"
                    );
                }
                assert!(
                    self.marked || self.installer_at_boot != Parsed::Unreadable,
                    "written over an unreadable record before the mark"
                );
            }
            RecordKey::User => {
                let (u, number, start) = user_fields(bytes).expect("valid user record, no pair");
                assert_eq!(number, self.schedule, "schedule");
                // A factory reset carries none.
                assert_eq!(start, self.start && !self.m.is_resetting(), "start");
                // Mode Scheduled is written as Off when the schedule beside it is not on.
                let reduced = u.mode == Mode::Off && !schedule(number).enabled;
                let from =
                    |s: &UserSettings| s.mode == u.mode || (reduced && s.mode == Mode::Scheduled);
                let seen_mode = allowed.settings_seen.iter().any(from);
                let live = allowed.settings_seen.iter().any(|s| {
                    from(s) && s.permanent_ma == u.permanent_ma && s.temporary == u.temporary
                });
                let kept_limits = seen_mode
                    && allowed
                        .users_written
                        .iter()
                        .any(|w| w.permanent_ma == u.permanent_ma && w.temporary == u.temporary);
                let commissioning = seen_mode
                    && u.temporary.is_none()
                    && allowed.installer_staged.contains(&u.permanent_ma);
                let reset_off = u.mode == Mode::Off
                    && self.m.is_resetting()
                    && allowed
                        .settings_seen
                        .iter()
                        .any(|s| s.permanent_ma == u.permanent_ma && s.temporary == u.temporary);
                assert!(
                    live || kept_limits || commissioning || reset_off,
                    "user record {u:?} invented"
                );
            }
            RecordKey::System => {
                let h = system_hostname(bytes).expect("valid system record");
                assert!(allowed.hosts.contains(&h));
            }
            RecordKey::Credentials => {
                assert!(credentials_valid(bytes).is_some());
            }
            // This model never stages it (tests/provisioning.rs covers the record).
            RecordKey::Provisioning => panic!("provisioning is never staged here"),
            // Nor this one (tests/vehicle.rs).
            RecordKey::Vehicle => panic!("the vehicle topics are never staged here"),
            // Nor this one (tests/rfid.rs).
            RecordKey::Rfid => panic!("badges are never staged here"),
            // Nor this one (tests/input_token.rs).
            RecordKey::InputToken => panic!("the input token is never staged here"),
            RecordKey::Mqtt => {
                assert!(self.marked, "MQTT store before the image mark");
                assert!(!self.m.is_resetting(), "MQTT store during a factory reset");
                let r = mqtt_record(bytes).expect("valid MQTT record");
                assert!(allowed.mqtt_records.contains(&r), "{r:?} never staged");
            }
            RecordKey::Energy => {
                assert!(self.marked, "meter store before the image mark");
                assert!(!self.m.is_resetting(), "meter store during a factory reset");
                let e = energy_value(bytes).expect("valid energy record");
                allowed.energy_written.insert(e);
            }
        }
    }

    /// The lazy flash writer: completes at most `budget` operations and leaves the next
    /// one started. Returns true when a factory reset completed (Nova restarts).
    fn write(&mut self, mut budget: usize, allowed: &mut Allowed) -> bool {
        self.observe(allowed);
        loop {
            if self.in_flight.is_none() {
                match self.m.poll_write(self.now) {
                    Some(Step::History(op)) => panic!("no history here: {op:?}"),
                    Some(Step::Certificate(op)) => panic!("no certificate here: {op:?}"),
                    None => break,
                    Some(Step::Report(c)) => {
                        self.deliver(c, allowed);
                        continue;
                    }
                    Some(Step::Run(op)) => {
                        self.check_started(&op, allowed);
                        self.in_flight_reset_off = self.m.is_resetting()
                            && op.key() == RecordKey::User
                            && matches!(op, Op::Write { .. });
                        self.in_flight = Some(op);
                    }
                }
            }
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(op) = self.in_flight.take() else {
                break;
            };
            let ok = !self.failing.contains(&(op.key() as u8));
            if ok && matches!(op, Op::Erase { .. }) {
                self.erased_ok += 1;
            }
            if ok {
                self.apply_to_flash(&op, false);
                if let Op::Write {
                    key: RecordKey::User,
                    bytes,
                } = &op
                {
                    allowed.users_written.extend(user_value(bytes));
                    self.reset_off_done |= self.in_flight_reset_off;
                }
            }
            check_flash(&self.flash, allowed);
            if let Some(c) = self.m.done(self.now, op.key(), OpResult::unlatched(ok)) {
                // A settings write that ends after a factory reset began is refused, yet its
                // record is in flash, with the accepted maximum (which may never have been
                // saved before).
                let refused = matches!(c, Completion::SheddingRefused | Completion::SolarRefused);
                if let (true, true, Op::Write { bytes, .. }) = (ok, refused, &op) {
                    assert!(self.m.is_resetting(), "a stored write refused");
                    allowed.installer_stored.extend(installer_value(bytes));
                }
                self.deliver(c, allowed);
            }
            self.observe(allowed);
        }
        check_flash(&self.flash, allowed);
        assert_eq!(SettingsFields::of(&self.m), self.settings);
        assert!(!(self.m.is_commissioned() && self.m.pin_status() == PinStatus::Unclaimed));
        let complete = self.m.reset_complete();
        allowed.lost_credentials_reset &= !complete;
        complete
    }

    fn advance(&mut self, ms: u64, mut budget: usize, allowed: &mut Allowed) -> bool {
        let end = self.now + ms;
        while self.now < end {
            let step = 500.min(end - self.now);
            self.now += step;
            if self.core1.c.presence == Some(true) {
                self.core1.count(step, POWER_UW);
            }
            self.ch.handle_tick(self.now);
            let used = budget.min(1);
            budget -= used;
            if self.write(used, allowed) {
                return true;
            }
        }
        self.write(0, allowed)
    }

    /// Power cut: the operation in flight (or the one about to start) completes, is
    /// dropped or is torn; everything else pending is lost. Returns the cut operation.
    fn power_cut(mut self, outcome: Outcome, allowed: &mut Allowed) -> (Sim, Option<Op>) {
        if self.in_flight.is_none() {
            self.write(0, allowed);
        }
        let cut = self.in_flight.take();
        let mut off_done = self.reset_off_done;
        if let Some(op) = &cut {
            off_done |= outcome == Outcome::Completes && self.in_flight_reset_off;
            match outcome {
                Outcome::Completes => {
                    self.apply_to_flash(op, false);
                    if let Op::Write { key, bytes } = op {
                        match key {
                            RecordKey::Installer => {
                                allowed.installer_stored.extend(installer_value(bytes))
                            }
                            RecordKey::User => allowed.users_written.extend(user_value(bytes)),
                            _ => {}
                        }
                    }
                }
                Outcome::Dropped => {}
                Outcome::Torn => self.apply_to_flash(op, true),
            }
        }
        let now = self.now;
        let sim = boot(self.flash, now, allowed);
        // Design D8: once the reset stored Off, a restart never runs Normal on a
        // commissioned unit.
        if off_done && sim.m.accepted_installer_max_ma() > 0 {
            assert_eq!(
                sim.ch.state(now).settings.mode,
                Mode::Off,
                "reset restarted Normal"
            );
        }
        (sim, cut)
    }

    fn command(&mut self, cmd: Command) {
        // Nova refuses user commands while a reset runs (design D8).
        if self.m.is_resetting() {
            return;
        }
        let accepted = self.ch.command(self.now, cmd).is_ok();
        match cmd {
            // Published even if the charger refuses it.
            Command::SetMode(Mode::Scheduled) => self.scheduled = true,
            Command::SetMode(_) if accepted => self.scheduled = false,
            _ => {}
        }
    }
}

fn pin(byte: u8) -> Credentials {
    Credentials {
        installer_pin: PinRecord {
            alg: 1,
            iterations: 10_000,
            salt: [byte; 16],
            hash: [byte; 32],
        },
        open_pages: Pages::DEFAULT,
    }
}

fn mqtt_input() -> MqttInput<'static> {
    let f = common::MqttFields::BASIC;
    MqttInput {
        enabled: f.enabled,
        host: f.host,
        port: u32::from(f.port),
        protocol: "5",
        client_id: f.client_id,
        user: f.user,
        password: f.password,
        base_topic: f.base_topic,
        tls: false,
        home_assistant: false,
        accept_commands: false,
        measurements: MqttMeasurementsInput {
            grid_power_topic: f.topics[0],
            grid_current_l1_topic: f.topics[1],
            grid_current_l2_topic: f.topics[2],
            grid_current_l3_topic: f.topics[3],
            grid_voltage_topic: f.topics[4],
            use_retained: f.use_retained,
            grid_power_limit_topic: f.limit_topic,
            ..MqttMeasurementsInput::default()
        },
    }
}

fn start_flash(start: u8) -> Flash {
    let mut flash = Flash::new();
    if start >= 1 {
        flash.insert(4, common::credentials_bytes(1, 2));
    }
    if start >= 2 {
        flash.insert(1, common::user_bytes(false, 16_000, None));
        flash.insert(2, common::installer_bytes(32_000));
    }
    if start >= 3 {
        let limit = SheddingFields {
            power_limit_w: 9_000,
            ..SheddingFields::LOST
        };
        flash.insert(2, common::installer_shedding_bytes(32_000, 1, &limit));
        flash.insert(6, common::energy_bytes(1_235_000_000, 0, 0, true, false));
        flash.insert(7, common::mqtt_bytes(&common::MqttFields::BASIC));
        if start >= 4 {
            let solar = SolarFields {
                enabled: true,
                ..SolarFields::DEFAULT
            };
            flash.insert(1, common::user_mode_bytes(2, 16_000, None));
            flash.insert(2, common::installer_solar_bytes(32_000, 1, &limit, &solar));
        }
        if start >= 5 {
            let bytes = common::user_schedule_bytes(SCHEDULED, 16_000, None, &schedule(2));
            flash.insert(1, bytes);
        }
    }
    flash
}

type Coverage = BTreeMap<(&'static str, Outcome), u32>;

fn run_case(start: u8, actions: &[Action], coverage: &RefCell<Coverage>) {
    let mut allowed = Allowed::default();
    allowed.installer_stored.insert(32_000);
    allowed.installer_staged.insert(32_000);
    allowed
        .energy_written
        .insert((1_235_000_000, 0, 0, true, false));
    let basic = common::MqttFields::BASIC;
    let mut topics = MqttTopics::default();
    for (t, basic) in topics.iter_mut().zip(basic.topics) {
        *t = basic.to_string();
    }
    allowed
        .mqtt_records
        .insert((basic.host.to_string(), topics));
    let mut sim = boot(start_flash(start), 0, &mut allowed);
    for a in actions {
        let restart = match *a {
            Action::Mode(mode) => {
                sim.command(Command::SetMode(mode));
                sim.write(0, &mut allowed)
            }
            Action::Permanent(ma) => {
                sim.command(Command::SetPermanentLimit { limit_ma: ma });
                sim.write(0, &mut allowed)
            }
            Action::Temporary(ma, d) => {
                sim.command(Command::SetTemporaryLimit {
                    limit_ma: ma,
                    duration_s: d,
                });
                sim.write(0, &mut allowed)
            }
            Action::ClearTemporary => {
                sim.command(Command::ClearTemporaryLimit);
                sim.write(0, &mut allowed)
            }
            Action::Installer(ma) => {
                if sim.m.stage_installer(sim.now, ma, 1).is_ok() {
                    allowed.installer_staged.insert(ma);
                }
                sim.write(0, &mut allowed)
            }
            Action::System(i) => {
                let input = SystemInput {
                    nominal_voltage_mv: 230_000,
                    hostname: HOSTS[i],
                    wifi_ssid: "",
                    wifi_psk: "",
                    sntp_server: "",
                    extra_host_names: &[],
                };
                if let Ok(s) = validate_system(&input) {
                    if sim.m.stage_system(s).is_ok() {
                        allowed.hosts.insert(HOSTS[i].to_string());
                    }
                }
                sim.write(0, &mut allowed)
            }
            Action::Clock(unix_s) => {
                sim.ch.set_wall_clock(sim.now, unix_s);
                sim.write(0, &mut allowed)
            }
            Action::Pin(b) => {
                let _ = sim.m.stage_credentials(pin(b));
                sim.write(0, &mut allowed)
            }
            Action::FactoryReset => {
                // The API applies Off, then starts the reset (design D8).
                let _ = sim.ch.command(sim.now, Command::SetMode(Mode::Off));
                sim.scheduled = false;
                sim.schedule = 0;
                if !sim.m.is_resetting() {
                    sim.erased_ok = 0;
                    let lost = sim.m.pin_status() == PinStatus::RecoveryRequired;
                    allowed.lost_credentials_reset = lost;
                    sim.erase_order = if lost {
                        &LOST_CREDENTIALS_RESET_ORDER
                    } else {
                        &RESET_ORDER
                    };
                }
                sim.m.factory_reset(sim.now);
                sim.write(0, &mut allowed)
            }
            Action::Fail(mask) => {
                sim.failing = (1u8..=7).filter(|k| mask & (1 << k) != 0).collect();
                false
            }
            Action::Mark => {
                sim.marked = true;
                sim.m.image_confirmed();
                sim.write(0, &mut allowed)
            }
            Action::Reading(vehicle) => {
                sim.now += 1;
                sim.core1.reading(sim.now, vehicle);
                sim.write(0, &mut allowed)
            }
            Action::EnergyReset => {
                let _ = sim.m.stage_energy_reset();
                sim.write(0, &mut allowed)
            }
            Action::EnergyImport(wh) => {
                // `$GU` answered just before the last status reading.
                let at = sim.core1.c.reading_at_ms.unwrap_or(0).saturating_sub(1);
                let _ = sim.m.stage_energy_import(wh, wh, at);
                sim.write(0, &mut allowed)
            }
            Action::Mqtt(i) => {
                let input = MqttInput {
                    host: HOSTS[i],
                    ..mqtt_input()
                };
                if let Ok(s) = validate_mqtt(&input, [0; 3]) {
                    let topics = topics_of(&sim.m.mqtt().measurements);
                    if sim.m.stage_mqtt_connection(s).is_ok() {
                        allowed.mqtt_records.insert((HOSTS[i].to_string(), topics));
                    }
                }
                sim.write(0, &mut allowed)
            }
            Action::Measurements(i) => {
                let (power, limit) = METERS[i];
                let mut input = mqtt_input();
                input.measurements.grid_power_topic = power;
                input.measurements.grid_power_limit_topic = limit;
                let s = validate_mqtt(&input, [0; 3]).expect("valid").measurements;
                let topics = topics_of(&s);
                let host = sim.m.mqtt().host.as_str().to_string();
                if sim.m.stage_mqtt_measurements(s).is_ok() {
                    allowed.mqtt_records.insert((host, topics));
                }
                sim.write(0, &mut allowed)
            }
            Action::Shedding(w) => {
                let s = validate_shedding(&SheddingInput {
                    enabled: w > 0,
                    power_limit_w: (w > 0).then_some(w),
                    current_limit_ma: None,
                    refresh_delay_s: 60,
                    fallback: "stop",
                    rise_filter_s: 60,
                })
                .expect("valid");
                if sim.m.stage_shedding(s).is_ok() {
                    assert!(sim.marked && sim.settings_staged.is_none());
                    sim.settings_staged = Some(SettingsFields {
                        shedding: s.into(),
                        ..sim.settings
                    });
                }
                sim.write(0, &mut allowed)
            }
            Action::Solar(enabled, hold_s, refresh_delay_s) => {
                let update = validate_solar(&SolarInput {
                    enabled,
                    reference: "grid",
                    accepted_grid_power_w: 0,
                    hold_s,
                    battery: "none",
                    refresh_delay_s,
                })
                .expect("valid");
                sim.observe(&mut allowed);
                let mode = sim.published().mode;
                match sim.m.stage_solar(update) {
                    Ok(()) => {
                        assert!(sim.marked && sim.settings_staged.is_none());
                        assert!(enabled || mode != Mode::Solar, "turned off in mode Solar");
                        sim.settings_staged = Some(SettingsFields {
                            shedding: SheddingFields {
                                refresh_delay_s: update.refresh_delay_s,
                                ..sim.settings.shedding
                            },
                            solar: update.settings.into(),
                        });
                    }
                    Err(e) => {
                        let mode_active = e == StageError::SolarModeActive;
                        assert!(!mode_active || (!enabled && mode == Mode::Solar));
                    }
                }
                sim.write(0, &mut allowed)
            }
            Action::Schedule(number) => {
                sim.observe(&mut allowed);
                let s = schedule(number).value().expect("fits");
                let active = !s.enabled && sim.published().mode == Mode::Scheduled;
                match sim.m.set_schedule(sim.now, &s) {
                    Ok(()) => {
                        assert!(!active, "turned off in mode Scheduled");
                        sim.schedule = number;
                    }
                    Err(ScheduleError::ScheduledModeActive) => assert!(active),
                    Err(e) => assert!(sim.m.is_resetting(), "{e:?}"),
                }
                sim.write(0, &mut allowed)
            }
            Action::Start(start) => {
                if !sim.m.is_resetting() {
                    sim.start = start;
                }
                sim.write(0, &mut allowed)
            }
            Action::RestartWaits(ms) => {
                sim.m.restart_allows_user_write(Some(sim.now + ms));
                sim.write(0, &mut allowed)
            }
            Action::Flush(n) => sim.write(n, &mut allowed),
            Action::Advance(ms, n) => sim.advance(ms, n, &mut allowed),
            Action::PowerCut(outcome) => {
                let stored_start = stored_start(&sim.flash);
                let (next, cut) = sim.power_cut(outcome, &mut allowed);
                sim = next;
                if let Some(op) = cut {
                    if op_start(&op).is_some_and(|start| start != stored_start) {
                        *coverage
                            .borrow_mut()
                            .entry(("write a change of start", outcome))
                            .or_default() += 1;
                    }
                    *coverage
                        .borrow_mut()
                        .entry((op_kind(&op), outcome))
                        .or_default() += 1;
                }
                false
            }
        };
        if restart {
            // Factory reset done: the firmware restarts, with no meter left (spec "Meter
            // erased by the reset").
            assert!(!sim.flash.contains_key(&6), "meter kept by a factory reset");
            assert!(!sim.flash.contains_key(&7), "MQTT kept by a factory reset");
            let now = sim.now;
            sim = boot(sim.flash, now, &mut allowed);
            assert_eq!(sim.m.energy_meter().total_wh(), 0);
            assert!(!sim.m.warnings().energy_meter_unreadable);
        }
    }
    // Once writes succeed again, the start in force reaches the flash.
    sim.failing.clear();
    if !sim.m.is_resetting() && !sim.advance(40_000, 100, &mut allowed) {
        assert_eq!(stored_start(&sim.flash), sim.start, "{:?}", sim.flash);
    }
    // A final cut checks the state the sequence left.
    let _ = sim.power_cut(Outcome::Dropped, &mut allowed);
}

fn stored_start(flash: &Flash) -> bool {
    matches!(parse(flash, 1, user_fields), Parsed::Valid((.., true)))
}

/// The start that a write of the user record holds.
fn op_start(op: &Op) -> Option<bool> {
    match op {
        Op::Write {
            key: RecordKey::User,
            bytes,
        } => user_fields(bytes).map(|(.., start)| start),
        _ => None,
    }
}

/// A case the random one found: a decrease that was never saved (the installer write failed)
/// goes to flash with a shedding write that ends after a factory reset began.
#[test]
fn scenario_shedding_write_ending_during_a_reset() {
    let actions = [
        Action::Fail(1 << 2),
        Action::Mark,
        Action::Installer(6_000),
        Action::Flush(1),
        Action::Shedding(0),
        Action::FactoryReset,
        Action::Fail(1 << 6),
        Action::Flush(1),
    ];
    run_case(3, &actions, &RefCell::new(Coverage::new()));
}

#[test]
fn scenario_random_power_cuts() {
    let coverage = RefCell::new(Coverage::new());
    let mut runner = TestRunner::new(Config {
        cases: CASES,
        ..Config::default()
    });
    let strategy = (0u8..=5, prop::collection::vec(action(), 1..40));
    runner
        .run(&strategy, |(start, actions)| {
            run_case(start, &actions, &coverage);
            Ok(())
        })
        .unwrap();
    let coverage = coverage.into_inner();
    eprintln!("power cuts by in-flight operation and outcome: {coverage:?}");
    let kinds = [
        "write user",
        "write user with a schedule",
        "write a change of start",
        "write installer",
        "write installer with solar",
        "write system",
        "write credentials",
        "write energy",
        "write mqtt",
        "erase energy",
        "erase mqtt",
        "erase installer",
        "erase user",
        "erase system",
        "erase credentials",
    ];
    for kind in kinds {
        for outcome in [Outcome::Completes, Outcome::Dropped, Outcome::Torn] {
            let n = coverage.get(&(kind, outcome)).copied().unwrap_or(0);
            assert!(n >= 5, "{kind} / {outcome:?}: {n} cuts; {coverage:?}");
        }
    }
}
