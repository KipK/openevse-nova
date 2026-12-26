//! Record envelope and conversions between the persisted DTOs and the domain types.
//!
//! Envelope (design D2): `key u8 | version u8 | postcard payload | CRC-32 LE`, the CRC
//! covering everything before it.
use core::fmt;

use evse_core::charger::{
    ChargerConfig, LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings,
};
use evse_core::measurement::Quantity;
use evse_core::schedule::{
    Change, Schedule, Slot, Slots, Summer, Zone, ZoneName, MAX_SLOTS, MAX_ZONE_NAME_BYTES,
};
use evse_core::shedding::{Fallback, Settings as Shedding};
use evse_core::solar::{Battery, Reference, Settings as Solar};
use heapless::{String, Vec};

use crate::crc::crc32;
use crate::dto::{
    ChangeV1, CredentialsV1, EnergyV1, InstallerV1, InstallerV2, InstallerV3, InstallerV4,
    LimitValueV1, ModeV1, MqttProtocolV1, MqttV1, MqttV2, MqttV3, MqttV4, MqttV5, ProvisioningV1,
    ScheduleV1, SessionLimitV1, SheddingV1, SlotV1, SolarV1, SummerV1, SystemV1, TemporaryV1,
    UserV1, UserV2, UserV3, ZoneV1,
};
use crate::error::{DecodeError, FieldError};
use crate::secret::Secret;
use crate::validate::{
    is_valid_host_name, validate_ap_psk, validate_installer, validate_mqtt_fields,
    validate_pin_record, validate_stored_shedding, validate_stored_solar, validate_system,
    validate_user_record, SystemInput,
};

/// Largest record (envelope included); also the buffer size the backend must provide.
pub const MAX_RECORD_LEN: usize = 560;

/// Highest version of `key`'s record this firmware writes and reads (m2-phases-energy-meter A4).
/// Each kind has its own: a newer version reads as unreadable (`NewerVersion`). A format bump
/// changes the arm of its kind and adds the codec of the new version.
pub const fn current_version(key: RecordKey) -> u8 {
    match key {
        // v2 adds the phase count (m2-phases-energy-meter D9), v3 the shedding settings
        // (m2-load-shedding D8), v4 the solar settings (m2-solar-divert D7). An older version is
        // still written while it holds the whole value ([`Installer::fits`]).
        RecordKey::Installer => 4,
        // v2 adds the session limit (m2-session-limits D6), v3 the schedule and mode Scheduled
        // (m2-schedule-boost D8). The oldest one that holds the value is written.
        RecordKey::User => USER_VERSION_WITH_SCHEDULE,
        RecordKey::System
        | RecordKey::Credentials
        | RecordKey::Provisioning
        | RecordKey::Energy => 1,
        // v2 adds `use_retained` (m2-mqtt-client D11), v3 the topic of the dynamic power limit
        // (m2-load-shedding D9), v4 the topics of battery power and solar power for the car
        // (m2-solar-divert D8), v5 the Home Assistant and command options (m3-mqtt-discovery D7).
        // Only the newest is written.
        RecordKey::Mqtt => 5,
    }
}
/// The version of a user record without a session limit, which images from before the limit read.
pub(crate) const USER_VERSION_WITHOUT_LIMIT: u8 = 1;
/// The version that adds a session limit (m2-session-limits D6). Not [`current_version`]: a later
/// version does not move the limit.
pub(crate) const USER_VERSION_WITH_LIMIT: u8 = 2;
/// The version that adds the schedule (m2-schedule-boost D8).
pub(crate) const USER_VERSION_WITH_SCHEDULE: u8 = 3;

/// The user record's value: what is compared and written as one. The settings and the session limit
/// come from the charger, apart (m2-session-limits D6), the schedule from the API
/// (m2-schedule-boost D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub settings: UserSettings,
    pub limit: Option<SessionLimit>,
    /// Off and empty in a record from before it.
    pub schedule: Schedule,
}

/// Without a session limit nor a schedule.
impl From<UserSettings> for UserRecord {
    fn from(settings: UserSettings) -> UserRecord {
        UserRecord {
            settings,
            limit: None,
            schedule: Schedule::default(),
        }
    }
}

impl UserRecord {
    pub(crate) fn has_schedule(&self) -> bool {
        self.schedule != Schedule::default()
    }

    /// The oldest version that holds this value. Mode Scheduled is only valid with a schedule.
    fn version(&self) -> u8 {
        if self.has_schedule() {
            USER_VERSION_WITH_SCHEDULE
        } else if self.limit.is_none() {
            USER_VERSION_WITHOUT_LIMIT
        } else {
            USER_VERSION_WITH_LIMIT
        }
    }
}

/// Nominal voltage when the system record is absent or unreadable (design D4).
pub const DEFAULT_NOMINAL_VOLTAGE_MV: u32 = 230_000;

const HEADER_LEN: usize = 2;
const CRC_LEN: usize = 4;

pub type RecordBytes = Vec<u8, MAX_RECORD_LEN>;

/// Storage key of each record (design D2). The numbers are part of the flash format.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordKey {
    User = 1,
    Installer = 2,
    System = 3,
    Credentials = 4,
    /// The provisioning AP password; erased by a factory reset before the credentials (firmware-integration D8, task 2.8).
    Provisioning = 5,
    /// The energy meter (m2-phases-energy-meter D4). Not configuration: an unreadable meter
    /// never blocks the image mark.
    Energy = 6,
    /// The MQTT client settings (m2-mqtt-client D7). Optional: an unreadable one never blocks
    /// the image mark. Its map code is the first of the two-of-eight scheme (`nvs-map`).
    Mqtt = 7,
}

impl RecordKey {
    pub const ALL: [RecordKey; 7] = [
        RecordKey::User,
        RecordKey::Installer,
        RecordKey::System,
        RecordKey::Credentials,
        RecordKey::Provisioning,
        RecordKey::Energy,
        RecordKey::Mqtt,
    ];

    /// An unreadable record of this kind keeps a new image from being marked valid. Not the
    /// meter (m2-phases-energy-meter D4) nor the MQTT settings (m2-mqtt-client D7): an optional
    /// feature never blocks the mark.
    pub const fn gates_image_mark(self) -> bool {
        !matches!(self, RecordKey::Energy | RecordKey::Mqtt)
    }

    pub fn from_u8(v: u8) -> Option<RecordKey> {
        Self::ALL.into_iter().find(|k| *k as u8 == v)
    }
}

/// The MQTT protocol version the session speaks (m2-mqtt-client D1): MQTT 5 by default,
/// 3.1.1 for older brokers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MqttProtocol {
    #[default]
    V5,
    V3_1_1,
}

impl MqttProtocol {
    /// The API spelling: `"5"` or `"3.1.1"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            MqttProtocol::V5 => "5",
            MqttProtocol::V3_1_1 => "3.1.1",
        }
    }

    pub fn parse(s: &str) -> Option<MqttProtocol> {
        match s {
            "5" => Some(MqttProtocol::V5),
            "3.1.1" => Some(MqttProtocol::V3_1_1),
            _ => None,
        }
    }
}

/// Longest measurement topic, in bytes: six of them keep the largest record at 554 B, under
/// [`MAX_RECORD_LEN`] (m2-load-shedding D9). Eight do not always fit with the connection texts
/// (m2-solar-divert D8): `mqtt_record_len` says by how much.
pub const MQTT_TOPIC_MAX_LEN: usize = 52;

/// A measurement topic; empty means not subscribed.
pub type MqttTopic = String<MQTT_TOPIC_MAX_LEN>;

/// The measurement part of the MQTT settings (m2-measurements-page D2): what Nova reads, as
/// opposed to how it connects. A store of either part copies the other one whole.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MqttMeasurements {
    pub grid_power_topic: MqttTopic,
    pub grid_current_l1_topic: MqttTopic,
    pub grid_current_l2_topic: MqttTopic,
    pub grid_current_l3_topic: MqttTopic,
    pub grid_voltage_topic: MqttTopic,
    /// Accept retained messages as marked readings (m2-mqtt-client D11). Off by default.
    pub use_retained: bool,
    /// The dynamic power limit (m2-load-shedding D9).
    pub grid_power_limit_topic: MqttTopic,
    /// Home battery power and solar power for the car (m2-solar-divert D8).
    pub battery_power_topic: MqttTopic,
    pub solar_power_topic: MqttTopic,
}

impl MqttMeasurements {
    /// How many topics [`Self::topics`] holds: one per `Quantity`.
    pub const TOPIC_COUNT: usize = Quantity::COUNT;

    /// The measurement topics with their field names, in `Quantity` order: grid power, current
    /// L1, L2, L3, voltage, dynamic power limit, battery power, solar power for the car.
    pub fn topics(&self) -> [(&'static str, &str); Self::TOPIC_COUNT] {
        [
            ("grid_power_topic", &self.grid_power_topic),
            ("grid_current_l1_topic", &self.grid_current_l1_topic),
            ("grid_current_l2_topic", &self.grid_current_l2_topic),
            ("grid_current_l3_topic", &self.grid_current_l3_topic),
            ("grid_voltage_topic", &self.grid_voltage_topic),
            ("grid_power_limit_topic", &self.grid_power_limit_topic),
            ("battery_power_topic", &self.battery_power_topic),
            ("solar_power_topic", &self.solar_power_topic),
        ]
    }
}

/// The MQTT client settings. Built by `validate_mqtt` or a decoder; `Debug` redacts the password.
/// The client id is never empty (a PUT with an empty one gets the default).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MqttSettings {
    pub enabled: bool,
    pub host: String<64>,
    pub port: u16,
    pub protocol: MqttProtocol,
    pub client_id: String<23>,
    pub user: String<32>,
    pub password: Secret<64>,
    pub base_topic: String<32>,
    /// Announce entities to Home Assistant (m3-mqtt-discovery D7). Off by default.
    pub home_assistant: bool,
    /// Act on commands received over MQTT. Off by default.
    pub accept_commands: bool,
    pub measurements: MqttMeasurements,
}

/// `<prefix><id as 6 lower-case hex digits>`, `device_id` being the last 3 MAC bytes.
fn with_device_id<const N: usize>(prefix: &str, device_id: [u8; 3]) -> String<N> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::new();
    // The callers' capacity holds the longest prefix plus 6 digits.
    let _ = out.push_str(prefix);
    for b in device_id {
        let _ = out.push(HEX[usize::from(b >> 4)] as char);
        let _ = out.push(HEX[usize::from(b & 15)] as char);
    }
    out
}

impl MqttSettings {
    /// An absent record, or an unreadable one: disabled, port 1883, MQTT 5, client id
    /// `nova-<device id>`, base topic `nova/<device id>`, nothing subscribed (D7).
    pub fn fail_safe(device_id: [u8; 3]) -> MqttSettings {
        MqttSettings {
            enabled: false,
            host: String::new(),
            port: 1883,
            protocol: MqttProtocol::V5,
            client_id: with_device_id("nova-", device_id),
            user: String::new(),
            password: Secret::empty(),
            base_topic: with_device_id("nova/", device_id),
            home_assistant: false,
            accept_commands: false,
            measurements: MqttMeasurements::default(),
        }
    }

    /// What a client may see: the password as a flag (A13).
    pub fn password_set(&self) -> bool {
        self.password.is_set()
    }

    /// [`MqttMeasurements::topics`] of these settings.
    pub fn topics(&self) -> [(&'static str, &str); MqttMeasurements::TOPIC_COUNT] {
        self.measurements.topics()
    }
}

/// A validated installer maximum and phase count, with the load shedding and solar settings of the
/// same record. Built only by [`validate_installer`] (directly or through a decoder), so no
/// unvalidated value reaches a `ChargerConfig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Installer {
    pub(crate) max_current_ma: u32,
    pub(crate) phases: u8,
    /// The phase count comes from a version-1 record, which predates it (D9).
    pub(crate) phases_defaulted: bool,
    pub(crate) shedding: Shedding,
    pub(crate) solar: Solar,
}

impl Installer {
    pub fn max_current_ma(&self) -> u32 {
        self.max_current_ma
    }

    /// 1 or 3.
    pub fn phases(&self) -> u8 {
        self.phases
    }

    /// The phase count was not chosen but read from a version-1 record as 1 (D9). Only a
    /// decoder and the manager set it.
    pub fn phases_defaulted(&self) -> bool {
        self.phases_defaulted
    }

    /// The stored load shedding settings (m2-load-shedding D8); disabled in a record from before
    /// them.
    pub fn shedding(&self) -> Shedding {
        self.shedding
    }

    /// The same limits with other shedding settings (checked by the encoder).
    pub fn with_shedding(self, shedding: Shedding) -> Installer {
        Installer { shedding, ..self }
    }

    /// The stored solar settings (m2-solar-divert D7); the defaults in a record from before them.
    pub fn solar(&self) -> Solar {
        self.solar
    }

    /// The same limits with other solar settings (checked by the encoder).
    pub fn with_solar(self, solar: Solar) -> Installer {
        Installer { solar, ..self }
    }

    /// The newest version this value is written in: v4 only for solar settings that differ from
    /// the defaults, so a unit that never used solar stays readable by the image before them.
    fn newest_version(&self) -> u8 {
        if self.solar == Solar::DEFAULT {
            3
        } else {
            current_version(RecordKey::Installer)
        }
    }

    /// Whether a record of `version` holds this value without losing the shedding or solar
    /// settings, a phase count of 3 or the mark of a defaulted one: only v1 reads as defaulted, so
    /// a later record always holds a chosen count. (A chosen 1 written in v1 reads as defaulted:
    /// that errs on the safe side.)
    pub(crate) fn fits(&self, version: u8) -> bool {
        let limits_only = self.shedding == Shedding::DISABLED && self.solar == Solar::DEFAULT;
        match version {
            1 => self.phases == 1 && limits_only,
            2 => !self.phases_defaulted && limits_only,
            v => v == self.newest_version() && !self.phases_defaulted,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct SystemConfig {
    pub nominal_voltage_mv: u32,
    pub hostname: String<32>,
    pub wifi_ssid: String<32>,
    pub wifi_psk: Secret<63>,
    /// Empty = SNTP disabled.
    pub sntp_server: String<64>,
    /// Extra names the API accepts in Host and Origin; see `is_valid_host_name`.
    pub extra_host_names: Vec<String<64>, 4>,
}

impl SystemConfig {
    /// Fail-safe when the record is absent or unreadable (design D4): no STA, hostname
    /// `nova-<id>`, SNTP `pool.ntp.org`, 230000 mV. `device_id` is the last 3 MAC bytes.
    pub fn fail_safe(device_id: [u8; 3]) -> SystemConfig {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut hostname = String::new();
        let _ = hostname.push_str("nova-");
        for b in device_id {
            let _ = hostname.push(HEX[usize::from(b >> 4)] as char);
            let _ = hostname.push(HEX[usize::from(b & 15)] as char);
        }
        let mut sntp_server = String::new();
        let _ = sntp_server.push_str("pool.ntp.org");
        SystemConfig {
            nominal_voltage_mv: DEFAULT_NOMINAL_VOLTAGE_MV,
            hostname,
            wifi_ssid: String::new(),
            wifi_psk: Secret::empty(),
            sntp_server,
            extra_host_names: Vec::new(),
        }
    }
}

impl fmt::Debug for SystemConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SystemConfig")
            .field("nominal_voltage_mv", &self.nominal_voltage_mv)
            .field("hostname", &self.hostname)
            .field("wifi_ssid", &self.wifi_ssid)
            .field("wifi_psk", &self.wifi_psk)
            .field("sntp_server", &self.sntp_server)
            .field("extra_host_names", &self.extra_host_names)
            .finish()
    }
}

/// What clients may see of the system record: secrets as `*_set` flags (design D7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemView {
    pub nominal_voltage_mv: u32,
    pub hostname: String<32>,
    pub wifi_ssid: String<32>,
    pub wifi_psk_set: bool,
    pub sntp_server: String<64>,
    pub extra_host_names: Vec<String<64>, 4>,
}

impl From<&SystemConfig> for SystemView {
    fn from(s: &SystemConfig) -> SystemView {
        SystemView {
            nominal_voltage_mv: s.nominal_voltage_mv,
            hostname: s.hostname.clone(),
            wifi_ssid: s.wifi_ssid.clone(),
            wifi_psk_set: s.wifi_psk.is_set(),
            sntp_server: s.sntp_server.clone(),
            extra_host_names: s.extra_host_names.clone(),
        }
    }
}

/// Salted installer PIN hash, produced and checked by `m1-api-v1`. No `PartialEq`:
/// comparing a hash must use a constant-time compare, which belongs to the API crate.
#[derive(Clone)]
pub struct PinRecord {
    pub alg: u8,
    pub iterations: u32,
    pub salt: [u8; 16],
    pub hash: [u8; 32],
}

impl fmt::Debug for PinRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinRecord")
            .field("alg", &self.alg)
            .field("iterations", &self.iterations)
            .field("salt", &"<redacted>")
            .field("hash", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct Credentials {
    pub installer_pin: PinRecord,
}

/// The provisioning record: the WPA2 password of Nova's own access point. Absent until
/// staged; erased by a factory reset, which brings back the default (firmware-integration D8, owner question Q1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provisioning {
    pub ap_psk: Secret<63>,
}

/// The saved energy meter (D4). Counts in mWh, so it holds the sub-Wh remainder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnergyRecord {
    pub total_mwh: u64,
    pub session_mwh: u64,
    pub session_time_s: u32,
    pub session_open: bool,
    /// True for a meter never saved and after a reset; false after an import.
    pub importable: bool,
}

impl EnergyRecord {
    /// A meter never saved, or one that could not be read: 0, closed, importable.
    pub const ZERO: EnergyRecord = EnergyRecord {
        total_mwh: 0,
        session_mwh: 0,
        session_time_s: 0,
        session_open: false,
        importable: true,
    };
}

/// The meter at boot (D4): the saved one, or zeros. `unreadable` raises the warning
/// `energy_meter_unreadable` until a save succeeds; an absent record raises nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnergyBoot {
    pub record: EnergyRecord,
    pub unreadable: bool,
}

impl EnergyBoot {
    /// From the stored bytes (`None`: no such record) or from an already decoded result.
    pub fn from_decoded(decoded: Option<Result<EnergyRecord, DecodeError>>) -> EnergyBoot {
        match decoded {
            Some(Ok(record)) => EnergyBoot {
                record,
                unreadable: false,
            },
            None => EnergyBoot {
                record: EnergyRecord::ZERO,
                unreadable: false,
            },
            Some(Err(_)) => EnergyBoot {
                record: EnergyRecord::ZERO,
                unreadable: true,
            },
        }
    }

    pub fn load(stored: Option<&[u8]>) -> EnergyBoot {
        EnergyBoot::from_decoded(stored.map(decode_energy))
    }
}

/// A decoded, valid record.
// No allocator in this crate: boxing the system record is not available.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Record {
    User(UserRecord),
    Installer(Installer),
    System(SystemConfig),
    Credentials(Credentials),
    Provisioning(Provisioning),
    Energy(EnergyRecord),
    Mqtt(MqttSettings),
}

impl Record {
    pub fn key(&self) -> RecordKey {
        match self {
            Record::User(_) => RecordKey::User,
            Record::Installer(_) => RecordKey::Installer,
            Record::System(_) => RecordKey::System,
            Record::Credentials(_) => RecordKey::Credentials,
            Record::Provisioning(_) => RecordKey::Provisioning,
            Record::Energy(_) => RecordKey::Energy,
            Record::Mqtt(_) => RecordKey::Mqtt,
        }
    }
}

/// `ChargerConfig` from the stored records: the heartbeat and every other link setting
/// stay at their defaults (design D3, review item 5); only the voltage comes from `system`.
/// `None` (no readable installer record) gives the fail-safe 0 mA, which closes the gate
/// "installer configuration invalid" (design D4).
/// The phase count is the stored one, 1 without a readable record.
pub fn charger_config(installer: Option<&Installer>, system: &SystemConfig) -> ChargerConfig {
    let mut cfg = ChargerConfig::new(installer.map_or(0, Installer::max_current_ma));
    cfg.installer_phases = installer.map_or(1, Installer::phases);
    cfg.link.voltage_mv = system.nominal_voltage_mv;
    cfg
}

/// Validate, then serialise as the current schema version (a user record without a session limit
/// nor a schedule: v1, without a schedule: v2; an installer record without solar settings: v3).
pub fn encode(record: &Record) -> Result<RecordBytes, FieldError> {
    let version = match record {
        Record::User(u) => u.version(),
        Record::Installer(i) => i.newest_version(),
        _ => current_version(record.key()),
    };
    encode_version(record, version)
}

/// Validate, then serialise in `version` (m1-ota D7: before the image mark an existing record
/// is rewritten in the version it was read in). One payload per version this image writes:
/// the one of [`current_version`], and installer v1 to v3 for a value they hold whole
/// (`Installer::fits`). A user record has one version per value (`UserRecord::version`).
pub fn encode_version(record: &Record, version: u8) -> Result<RecordBytes, FieldError> {
    let unknown = || FieldError::format("record", "unknown version");
    let writable = match record {
        Record::User(u) => version == u.version(),
        Record::Installer(i) => i.fits(version),
        _ => version == current_version(record.key()),
    };
    if !writable {
        return Err(unknown());
    }
    let mut payload = [0u8; MAX_RECORD_LEN - HEADER_LEN - CRC_LEN];
    let used = match record {
        Record::User(u) => user_payload(u, version, &mut payload)?,
        Record::Installer(i) => {
            validate_installer(i.max_current_ma, i.phases)?;
            validate_stored_shedding(&i.shedding)?;
            validate_stored_solar(&i.solar)?;
            let max_current_ma = i.max_current_ma;
            let v3 = InstallerV3 {
                v2: InstallerV2 {
                    max_current_ma,
                    phases: i.phases,
                },
                shedding: shedding_to_dto(&i.shedding),
            };
            match version {
                1 => to_payload(&InstallerV1 { max_current_ma }, &mut payload)?,
                2 => to_payload(&v3.v2, &mut payload)?,
                3 => to_payload(&v3, &mut payload)?,
                _ => {
                    let solar = solar_to_dto(&i.solar);
                    to_payload(&InstallerV4 { v3, solar }, &mut payload)?
                }
            }
        }
        Record::System(s) => {
            let dto = system_to_dto(s)?;
            to_payload(&dto, &mut payload)?
        }
        Record::Credentials(c) => {
            validate_pin_record(&c.installer_pin)?;
            to_payload(
                &CredentialsV1 {
                    alg: c.installer_pin.alg,
                    iterations: c.installer_pin.iterations,
                    salt: c.installer_pin.salt,
                    hash: c.installer_pin.hash,
                },
                &mut payload,
            )?
        }
        Record::Provisioning(p) => {
            let dto = provisioning_to_dto(p)?;
            to_payload(&dto, &mut payload)?
        }
        Record::Energy(e) => to_payload(
            &EnergyV1 {
                total_mwh: e.total_mwh,
                session_mwh: e.session_mwh,
                session_time_s: e.session_time_s,
                session_open: e.session_open,
                importable: e.importable,
            },
            &mut payload,
        )?,
        Record::Mqtt(m) => to_payload(&mqtt_v5(mqtt_to_dto(m)?, m), &mut payload)?,
    };
    let mut out = RecordBytes::new();
    let too_big = || FieldError::format("record", "does not fit in 560 bytes");
    out.push(record.key() as u8).map_err(|_| too_big())?;
    out.push(version).map_err(|_| too_big())?;
    out.extend_from_slice(&payload[..used])
        .map_err(|_| too_big())?;
    let crc = crc32(&out);
    out.extend_from_slice(&crc.to_le_bytes())
        .map_err(|_| too_big())?;
    Ok(out)
}

#[inline(never)]
fn user_payload(u: &UserRecord, version: u8, buf: &mut [u8]) -> Result<usize, FieldError> {
    validate_user_record(u)?;
    let v1 = user_to_dto(&u.settings);
    if version == USER_VERSION_WITHOUT_LIMIT {
        return to_payload(&v1, buf);
    }
    let v2 = UserV2 {
        v1,
        session_limit: u.limit.as_ref().map(limit_to_dto),
    };
    if version == USER_VERSION_WITH_LIMIT {
        return to_payload(&v2, buf);
    }
    let schedule = schedule_to_dto(&u.schedule)?;
    to_payload(&UserV3 { v2, schedule }, buf)
}

fn mqtt_v5(v3: MqttV3, m: &MqttSettings) -> MqttV5 {
    MqttV5 {
        v4: MqttV4 {
            v3,
            battery_power_topic: m.measurements.battery_power_topic.clone(),
            solar_power_topic: m.measurements.solar_power_topic.clone(),
        },
        home_assistant: m.home_assistant,
        accept_commands: m.accept_commands,
    }
}

/// The length the MQTT record of `m` would have, envelope included, above [`MAX_RECORD_LEN`] or
/// not: how much the texts are too long together (m2-solar-divert D8). An invalid `m` is refused
/// as [`encode`] refuses it.
#[inline(never)]
pub(crate) fn mqtt_record_len(m: &MqttSettings) -> Result<usize, FieldError> {
    let payload = postcard::experimental::serialized_size(&mqtt_v5(mqtt_to_dto(m)?, m));
    // Cannot fail: counting bytes needs no buffer.
    let payload = payload.map_err(|_| FieldError::format("record", "cannot be serialised"))?;
    Ok(HEADER_LEN + payload + CRC_LEN)
}

fn to_payload<T: serde::Serialize>(v: &T, buf: &mut [u8]) -> Result<usize, FieldError> {
    postcard::to_slice(v, buf)
        .map(|s| s.len())
        .map_err(|_| FieldError::format("record", "does not fit in 560 bytes"))
}

/// Check the envelope stored under `key`: length, CRC, key and version. Returns the
/// version and the payload. Total over arbitrary bytes.
fn open(key: RecordKey, bytes: &[u8]) -> Result<(u8, &[u8]), DecodeError> {
    if bytes.len() < HEADER_LEN + CRC_LEN {
        return Err(DecodeError::TooShort);
    }
    if bytes.len() > MAX_RECORD_LEN {
        return Err(DecodeError::TooLong);
    }
    let (body, crc_bytes) = bytes.split_at(bytes.len() - CRC_LEN);
    let stored = crc_bytes
        .try_into()
        .map(u32::from_le_bytes)
        .map_err(|_| DecodeError::TooShort)?;
    if crc32(body) != stored {
        return Err(DecodeError::BadCrc);
    }
    let [stored_key, version, payload @ ..] = body else {
        return Err(DecodeError::TooShort);
    };
    if *stored_key != key as u8 {
        return Err(DecodeError::WrongKey);
    }
    match *version {
        0 => Err(DecodeError::UnknownVersion(0)),
        v if v > current_version(key) => Err(DecodeError::NewerVersion(v)),
        v => Ok((v, payload)),
    }
}

/// The version byte of an envelope; meaningful once the record decoded.
pub(crate) fn envelope_version(bytes: &[u8]) -> Option<u8> {
    bytes.get(1).copied()
}

/// Total over arbitrary bytes: never panics. `key` is the key the bytes were stored under.
/// Kept for fuzzing and generic code; prefer the typed decoders.
pub fn decode(key: RecordKey, bytes: &[u8]) -> Result<Record, DecodeError> {
    match key {
        RecordKey::User => decode_user_record(bytes).map(Record::User),
        RecordKey::Installer => decode_installer(bytes).map(Record::Installer),
        RecordKey::System => decode_system(bytes).map(Record::System),
        RecordKey::Credentials => decode_credentials(bytes).map(Record::Credentials),
        RecordKey::Provisioning => decode_provisioning(bytes).map(Record::Provisioning),
        RecordKey::Energy => decode_energy(bytes).map(Record::Energy),
        RecordKey::Mqtt => decode_mqtt(bytes).map(Record::Mqtt),
    }
}

/// The settings of the user record; [`decode_user_record`] gives the rest too.
pub fn decode_user(bytes: &[u8]) -> Result<UserSettings, DecodeError> {
    decode_user_record(bytes).map(|u| u.settings)
}

/// The user record. One arm per released version (design D5). A session limit out of range or of an
/// unknown kind, a slot or a zone that is not valid, or mode Scheduled without a schedule that is on
/// makes the whole record unreadable.
// The decoders and the `*_to_dto` builders are `#[inline(never)]`: boot code and rare writes, which
// `ConfigManager::load` and `encode_version` would otherwise carry as inlined copies (about 5.4 KB of
// image on `release esp32`, m2-mqtt-client D2, task 5.9).
#[inline(never)]
pub fn decode_user_record(bytes: &[u8]) -> Result<UserRecord, DecodeError> {
    let (dto, limit, schedule) = match open(RecordKey::User, bytes)? {
        (USER_VERSION_WITHOUT_LIMIT, payload) => {
            (parse::<UserV1>(payload)?, None, Schedule::default())
        }
        (USER_VERSION_WITH_LIMIT, payload) => {
            let v2 = parse::<UserV2>(payload)?;
            (v2.v1, v2.session_limit, Schedule::default())
        }
        (USER_VERSION_WITH_SCHEDULE, payload) => {
            let v3 = parse::<UserV3>(payload)?;
            let schedule = schedule_from_dto(&v3.schedule)?;
            (v3.v2.v1, v3.v2.session_limit, schedule)
        }
        (v, _) => return Err(DecodeError::UnknownVersion(v)),
    };
    let record = UserRecord {
        settings: user_from_dto(dto),
        limit: limit.map(|d| limit_from_dto(&d)),
        schedule,
    };
    validate_user_record(&record).map_err(DecodeError::Invalid)?;
    Ok(record)
}

/// The installer record. v1 predates the phase count: it reads as single-phase, defaulted (D9). v1
/// and v2 predate the shedding settings, which read as disabled (m2-load-shedding D8), and v1 to v3
/// the solar settings, which read as their defaults (m2-solar-divert D7).
#[inline(never)]
pub fn decode_installer(bytes: &[u8]) -> Result<Installer, DecodeError> {
    match open(RecordKey::Installer, bytes)? {
        (1, payload) => {
            let d = parse::<InstallerV1>(payload)?;
            let i = validate_installer(d.max_current_ma, 1).map_err(DecodeError::Invalid)?;
            Ok(Installer {
                phases_defaulted: true,
                ..i
            })
        }
        (2, payload) => {
            let d = parse::<InstallerV2>(payload)?;
            validate_installer(d.max_current_ma, d.phases).map_err(DecodeError::Invalid)
        }
        (3, payload) => installer_from_v3(&parse::<InstallerV3>(payload)?),
        (4, payload) => {
            let d = parse::<InstallerV4>(payload)?;
            let i = installer_from_v3(&d.v3)?;
            let solar = solar_from_dto(&d.solar)?;
            validate_stored_solar(&solar).map_err(DecodeError::Invalid)?;
            Ok(i.with_solar(solar))
        }
        (v, _) => Err(DecodeError::UnknownVersion(v)),
    }
}

fn installer_from_v3(d: &InstallerV3) -> Result<Installer, DecodeError> {
    let i = validate_installer(d.v2.max_current_ma, d.v2.phases).map_err(DecodeError::Invalid)?;
    let shedding = shedding_from_dto(&d.shedding)?;
    validate_stored_shedding(&shedding).map_err(DecodeError::Invalid)?;
    Ok(i.with_shedding(shedding))
}

#[inline(never)]
pub fn decode_system(bytes: &[u8]) -> Result<SystemConfig, DecodeError> {
    decode_system_report(bytes).map(|r| r.config)
}

/// A readable system record, and whether its extra host names were dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedSystem {
    pub config: SystemConfig,
    /// The stored list broke the current rule and was replaced by an empty one (design
    /// D3); the manager raises `extra_host_names_dropped`.
    pub extra_host_names_dropped: bool,
}

/// Like [`decode_system`]. A list breaking the extra host name rule does not make the
/// record unreadable: it is emptied, which fails closed (fewer allowed names). A record
/// that does not decode (more than 4 names, a name over 64 bytes) stays unreadable.
#[inline(never)]
pub fn decode_system_report(bytes: &[u8]) -> Result<DecodedSystem, DecodeError> {
    match open(RecordKey::System, bytes)? {
        (1, payload) => {
            let d = parse::<SystemV1>(payload)?;
            let names = name_refs(&d.extra_host_names);
            let dropped = !names.iter().all(|n| is_valid_host_name(n));
            let kept: &[&str] = if dropped { &[] } else { &names };
            let config = validate_system(&SystemInput {
                nominal_voltage_mv: d.nominal_voltage_mv,
                hostname: &d.hostname,
                wifi_ssid: &d.wifi_ssid,
                wifi_psk: &d.wifi_psk,
                sntp_server: &d.sntp_server,
                extra_host_names: kept,
            })
            .map_err(DecodeError::Invalid)?;
            Ok(DecodedSystem {
                config,
                extra_host_names_dropped: dropped,
            })
        }
        (v, _) => Err(DecodeError::UnknownVersion(v)),
    }
}

fn name_refs(names: &Vec<String<64>, 4>) -> Vec<&str, 4> {
    // Cannot overflow: the source holds at most 4.
    names.iter().map(String::as_str).collect()
}

#[inline(never)]
pub fn decode_credentials(bytes: &[u8]) -> Result<Credentials, DecodeError> {
    match open(RecordKey::Credentials, bytes)? {
        (1, payload) => {
            let d = parse::<CredentialsV1>(payload)?;
            let pin = PinRecord {
                alg: d.alg,
                iterations: d.iterations,
                salt: d.salt,
                hash: d.hash,
            };
            validate_pin_record(&pin).map_err(DecodeError::Invalid)?;
            Ok(Credentials { installer_pin: pin })
        }
        (v, _) => Err(DecodeError::UnknownVersion(v)),
    }
}

#[inline(never)]
pub fn decode_provisioning(bytes: &[u8]) -> Result<Provisioning, DecodeError> {
    match open(RecordKey::Provisioning, bytes)? {
        (1, payload) => {
            let d = parse::<ProvisioningV1>(payload)?;
            validate_ap_psk(&d.ap_psk).map_err(DecodeError::Invalid)?;
            let ap_psk = Secret::from_bytes(d.ap_psk.as_bytes()).ok_or(DecodeError::Payload)?;
            Ok(Provisioning { ap_psk })
        }
        (v, _) => Err(DecodeError::UnknownVersion(v)),
    }
}

/// The energy record. Any value is a valid meter: there is no range to check.
#[inline(never)]
pub fn decode_energy(bytes: &[u8]) -> Result<EnergyRecord, DecodeError> {
    match open(RecordKey::Energy, bytes)? {
        (1, payload) => {
            let d = parse::<EnergyV1>(payload)?;
            Ok(EnergyRecord {
                total_mwh: d.total_mwh,
                session_mwh: d.session_mwh,
                session_time_s: d.session_time_s,
                session_open: d.session_open,
                importable: d.importable,
            })
        }
        (v, _) => Err(DecodeError::UnknownVersion(v)),
    }
}

/// The MQTT record. A record that breaks the validation rules is unreadable, like any other.
#[inline(never)]
pub fn decode_mqtt(bytes: &[u8]) -> Result<MqttSettings, DecodeError> {
    match open(RecordKey::Mqtt, bytes)? {
        // One DTO is live whichever arm runs (A34): the v1 payload is read first, and what follows
        // it says which version it is. A v2 record is that payload plus one bool byte (A31), a v3
        // record a v2 one plus a topic, a v4 record a v3 one plus two topics, a v5 record a v4 one
        // plus two bool bytes; a byte other than 0 or 1, a missing one or a longer tail is
        // `Payload`, as `parse` would say.
        (v @ 1..=5, payload) => {
            let (v1, rest): (MqttV1, &[u8]) =
                postcard::take_from_bytes(payload).map_err(|_| DecodeError::Payload)?;
            let none = MqttTopic::new;
            let off = (false, false);
            let (use_retained, later, options) = match (v, rest) {
                (1, []) => (false, [none(), none(), none()], off),
                (2, [flag @ (0 | 1)]) => (*flag == 1, [none(), none(), none()], off),
                (3, [flag @ (0 | 1), topic @ ..]) => {
                    (*flag == 1, [parse(topic)?, none(), none()], off)
                }
                (4, [flag @ (0 | 1), topics @ ..]) => (*flag == 1, parse(topics)?, off),
                (5, [flag @ (0 | 1), tail @ ..]) => {
                    let (topics, home_assistant, accept_commands) = parse(tail)?;
                    (*flag == 1, topics, (home_assistant, accept_commands))
                }
                _ => return Err(DecodeError::Payload),
            };
            mqtt_from_dto(v1, use_retained, later, options)
        }
        (v, _) => Err(DecodeError::UnknownVersion(v)),
    }
}

fn mqtt_from_dto(
    d: MqttV1,
    use_retained: bool,
    // The topics added after v2: dynamic power limit, battery power, solar power for the car.
    [grid_power_limit_topic, battery_power_topic, solar_power_topic]: [MqttTopic; 3],
    // Added by v5: the Home Assistant and command options.
    (home_assistant, accept_commands): (bool, bool),
) -> Result<MqttSettings, DecodeError> {
    let protocol = match d.protocol {
        MqttProtocolV1::V5 => MqttProtocol::V5,
        MqttProtocolV1::V3_1_1 => MqttProtocol::V3_1_1,
    };
    let settings = MqttSettings {
        enabled: d.enabled,
        host: d.host,
        port: d.port,
        protocol,
        client_id: d.client_id,
        user: d.user,
        password: Secret::from_bytes(d.password.as_bytes()).ok_or(DecodeError::Payload)?,
        base_topic: d.base_topic,
        home_assistant,
        accept_commands,
        measurements: MqttMeasurements {
            grid_power_topic: d.grid_power_topic,
            grid_current_l1_topic: d.grid_current_l1_topic,
            grid_current_l2_topic: d.grid_current_l2_topic,
            grid_current_l3_topic: d.grid_current_l3_topic,
            grid_voltage_topic: d.grid_voltage_topic,
            use_retained,
            grid_power_limit_topic,
            battery_power_topic,
            solar_power_topic,
        },
    };
    validate_mqtt_fields(&settings).map_err(DecodeError::Invalid)?;
    Ok(settings)
}

fn parse<'a, T: serde::Deserialize<'a>>(payload: &'a [u8]) -> Result<T, DecodeError> {
    let (v, rest) = postcard::take_from_bytes(payload).map_err(|_| DecodeError::Payload)?;
    if rest.is_empty() {
        Ok(v)
    } else {
        Err(DecodeError::Payload)
    }
}

#[inline(never)]
fn user_to_dto(u: &UserSettings) -> UserV1 {
    UserV1 {
        mode: match u.mode {
            Mode::Normal => ModeV1::Normal,
            Mode::Off => ModeV1::Off,
            Mode::Solar => ModeV1::Solar,
            Mode::Scheduled => ModeV1::Scheduled,
        },
        permanent_ma: u.permanent_ma,
        temporary: u.temporary.map(|t| TemporaryV1 {
            limit_ma: t.limit_ma,
            set_at_unix_s: t.set_at_unix_s,
            until_unix_s: t.until_unix_s,
        }),
    }
}

fn limit_to_dto(l: &SessionLimit) -> SessionLimitV1 {
    SessionLimitV1 {
        value: match l.value {
            LimitValue::DurationS(s) => LimitValueV1::DurationS(s),
            LimitValue::EnergyWh(wh) => LimitValueV1::EnergyWh(wh),
        },
        from: l.from,
        reached: l.reached,
    }
}

fn limit_from_dto(d: &SessionLimitV1) -> SessionLimit {
    SessionLimit {
        value: match d.value {
            LimitValueV1::DurationS(s) => LimitValue::DurationS(s),
            LimitValueV1::EnergyWh(wh) => LimitValue::EnergyWh(wh),
        },
        from: d.from,
        reached: d.reached,
    }
}

fn schedule_to_dto(s: &Schedule) -> Result<ScheduleV1, FieldError> {
    let change = |c: &Change| ChangeV1 {
        month: c.month,
        week: c.week,
        weekday: c.weekday,
        minute: c.minute,
    };
    let zone = |z: &Zone| -> Result<ZoneV1, FieldError> {
        // Cannot fail: both names hold as many bytes.
        let name = String::try_from(z.name.as_str())
            .map_err(|_| FieldError::length("time_zone", 1, MAX_ZONE_NAME_BYTES))?;
        Ok(ZoneV1 {
            name,
            offset_min: z.offset_min,
            summer: z.summer.as_ref().map(|s| SummerV1 {
                offset_min: s.offset_min,
                start: change(&s.start),
                end: change(&s.end),
            }),
        })
    };
    Ok(ScheduleV1 {
        enabled: s.enabled,
        // Cannot overflow: the source holds at most `MAX_SLOTS`.
        slots: s
            .slots
            .as_slice()
            .iter()
            .map(|s| SlotV1 {
                days: s.days,
                start_minute: s.start_minute,
                end_minute: s.end_minute,
            })
            .collect(),
        sun_outside: s.sun_outside,
        goal_wh: s.goal_wh,
        zone: s.zone.as_ref().map(zone).transpose()?,
    })
}

/// The values are not checked here, except the name of the zone.
fn schedule_from_dto(d: &ScheduleV1) -> Result<Schedule, DecodeError> {
    let change = |c: &ChangeV1| Change {
        month: c.month,
        week: c.week,
        weekday: c.weekday,
        minute: c.minute,
    };
    let zone = |z: &ZoneV1| -> Result<Zone, DecodeError> {
        Ok(Zone {
            name: ZoneName::new(&z.name).ok_or(DecodeError::Payload)?,
            offset_min: z.offset_min,
            summer: z.summer.as_ref().map(|s| Summer {
                offset_min: s.offset_min,
                start: change(&s.start),
                end: change(&s.end),
            }),
        })
    };
    let slots: Vec<Slot, MAX_SLOTS> = d
        .slots
        .iter()
        .map(|s| Slot {
            days: s.days,
            start_minute: s.start_minute,
            end_minute: s.end_minute,
        })
        .collect();
    Ok(Schedule {
        enabled: d.enabled,
        slots: Slots::new(&slots).ok_or(DecodeError::Payload)?,
        sun_outside: d.sun_outside,
        goal_wh: d.goal_wh,
        zone: d.zone.as_ref().map(zone).transpose()?,
    })
}

fn shedding_to_dto(s: &Shedding) -> SheddingV1 {
    SheddingV1 {
        enabled: s.enabled,
        power_limit_w: s.power_limit_w,
        current_limit_ma: s.current_limit_ma,
        refresh_delay_s: s.refresh_delay_s,
        fallback: match s.fallback {
            Fallback::Stop => 0,
            Fallback::Min => 1,
        },
        rise_filter_s: s.rise_filter_s,
    }
}

fn shedding_from_dto(d: &SheddingV1) -> Result<Shedding, DecodeError> {
    Ok(Shedding {
        enabled: d.enabled,
        power_limit_w: d.power_limit_w,
        current_limit_ma: d.current_limit_ma,
        refresh_delay_s: d.refresh_delay_s,
        fallback: match d.fallback {
            0 => Fallback::Stop,
            1 => Fallback::Min,
            _ => return Err(DecodeError::Payload),
        },
        rise_filter_s: d.rise_filter_s,
    })
}

fn solar_to_dto(s: &Solar) -> SolarV1 {
    SolarV1 {
        enabled: s.enabled,
        reference: match s.reference {
            Reference::Grid => 0,
            Reference::SolarPower => 1,
        },
        accepted_w: s.accepted_w,
        hold_s: s.hold_s,
        battery: match s.battery {
            Battery::None => 0,
            Battery::BatteryFirst => 1,
            Battery::CarFirst => 2,
        },
    }
}

fn solar_from_dto(d: &SolarV1) -> Result<Solar, DecodeError> {
    Ok(Solar {
        enabled: d.enabled,
        reference: match d.reference {
            0 => Reference::Grid,
            1 => Reference::SolarPower,
            _ => return Err(DecodeError::Payload),
        },
        accepted_w: d.accepted_w,
        hold_s: d.hold_s,
        battery: match d.battery {
            0 => Battery::None,
            1 => Battery::BatteryFirst,
            2 => Battery::CarFirst,
            _ => return Err(DecodeError::Payload),
        },
    })
}

fn user_from_dto(d: UserV1) -> UserSettings {
    UserSettings {
        mode: match d.mode {
            ModeV1::Normal => Mode::Normal,
            ModeV1::Off => Mode::Off,
            ModeV1::Solar => Mode::Solar,
            ModeV1::Scheduled => Mode::Scheduled,
        },
        permanent_ma: d.permanent_ma,
        temporary: d.temporary.map(|t| TemporarySetting {
            limit_ma: t.limit_ma,
            set_at_unix_s: t.set_at_unix_s,
            until_unix_s: t.until_unix_s,
        }),
    }
}

#[inline(never)]
fn system_to_dto(s: &SystemConfig) -> Result<SystemV1, FieldError> {
    let psk = core::str::from_utf8(s.wifi_psk.expose())
        .map_err(|_| FieldError::format("wifi_psk", "printable ASCII"))?;
    // Re-validate: the fields are public, so the value may not come from `validate_system`.
    validate_system(&SystemInput {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: &s.hostname,
        wifi_ssid: &s.wifi_ssid,
        wifi_psk: psk,
        sntp_server: &s.sntp_server,
        extra_host_names: &name_refs(&s.extra_host_names),
    })?;
    Ok(SystemV1 {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: s.hostname.clone(),
        wifi_ssid: s.wifi_ssid.clone(),
        wifi_psk: String::try_from(psk).map_err(|_| FieldError::length("wifi_psk", 0, 63))?,
        sntp_server: s.sntp_server.clone(),
        extra_host_names: s.extra_host_names.clone(),
    })
}

#[inline(never)]
fn mqtt_to_dto(m: &MqttSettings) -> Result<MqttV3, FieldError> {
    // Re-validate: the fields are public, so the value may not come from `validate_mqtt`.
    validate_mqtt_fields(m)?;
    let password = core::str::from_utf8(m.password.expose())
        .ok()
        .and_then(|p| String::try_from(p).ok())
        .ok_or(FieldError::length("password", 0, 64))?;
    Ok(MqttV3 {
        v2: MqttV2 {
            v1: MqttV1 {
                enabled: m.enabled,
                host: m.host.clone(),
                port: m.port,
                protocol: match m.protocol {
                    MqttProtocol::V5 => MqttProtocolV1::V5,
                    MqttProtocol::V3_1_1 => MqttProtocolV1::V3_1_1,
                },
                client_id: m.client_id.clone(),
                user: m.user.clone(),
                password,
                base_topic: m.base_topic.clone(),
                grid_power_topic: m.measurements.grid_power_topic.clone(),
                grid_current_l1_topic: m.measurements.grid_current_l1_topic.clone(),
                grid_current_l2_topic: m.measurements.grid_current_l2_topic.clone(),
                grid_current_l3_topic: m.measurements.grid_current_l3_topic.clone(),
                grid_voltage_topic: m.measurements.grid_voltage_topic.clone(),
            },
            use_retained: m.measurements.use_retained,
        },
        grid_power_limit_topic: m.measurements.grid_power_limit_topic.clone(),
    })
}

#[inline(never)]
fn provisioning_to_dto(p: &Provisioning) -> Result<ProvisioningV1, FieldError> {
    let psk = core::str::from_utf8(p.ap_psk.expose())
        .map_err(|_| FieldError::format("ap_psk", "printable ASCII"))?;
    validate_ap_psk(psk)?;
    Ok(ProvisioningV1 {
        ap_psk: String::try_from(psk).map_err(|_| FieldError::length("ap_psk", 8, 63))?,
    })
}
