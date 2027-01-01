//! Builds and reads Nova `nvs` partition images on the host (change `m1-firmware-integration`,
//! task 2.5, design D8). The records are encoded by `config` and stored through `nvs-map`'s
//! `RecordMap` on `RamFlash`, so an image is what the firmware's map accepts.
//!
//! Bench, L2 and recovery use only. Secrets (AP password, Wi-Fi passphrase, installer PIN) come
//! from stdin or a file, never from argv, and are never printed: every error names a field,
//! never a value.
// `crates/rapi/tests/unsafe_policy.rs` expects the three header lines below in the `lib.rs` of
// every workspace member, so this host tool declares `no_std` and links `std` back in.
// Cargo `[lints]` do not reach doctests (design D13).
#![doc(test(attr(forbid(unsafe_code))))]
#![no_std]

extern crate std;

use std::future::Future;
use std::pin::pin;
use std::prelude::v1::*;
use std::task::{Context, Poll, Waker};
use std::{format, vec};

use config::{
    encode, validate_ap_psk, validate_installer, validate_mqtt, validate_schedule,
    validate_session_limit, validate_shedding, validate_solar, validate_system, validate_user,
    validate_vehicle, Credentials, EnergyRecord, Installer, MqttInput, MqttMeasurementsInput,
    Pages, Provisioning, Record, RecordKey, RfidSettings, Secret, SheddingInput, SolarInput,
    SystemInput, UserRecord, VehicleInput, DEFAULT_NOMINAL_VOLTAGE_MV,
};
use evse_core::charger::{LimitValue, Mode, SessionLimit, UserSettings};
use evse_core::schedule::Schedule;
use evse_core::shedding::Settings;
use evse_core::solar::{self, Battery, Reference};
use nvs_map::{RamFlash, RecordMap, FLASH_SECTOR};

pub mod cli;
pub mod table;

/// PBKDF2 iterations of a credentials record (m1-api-v1 D11 proposal; stored per record, so
/// the device accepts any count its validator allows).
pub const PIN_ITERATIONS: u32 = api::pin::NEW_PIN_ITERATIONS;

/// The system record's inputs. Strings only: validation is `config`'s.
pub struct SystemSpec {
    pub hostname: String,
    pub wifi_ssid: String,
    pub wifi_psk: String,
    pub nominal_voltage_mv: u32,
    /// Empty disables SNTP.
    pub sntp_server: String,
}

impl SystemSpec {
    pub fn new(wifi_ssid: &str, wifi_psk: &str) -> SystemSpec {
        SystemSpec {
            hostname: "nova".into(),
            wifi_ssid: wifi_ssid.into(),
            wifi_psk: wifi_psk.into(),
            nominal_voltage_mv: DEFAULT_NOMINAL_VOLTAGE_MV,
            sntp_server: "pool.ntp.org".into(),
        }
    }
}

/// The MQTT record's inputs (m2-mqtt-client D7). Strings only: validation is `config`'s. The
/// client id and the base topic are required: the tool does not know the unit's MAC, and a
/// default shared by several units would make them take each other's session over. No `Debug`:
/// it holds the password.
pub struct MqttSpec {
    pub host: String,
    pub port: u32,
    /// `"5"` or `"3.1.1"`.
    pub protocol: String,
    pub client_id: String,
    pub user: String,
    pub password: String,
    pub base_topic: String,
    /// Grid power, current L1, L2, L3, voltage, dynamic power limit (`Quantity` order); empty =
    /// not subscribed.
    pub topics: [String; config::MqttMeasurements::TOPIC_COUNT],
    /// Accept retained messages as marked readings (D11); off by default.
    pub use_retained: bool,
    /// Announce to Home Assistant, act on commands (m3-mqtt-discovery D7); off by default.
    pub home_assistant: bool,
    pub accept_commands: bool,
}

impl MqttSpec {
    pub fn new(host: &str, client_id: &str, base_topic: &str) -> MqttSpec {
        MqttSpec {
            host: host.into(),
            port: 1883,
            protocol: "5".into(),
            client_id: client_id.into(),
            user: String::new(),
            password: String::new(),
            base_topic: base_topic.into(),
            topics: Default::default(),
            use_retained: false,
            home_assistant: false,
            accept_commands: false,
        }
    }
}

/// The vehicle record's inputs (m3-vehicle-data D5): the topics in the order of
/// `VehicleSettings::topics`, empty when not subscribed.
pub struct VehicleSpec {
    pub topics: [String; 4],
    /// `"km"` or `"mi"`.
    pub range_unit: String,
}

impl Default for VehicleSpec {
    fn default() -> VehicleSpec {
        VehicleSpec {
            topics: Default::default(),
            range_unit: "km".into(),
        }
    }
}

/// The load shedding settings of the installer record (m2-load-shedding D8), with the defaults of a
/// unit where they were never set, but enabled.
pub struct SheddingSpec {
    pub enabled: bool,
    pub power_limit_w: Option<u32>,
    pub current_limit_ma: Option<u32>,
    pub refresh_delay_s: u32,
    /// `"stop"` or `"min"`.
    pub fallback: String,
    pub rise_filter_s: u32,
}

impl Default for SheddingSpec {
    fn default() -> SheddingSpec {
        SheddingSpec {
            enabled: true,
            power_limit_w: None,
            current_limit_ma: None,
            refresh_delay_s: Settings::DISABLED.refresh_delay_s.into(),
            fallback: "stop".into(),
            rise_filter_s: Settings::DISABLED.rise_filter_s.into(),
        }
    }
}

/// The solar settings of the installer record (m2-solar-divert D7), with the defaults of a unit where
/// they were never set, but enabled. The refresh delay is the one of [`SheddingSpec`].
pub struct SolarSpec {
    pub enabled: bool,
    /// `"grid"` or `"solar_power"`.
    pub reference: String,
    pub accepted_grid_power_w: u32,
    pub hold_s: u32,
    /// `"none"`, `"battery_first"` or `"car_first"`.
    pub battery: String,
}

impl Default for SolarSpec {
    fn default() -> SolarSpec {
        SolarSpec {
            enabled: true,
            reference: "grid".into(),
            accepted_grid_power_w: solar::Settings::DEFAULT.accepted_w,
            hold_s: solar::Settings::DEFAULT.hold_s.into(),
            battery: "none".into(),
        }
    }
}

/// The options of the access record (`m4-rfid` D5) over [`RFID_FIXTURE_BADGES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RfidFixture {
    /// The badges are stored, access is free.
    Free,
    /// A badge is needed; remote start off.
    Required,
    /// A badge is needed; a remote Resume may stand for one.
    Remote,
}

/// The badges of a test image, by name and number: made up, for L2 only. A unit's own badges are
/// added on the unit, never through this tool.
pub const RFID_FIXTURE_BADGES: [(&str, &[u8]); 2] = [
    ("Test A", &[0x04, 0xA1, 0xB2, 0xC3, 0xD4, 0xE5, 0xF6]),
    ("Test B", &[0x5A, 0x6B, 0x7C, 0x8D]),
];

/// What to put in the image. Every record is optional. No `Debug`: it holds secrets.
#[derive(Default)]
pub struct Spec {
    pub system: Option<SystemSpec>,
    /// An enabled MQTT record (the seventh key of the map).
    pub mqtt: Option<MqttSpec>,
    /// The vehicle topics (the eighth key of the map). Not checked against the topics of `mqtt`.
    pub vehicle: Option<VehicleSpec>,
    pub ap_psk: Option<String>,
    pub installer_max_ma: Option<u32>,
    /// Phase count of the installer record (`--phases`, 1 or 3), which every installer record
    /// needs.
    pub installer_phases: Option<u8>,
    /// Load shedding settings of the installer record. `None`: never set.
    pub shedding: Option<SheddingSpec>,
    /// Solar settings of the installer record. `None`: never set.
    pub solar: Option<SolarSpec>,
    /// The access record, with the badges of the fixture (the ninth key of the map).
    pub rfid: Option<RfidFixture>,
    pub user_off: bool,
    /// Mode Solar in the user record, whatever `solar` says; exclusive with `user_off`.
    pub user_solar: bool,
    /// Mode Scheduled in the user record, which needs a [`Spec::schedule`] that is on; exclusive
    /// with the two others.
    pub user_scheduled: bool,
    pub user_limit_ma: Option<u32>,
    /// The session limit of the user record (m2-session-limits D6).
    pub session_limit: Option<SessionLimit>,
    /// The schedule of the user record (m2-schedule-boost D8).
    pub schedule: Option<Schedule>,
    pub installer_pin: Option<String>,
    /// The pages that do not ask for `installer_pin`, which they need (m3-settings-by-subject D5).
    /// `None`: Schedule alone, as on a unit where they were never chosen.
    pub open_pages: Option<Pages>,
    /// Salt of the credentials record. `None`: 16 bytes of the host's `/dev/urandom`.
    pub pin_salt: Option<[u8; 16]>,
    /// Store the user record again until the next store collects garbage (erases a sector), be it of
    /// the user record or of an installer record of this maximum: the L2 images of an Off whose
    /// own store collects, or queued behind one that does (`m1-firmware-integration` task 7.2).
    pub aged_for_installer_ma: Option<u32>,
    /// Write a zero energy record (the sixth key of the map; `aged_for_energy` implies it).
    pub with_energy: bool,
    /// Write a zero energy record, then store the user record again until the next store of an
    /// energy record collects garbage: the L2 image of an Off queued behind a collecting energy
    /// store (`m2-phases-energy-meter` task 6.5). Exclusive with `aged_for_installer_ma`.
    pub aged_for_energy: bool,
}

/// Most user stores [`Spec::aged_for_installer_ma`] tries (a 5-sector map collects every 150
/// or so).
const AGE_STORES_MAX: u32 = 5_000;

/// `RamFlash` never pends, so one poll finishes any map call.
fn block_on<F: Future>(f: F) -> F::Output {
    match pin!(f)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => unreachable!("RamFlash never pends"),
    }
}

/// An erased partition of `size` bytes holding the records of `spec`. Errors name fields only.
pub fn build_image(spec: &Spec, size: u32) -> Result<Vec<u8>, String> {
    let sector = FLASH_SECTOR as u32;
    if !size.is_multiple_of(sector) || size < 3 * sector {
        return Err(format!(
            "partition size {size} must be a multiple of {sector} and at least 3 sectors"
        ));
    }
    let mut flash = RamFlash::new(vec![0xFF; size as usize]);
    let mut user = None;
    {
        let mut map = RecordMap::new(&mut flash, 0..size).map_err(|e| format!("map: {e:?}"))?;
        for record in records(spec)? {
            let key = record.key();
            let bytes = encode(&record).map_err(|e| format!("{key:?} record: {e:?}"))?;
            block_on(map.store(key, &bytes)).map_err(|e| format!("storing {key:?}: {e:?}"))?;
            if key == RecordKey::User {
                user = Some(bytes);
            }
        }
    }
    if let Some(ma) = spec.aged_for_installer_ma {
        let installer = installer_of(spec, ma)?;
        let installer =
            encode(&Record::Installer(installer)).map_err(|e| format!("installer: {e:?}"))?;
        let user = user.as_ref().ok_or("aging needs a user record")?;
        let mut stores = 0;
        // The user record can be the smaller one, and still fit where the other does not.
        while !store_collects(flash.bytes(), RecordKey::Installer, &installer)?
            || !store_collects(flash.bytes(), RecordKey::User, user)?
        {
            stores += 1;
            if stores > AGE_STORES_MAX {
                return Err(format!(
                    "no collecting store after {AGE_STORES_MAX} user stores"
                ));
            }
            store_loaded(&mut flash, RecordKey::User, user)?;
        }
    }
    if spec.aged_for_energy {
        let energy =
            encode(&Record::Energy(EnergyRecord::ZERO)).map_err(|e| format!("energy: {e:?}"))?;
        let user = user.as_ref().ok_or("aging needs a user record")?;
        let mut stores = 0;
        while !store_collects(flash.bytes(), RecordKey::Energy, &energy)? {
            stores += 1;
            if stores > AGE_STORES_MAX {
                return Err(format!(
                    "no collecting energy store after {AGE_STORES_MAX} user stores"
                ));
            }
            store_loaded(&mut flash, RecordKey::User, user)?;
        }
    }
    Ok(flash.into_inner())
}

/// Stores `bytes` under `key` on a loaded map over `flash` (the firmware's order: load, then
/// store); returns the sector erases of the store.
fn store_loaded(
    flash: &mut RamFlash<Vec<u8>>,
    key: RecordKey,
    bytes: &[u8],
) -> Result<u32, String> {
    let size = u32::try_from(flash.bytes().len()).map_err(|_| "image too large")?;
    let before = flash.stats().erases;
    let mut map = RecordMap::new(&mut *flash, 0..size).map_err(|e| format!("map: {e:?}"))?;
    block_on(map.load(|_, _| {})).map_err(|e| format!("map does not load: {e:?}"))?;
    block_on(map.store(key, bytes)).map_err(|e| format!("storing {key:?}: {e:?}"))?;
    Ok(flash.stats().erases - before)
}

/// Whether storing `bytes` under `key` on a copy of `image` erases a sector.
fn store_collects(image: &[u8], key: RecordKey, bytes: &[u8]) -> Result<bool, String> {
    Ok(store_loaded(&mut RamFlash::new(image.to_vec()), key, bytes)? > 0)
}

/// The installer record of `spec` with the maximum `ma`.
fn installer_of(spec: &Spec, ma: u32) -> Result<Installer, String> {
    let phases = spec
        .installer_phases
        .ok_or("an installer record needs --phases")?;
    let mut installer = validate_installer(ma, phases).map_err(|e| format!("installer: {e:?}"))?;
    if let Some(s) = &spec.shedding {
        let shedding = validate_shedding(&SheddingInput {
            enabled: s.enabled,
            power_limit_w: s.power_limit_w,
            current_limit_ma: s.current_limit_ma,
            refresh_delay_s: s.refresh_delay_s,
            fallback: &s.fallback,
            rise_filter_s: s.rise_filter_s,
        })
        .map_err(|e| format!("shedding: {e:?}"))?;
        installer = installer.with_shedding(shedding);
    }
    if let Some(s) = &spec.solar {
        let update = validate_solar(&SolarInput {
            enabled: s.enabled,
            reference: &s.reference,
            accepted_grid_power_w: s.accepted_grid_power_w,
            hold_s: s.hold_s,
            battery: &s.battery,
            refresh_delay_s: installer.shedding().refresh_delay_s.into(),
        })
        .map_err(|e| format!("solar: {e:?}"))?;
        installer = installer.with_solar(update.settings);
    }
    Ok(installer)
}

fn records(spec: &Spec) -> Result<Vec<Record>, String> {
    let mut out = Vec::new();
    if let Some(ma) = spec.installer_max_ma {
        out.push(Record::Installer(installer_of(spec, ma)?));
    } else if spec.installer_phases.is_some() || spec.shedding.is_some() || spec.solar.is_some() {
        return Err(
            "--phases, the --shedding and the --solar options need --installer-max-ma".into(),
        );
    }
    let mode = match (spec.user_off, spec.user_solar, spec.user_scheduled) {
        (false, false, false) => Mode::Normal,
        (true, false, false) => Mode::Off,
        (false, true, false) => Mode::Solar,
        (false, false, true) => Mode::Scheduled,
        _ => return Err("--user-off, --user-solar and --user-scheduled exclude each other".into()),
    };
    let schedule = spec.schedule.unwrap_or_default();
    if mode != Mode::Normal
        || spec.user_limit_ma.is_some()
        || spec.session_limit.is_some()
        || spec.schedule.is_some()
    {
        // Without a limit the user record follows the installer maximum, as
        // `UserSettings::defaults` does.
        let permanent_ma = spec
            .user_limit_ma
            .or(spec.installer_max_ma)
            .ok_or("a user record needs --user-limit-ma or --installer-max-ma")?;
        let user = UserSettings {
            mode,
            permanent_ma,
            temporary: None,
        };
        validate_user(&user).map_err(|e| format!("user: {e:?}"))?;
        if let Some(limit) = &spec.session_limit {
            validate_session_limit(limit).map_err(|e| format!("session limit: {e:?}"))?;
        }
        validate_schedule(&schedule).map_err(|e| format!("schedule: {e:?}"))?;
        if mode == Mode::Scheduled && !schedule.enabled {
            return Err("--user-scheduled needs a schedule that is on".into());
        }
        out.push(Record::User(UserRecord {
            settings: user,
            limit: spec.session_limit,
            schedule,
            start_given: false,
        }));
    }
    if let Some(s) = &spec.system {
        let system = validate_system(&SystemInput {
            nominal_voltage_mv: s.nominal_voltage_mv,
            hostname: &s.hostname,
            wifi_ssid: &s.wifi_ssid,
            wifi_psk: &s.wifi_psk,
            sntp_server: &s.sntp_server,
            extra_host_names: &[],
        })
        .map_err(|e| format!("system: {e:?}"))?;
        out.push(Record::System(system));
    }
    if let Some(m) = &spec.mqtt {
        if m.client_id.is_empty() || m.base_topic.is_empty() {
            return Err("mqtt: --mqtt-client-id and --mqtt-base-topic are required".into());
        }
        let [power, l1, l2, l3, voltage, power_limit, battery, solar] = &m.topics;
        let mqtt = validate_mqtt(
            &MqttInput {
                enabled: true,
                host: &m.host,
                port: m.port,
                protocol: &m.protocol,
                client_id: &m.client_id,
                user: &m.user,
                password: &m.password,
                base_topic: &m.base_topic,
                tls: false,
                home_assistant: m.home_assistant,
                accept_commands: m.accept_commands,
                measurements: MqttMeasurementsInput {
                    grid_power_topic: power,
                    grid_current_l1_topic: l1,
                    grid_current_l2_topic: l2,
                    grid_current_l3_topic: l3,
                    grid_voltage_topic: voltage,
                    use_retained: m.use_retained,
                    grid_power_limit_topic: power_limit,
                    battery_power_topic: battery,
                    solar_power_topic: solar,
                    grid_overrun_topic: "",
                },
            },
            [0; 3],
        )
        .map_err(|e| format!("mqtt: {e:?}"))?;
        out.push(Record::Mqtt(mqtt));
    }
    if let Some(v) = &spec.vehicle {
        let [soc, range, charge_time_left, charge_limit] = &v.topics;
        let vehicle = validate_vehicle(&VehicleInput {
            soc_topic: soc,
            range_topic: range,
            range_unit: &v.range_unit,
            charge_time_left_topic: charge_time_left,
            charge_limit_topic: charge_limit,
        })
        .map_err(|e| format!("vehicle: {e:?}"))?;
        out.push(Record::Vehicle(vehicle));
    }
    if let Some(rfid) = spec.rfid {
        let settings = RfidSettings::with_badges(
            rfid != RfidFixture::Free,
            rfid == RfidFixture::Remote,
            &RFID_FIXTURE_BADGES,
        )
        .map_err(|e| format!("rfid: {e:?}"))?;
        out.push(Record::Rfid(settings));
    }
    if let Some(psk) = &spec.ap_psk {
        validate_ap_psk(psk).map_err(|e| format!("ap_psk: {e:?}"))?;
        let ap_psk = Secret::from_bytes(psk.as_bytes()).ok_or("ap_psk: too long")?;
        out.push(Record::Provisioning(Provisioning { ap_psk }));
    }
    if let Some(pin) = &spec.installer_pin {
        let salt = match spec.pin_salt {
            Some(s) => s,
            None => random_salt()?,
        };
        let mut hasher = api::pin::PinHasher::new(pin.as_bytes(), salt, PIN_ITERATIONS)
            .map_err(|e| format!("installer_pin: {e:?}"))?;
        let installer_pin = hasher
            .step(u32::MAX)
            .ok_or("installer_pin: hash did not finish")?;
        out.push(Record::Credentials(Credentials {
            installer_pin,
            open_pages: spec.open_pages.unwrap_or(Pages::DEFAULT),
        }));
    } else if spec.open_pages.is_some() {
        return Err("the open pages need an installer_pin: they are stored with it".into());
    }
    if spec.with_energy || spec.aged_for_energy {
        // The sixth key, so the collecting store is the worst case of the map (design A11).
        out.push(Record::Energy(EnergyRecord::ZERO));
    }
    Ok(out)
}

fn random_salt() -> Result<[u8; 16], String> {
    use std::io::Read;
    let mut salt = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut salt))
        .map_err(|e| format!("reading /dev/urandom for the PIN salt: {e:?}"))?;
    Ok(salt)
}

/// The records of an image as the boot read sees them (`None` = unreadable).
pub fn load_records(image: &[u8]) -> Result<Vec<(config::RecordKey, Vec<u8>)>, String> {
    let size = u32::try_from(image.len()).map_err(|_| "image too large")?;
    let mut copy = image.to_vec();
    let mut flash = RamFlash::new(&mut copy[..]);
    let mut map = RecordMap::new(&mut flash, 0..size).map_err(|e| format!("map: {e:?}"))?;
    let mut found = Vec::new();
    block_on(map.load(|key, bytes| found.push((key, bytes.to_vec()))))
        .map_err(|e| format!("map does not load: {e:?}"))?;
    Ok(found)
}

/// Whether the image's `provisioning` record holds `ap_psk`; `None` without a readable one. The
/// L2 check of a flash dump (task 5.11): the value is compared, never printed.
pub fn ap_psk_matches(image: &[u8], ap_psk: &str) -> Result<Option<bool>, String> {
    Ok(load_records(image)?
        .iter()
        .find(|(key, _)| *key == config::RecordKey::Provisioning)
        .and_then(|(_, bytes)| config::decode_provisioning(bytes).ok())
        .map(|p| p.ap_psk.expose() == ap_psk.as_bytes()))
}

/// One line per record of an image, without any secret: the key, whether it decodes and, when it
/// does, its format; then mode Solar or Scheduled, the session limit, the schedule, the solar
/// settings, which vehicle topics are set and which pages are open, where they are stored.
pub fn inspect_image(image: &[u8]) -> Result<Vec<String>, String> {
    let mut lines: Vec<String> = load_records(image)?
        .iter()
        .map(|(key, bytes)| {
            // The format byte follows the key; it means something only once the record decoded.
            let (state, details) = match (config::decode(*key, bytes), bytes.get(1)) {
                (Ok(record), Some(format)) => (format!("ok, {format:#04x}"), details_of(&record)),
                _ => ("unreadable".into(), String::new()),
            };
            format!("{key:?}: {state} ({} B){details}", bytes.len())
        })
        .collect();
    if lines.is_empty() {
        lines.push("no records".into());
    }
    Ok(lines)
}

/// What a record says about solar charging, a session limit, a schedule, the vehicle topics and the
/// open pages, in the words of the options; empty when it says nothing.
fn details_of(record: &Record) -> String {
    match record {
        Record::User(user) => {
            let mut out = String::new();
            match user.settings.mode {
                Mode::Solar => out.push_str(", mode solar"),
                Mode::Scheduled => out.push_str(", mode scheduled"),
                Mode::Normal | Mode::Off => {}
            }
            if let Some(limit) = user.limit {
                let (value, unit) = match limit.value {
                    LimitValue::DurationS(s) => (s, "s"),
                    LimitValue::EnergyWh(wh) => (wh, "Wh"),
                    LimitValue::SocPct(pct) => (pct, "%"),
                    LimitValue::RangeKm(km) => (km, "km"),
                    LimitValue::RangeMi(mi) => (mi, "mi"),
                };
                let reached = if limit.reached { ", reached" } else { "" };
                out.push_str(&format!(
                    ", session limit {value} {unit} from {}{reached}",
                    limit.from
                ));
            }
            if user.schedule != Schedule::default() {
                out.push_str(&schedule_details(&user.schedule));
            }
            out
        }
        Record::Installer(i) if i.solar() != solar::Settings::DEFAULT => {
            let s = i.solar();
            let option = if s.enabled { "on" } else { "off" };
            let reference = match s.reference {
                Reference::Grid => "grid",
                Reference::SolarPower => "solar_power",
            };
            let battery = match s.battery {
                Battery::None => "none",
                Battery::BatteryFirst => "battery_first",
                Battery::CarFirst => "car_first",
            };
            format!(
                ", solar {option}: reference {reference}, accepted {} W, hold {} s, battery {battery}",
                s.accepted_w, s.hold_s
            )
        }
        Record::Vehicle(v) => {
            let mut out = format!(", range in {}, set:", v.range_unit.as_str());
            for (name, topic) in v.topics() {
                if !topic.is_empty() {
                    out.push_str(&format!(" {name}"));
                }
            }
            out
        }
        Record::Credentials(c) if c.open_pages != Pages::DEFAULT => {
            let names: Vec<_> = c.open_pages.names().collect();
            format!(", open pages: {}", names.join(","))
        }
        _ => String::new(),
    }
}

/// The slots as `days,start,end`, as the option takes them.
fn schedule_details(s: &Schedule) -> String {
    let option = if s.enabled { "on" } else { "off" };
    let mut out = format!(", schedule {option}: slots");
    for slot in s.slots.as_slice() {
        out.push_str(&format!(
            " {},{},{}",
            slot.days, slot.start_minute, slot.end_minute
        ));
    }
    if let Some(wh) = s.goal_wh {
        out.push_str(&format!(", goal {wh} Wh"));
    }
    if s.sun_outside {
        out.push_str(", sun outside");
    }
    if s.random_start_min > 0 {
        out.push_str(&format!(", random start {} min", s.random_start_min));
    }
    match &s.zone {
        Some(z) => out.push_str(&format!(", zone {}", z.name.as_str())),
        None => out.push_str(", no zone"),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_random_start_window_is_shown() {
        let schedule = Schedule {
            random_start_min: 30,
            ..Schedule::default()
        };
        assert!(schedule_details(&schedule).contains(", random start 30 min"));
    }
}
