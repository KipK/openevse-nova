//! The settings that Nova stores, and their conversion to and from the records of the flash.
//! [`crate::schema`] says what each record holds, [`crate::codec`] how it is written.
use core::fmt;

use evse_core::charger::{
    ChargerConfig, LimitValue, Mode, SessionLimit, TemporarySetting, UserSettings, WakeOptions,
};
use evse_core::measurement::RangeUnit;
use evse_core::schedule::{Change, Schedule, Slot, Slots, Summer, Zone, ZoneName, MAX_SLOTS};
use evse_core::screen::DisplayText;
use evse_core::shedding::{Fallback, Settings as Shedding};
use evse_core::solar::{Battery, Reference, Settings as Solar};
use evse_core::status_led::Settings as LedSettings;
use heapless::{String, Vec};

use crate::codec::{self, RecordBytes, Stored};
use crate::error::{DecodeError, FieldError};
use crate::pages::Pages;
use crate::rfid::{Badge, RfidSettings};
use crate::schema::{
    self, CredentialsEntries, EnergyEntries, InputTokenEntries, InstallerEntries, MqttEntries,
    ProvisioningEntries, RfidEntries, SystemEntries, UserEntries, VehicleEntries,
};
use crate::secret::Secret;
use crate::validate::{
    is_valid_host_name, validate_ap_psk, validate_installer, validate_led, validate_mqtt_fields,
    validate_pin_record, validate_rfid, validate_session_limit, validate_stored_shedding,
    validate_stored_solar, validate_system, validate_user_record, validate_vehicle_fields,
    SystemInput, EXTRA_HOST_NAMES_MAX, HOST_NAME_MAX_LEN,
};

/// The highest version of `key`'s record that this firmware writes and reads: the one of the schema.
/// A higher one reads as unreadable (`NewerVersion`).
pub const fn current_version(key: RecordKey) -> u8 {
    match key {
        RecordKey::User => schema::User::VERSION,
        RecordKey::Installer => schema::Installer::VERSION,
        RecordKey::System => schema::System::VERSION,
        RecordKey::Credentials => schema::Credentials::VERSION,
        RecordKey::Provisioning => schema::Provisioning::VERSION,
        RecordKey::Energy => schema::Energy::VERSION,
        RecordKey::Mqtt => schema::Mqtt::VERSION,
        RecordKey::Vehicle => schema::Vehicle::VERSION,
        RecordKey::Rfid => schema::Rfid::VERSION,
        RecordKey::InputToken => schema::InputToken::VERSION,
    }
}

/// The user record's value: what is compared and written as one. The settings and the session limit
/// come from the charger, apart (m2-session-limits D6), the schedule from the API
/// (m2-schedule-boost D8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserRecord {
    pub settings: UserSettings,
    pub limit: Option<SessionLimit>,
    pub schedule: Schedule,
    /// The start given to the car that is connected (`Charger::start_given`).
    pub start_given: bool,
}

/// Without a session limit, a schedule nor a start.
impl From<UserSettings> for UserRecord {
    fn from(settings: UserSettings) -> UserRecord {
        UserRecord {
            settings,
            limit: None,
            schedule: Schedule::default(),
            start_given: false,
        }
    }
}

/// Nominal voltage when the system record is absent or unreadable (design D4).
pub const DEFAULT_NOMINAL_VOLTAGE_MV: u32 = 230_000;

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
    /// The vehicle topics (m3-vehicle-data D5). Optional, as the MQTT settings.
    Vehicle = 8,
    /// The access settings and the badges (m4-rfid D5). Optional, as the vehicle topics: an
    /// unreadable one blocks access, never the image mark.
    Rfid = 9,
    /// The verifier of the input token (m3-http-inputs D3). Optional: without a readable one no
    /// report is accepted, and the image mark goes on.
    InputToken = 10,
}

impl RecordKey {
    pub const ALL: [RecordKey; 10] = [
        RecordKey::User,
        RecordKey::Installer,
        RecordKey::System,
        RecordKey::Credentials,
        RecordKey::Provisioning,
        RecordKey::Energy,
        RecordKey::Mqtt,
        RecordKey::Vehicle,
        RecordKey::Rfid,
        RecordKey::InputToken,
    ];

    /// An unreadable record of this kind keeps a new image from being marked valid. Not the
    /// meter (m2-phases-energy-meter D4) nor the MQTT settings (m2-mqtt-client D7), the vehicle
    /// topics, the badges (m4-rfid D5) and the input token: an optional feature never blocks the mark.
    pub const fn gates_image_mark(self) -> bool {
        !matches!(
            self,
            RecordKey::Energy
                | RecordKey::Mqtt
                | RecordKey::Vehicle
                | RecordKey::Rfid
                | RecordKey::InputToken
        )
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

/// Longest measurement topic, in bytes. Eight do not always fit in the record with the connection
/// texts (m2-solar-divert D8): `mqtt_record_len` says by how much.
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
    /// The readings that come over HTTP, which have no topic: bit n for the n-th of
    /// [`Self::topics`].
    pub http_inputs: u8,
    /// The "limit exceeded" signal of load shedding, which is not one of [`Self::topics`].
    pub overrun: OverrunSignal,
}

/// Bounds and default of [`OverrunSignal::delay_s`] (`m5-overrun-signal` D6).
pub const OVERRUN_DELAY_MIN_S: u8 = 10;
pub const OVERRUN_DELAY_MAX_S: u8 = 60;
pub const OVERRUN_DELAY_DEFAULT_S: u8 = 15;

/// Where the overrun signal comes from, a topic or HTTP and never both, and how long load shedding
/// waits for a reading behind it. The default, no source and 15 s, is not stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverrunSignal {
    pub topic: MqttTopic,
    pub http: bool,
    pub delay_s: u8,
}

impl Default for OverrunSignal {
    fn default() -> Self {
        OverrunSignal {
            topic: MqttTopic::new(),
            http: false,
            delay_s: OVERRUN_DELAY_DEFAULT_S,
        }
    }
}

impl MqttMeasurements {
    /// How many topics [`Self::topics`] holds.
    pub const TOPIC_COUNT: usize = 8;

    /// The measurement topics with their field names, in the order of the first `Quantity`: grid
    /// power, current L1, L2, L3, voltage, dynamic power limit, battery power, solar power for the
    /// car.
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

    /// [`Self::topics`], then the one of the overrun signal: every topic that the rules of a topic
    /// hold for.
    pub(crate) fn all_topics(&self) -> [(&'static str, &str); Self::TOPIC_COUNT + 1] {
        let signal = ("grid_overrun_topic", self.overrun.topic.as_str());
        let topics = self.topics();
        core::array::from_fn(|n| topics.get(n).copied().unwrap_or(signal))
    }
}

/// The topics on which Nova reads what the car says of itself (m3-vehicle-data D5). Built by
/// `validate_vehicle` or a decoder; the default, no topic in km, is what an absent or an unreadable
/// record gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VehicleSettings {
    pub soc_topic: MqttTopic,
    pub range_topic: MqttTopic,
    /// Of the values that arrive on `range_topic`.
    pub range_unit: RangeUnit,
    pub charge_time_left_topic: MqttTopic,
    /// Where the car stops by itself.
    pub charge_limit_topic: MqttTopic,
    /// The readings that come over HTTP, as in [`MqttMeasurements`].
    pub http_inputs: u8,
}

impl VehicleSettings {
    /// The topics with their field names, in the order of `Quantity::VEHICLE`.
    pub fn topics(&self) -> [(&'static str, &str); 4] {
        [
            ("soc_topic", &self.soc_topic),
            ("range_topic", &self.range_topic),
            ("charge_time_left_topic", &self.charge_time_left_topic),
            ("charge_limit_topic", &self.charge_limit_topic),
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
    /// Connect to the broker over verified TLS only (`m6-mqtt-tls`). Off by default.
    pub tls: bool,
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
            tls: false,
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

    /// The stored load shedding settings (m2-load-shedding D8).
    pub fn shedding(&self) -> Shedding {
        self.shedding
    }

    /// The same limits with other shedding settings (checked by the encoder).
    pub fn with_shedding(self, shedding: Shedding) -> Installer {
        Installer { shedding, ..self }
    }

    /// The stored solar settings (m2-solar-divert D7).
    pub fn solar(&self) -> Solar {
        self.solar
    }

    /// The same limits with other solar settings (checked by the encoder).
    pub fn with_solar(self, solar: Solar) -> Installer {
        Installer { solar, ..self }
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
    /// The voltage is the default because the stored record was unreadable. Stored with the record,
    /// so that a write of its other parts does not turn the default into a choice: only a write of
    /// the voltage clears it.
    pub voltage_lost: bool,
    /// The list is empty because the stored one broke the rule (design D3). Stored as well: only a
    /// write of the list clears it.
    pub extra_host_names_dropped: bool,
    /// The status LEDs of the Wi-Fi board (`m4-status-led` D6). A change applies once stored.
    pub led: LedSettings,
    /// Who writes the controller's display (`m4-controller-display` D10). A change applies once
    /// stored.
    pub display_text: DisplayText,
    /// The display that Nova writes goes dark while the LEDs rest (`m4-screen-at-rest`). A change
    /// applies once stored.
    pub display_off_at_rest: bool,
    /// Vehicle options that apply once stored, independently of MQTT.
    pub wake: WakeOptions,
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
            voltage_lost: false,
            extra_host_names_dropped: false,
            led: LedSettings::DEFAULT,
            display_text: DisplayText::Controller,
            display_off_at_rest: true,
            wake: WakeOptions::default(),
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
            .field("voltage_lost", &self.voltage_lost)
            .field("extra_host_names_dropped", &self.extra_host_names_dropped)
            .field("led", &self.led)
            .field("display_text", &self.display_text)
            .field("display_off_at_rest", &self.display_off_at_rest)
            .field("wake", &self.wake)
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

/// The installer PIN, and what it guards: in one record, so that the PIN is never read without the
/// choice, nor the choice without the PIN (m3-settings-by-subject D5).
#[derive(Clone, Debug)]
pub struct Credentials {
    pub installer_pin: PinRecord,
    /// The pages that do not ask for it.
    pub open_pages: Pages,
}

/// What is stored of the input token: the SHA-256 of its random bytes. No `PartialEq`, for the reason
/// of [`PinRecord`].
#[derive(Clone)]
pub struct InputVerifier {
    pub digest: [u8; 32],
}

impl fmt::Debug for InputVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InputVerifier(<redacted>)")
    }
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
    /// When the session opened, UTC; 0 when unknown.
    pub session_started_at_s: u32,
}

impl EnergyRecord {
    /// A meter never saved, or one that could not be read: 0, closed, importable.
    pub const ZERO: EnergyRecord = EnergyRecord {
        total_mwh: 0,
        session_mwh: 0,
        session_time_s: 0,
        session_open: false,
        importable: true,
        session_started_at_s: 0,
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
    Vehicle(VehicleSettings),
    Rfid(RfidSettings),
    InputToken(InputVerifier),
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
            Record::Vehicle(_) => RecordKey::Vehicle,
            Record::Rfid(_) => RecordKey::Rfid,
            Record::InputToken(_) => RecordKey::InputToken,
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

/// Both directions between a stored enum and the domain one: a variant missing on either side does
/// not compile.
macro_rules! same_variants {
    ($stored:ident, $domain:ident { $($variant:ident),* }) => {
        impl From<schema::$stored> for $domain {
            fn from(v: schema::$stored) -> $domain {
                match v {
                    $(schema::$stored::$variant => $domain::$variant,)*
                }
            }
        }

        impl From<$domain> for schema::$stored {
            fn from(v: $domain) -> schema::$stored {
                match v {
                    $($domain::$variant => schema::$stored::$variant,)*
                }
            }
        }
    };
}

same_variants!(
    Mode,
    Mode {
        Normal,
        Off,
        Solar,
        Scheduled
    }
);
same_variants!(SheddingFallback, Fallback { Stop, Min });
same_variants!(SolarReference, Reference { Grid, SolarPower });
same_variants!(
    SolarBattery,
    Battery {
        None,
        BatteryFirst,
        CarFirst
    }
);
same_variants!(MqttProtocol, MqttProtocol { V5, V3_1_1 });
same_variants!(RangeUnit, RangeUnit { Km, Mi });

/// Validate, then serialise.
pub fn encode(record: &Record) -> Result<RecordBytes, FieldError> {
    match record {
        Record::User(u) => encode_user(u),
        Record::Installer(i) => encode_installer(i),
        Record::System(s) => encode_system(s),
        Record::Credentials(c) => encode_credentials(c),
        Record::Provisioning(p) => encode_provisioning(p),
        Record::Energy(e) => encode_energy(e),
        Record::Mqtt(m) => encode_mqtt(m),
        Record::Vehicle(v) => encode_vehicle(v),
        Record::Rfid(r) => encode_rfid(r),
        Record::InputToken(v) => {
            let stored = schema::InputToken { digest: v.digest };
            codec::encode(&stored, &InputTokenEntries {})
        }
    }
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
        RecordKey::Vehicle => decode_vehicle(bytes).map(Record::Vehicle),
        RecordKey::Rfid => decode_rfid(bytes).map(Record::Rfid),
        RecordKey::InputToken => decode_input_token(bytes).map(Record::InputToken),
    }
}

// Each kind has its encoder and its decoder, which name every field and every entry: a new one that
// is forgotten does not compile. They are `#[inline(never)]`: boot code and rare writes, which their
// callers would otherwise carry as inlined copies (m2-mqtt-client D2, task 5.9).

// ---- user ----

#[inline(never)]
fn encode_user(u: &UserRecord) -> Result<RecordBytes, FieldError> {
    let change = |c: Change| schema::ClockChange {
        month: c.month,
        week: c.week,
        weekday: c.weekday,
        minute: c.minute,
    };
    let (session_limit, vehicle_limit) = u.limit.as_ref().map_or((None, None), stored_limit);
    let stored = schema::User {
        mode: u.settings.mode.into(),
        permanent_ma: u.settings.permanent_ma,
        temporary: u.settings.temporary.map(|t| schema::TemporaryLimit {
            limit_ma: t.limit_ma,
            set_at_unix_s: t.set_at_unix_s,
            until_unix_s: t.until_unix_s,
        }),
        session_limit,
        schedule_enabled: u.schedule.enabled,
        // Cannot overflow: the source holds at most `MAX_SLOTS`.
        schedule_slots: u
            .schedule
            .slots
            .as_slice()
            .iter()
            .map(|s| schema::Slot {
                days: s.days,
                start_minute: s.start_minute,
                end_minute: s.end_minute,
            })
            .collect(),
        schedule_sun_outside: u.schedule.sun_outside,
        schedule_goal_wh: u.schedule.goal_wh,
        time_zone: u.schedule.zone.as_ref().map(|z| schema::TimeZone {
            name: z.name.as_str(),
            offset_min: z.offset_min,
            summer: z.summer.map(|s| schema::SummerTime {
                offset_min: s.offset_min,
                start: change(s.start),
                end: change(s.end),
            }),
        }),
    };
    let validated = validate_user_record(u);
    let readable = |bytes: &[u8]| decode_user_record(bytes).is_ok();
    let entries = UserEntries {
        vehicle_limit,
        random_start_min: u.schedule.random_start_min,
        start_given: u.start_given,
    };
    codec::encode_despite_entries(&stored, &entries, validated, readable)
}

/// Where a session limit is stored: in the fixed part, or in its entry when it is one of the car.
fn stored_limit(
    limit: &SessionLimit,
) -> (Option<schema::SessionLimit>, Option<schema::VehicleLimit>) {
    let fixed = |value| {
        let SessionLimit { from, reached, .. } = *limit;
        let stored = schema::SessionLimit {
            value,
            from,
            reached,
        };
        (Some(stored), None)
    };
    let vehicle = |value| {
        let stored = schema::VehicleLimit {
            value,
            reached: limit.reached,
            with_car: limit.from != 0,
        };
        (None, Some(stored))
    };
    match limit.value {
        LimitValue::DurationS(s) => fixed(schema::LimitValue::DurationS(s)),
        LimitValue::EnergyWh(wh) => fixed(schema::LimitValue::EnergyWh(wh)),
        LimitValue::SocPct(pct) => vehicle(schema::VehicleLimitValue::SocPct(pct)),
        LimitValue::RangeKm(km) => vehicle(schema::VehicleLimitValue::RangeKm(km)),
        LimitValue::RangeMi(mi) => vehicle(schema::VehicleLimitValue::RangeMi(mi)),
    }
}

impl From<schema::SessionLimit> for SessionLimit {
    fn from(l: schema::SessionLimit) -> SessionLimit {
        SessionLimit {
            value: match l.value {
                schema::LimitValue::DurationS(s) => LimitValue::DurationS(s),
                schema::LimitValue::EnergyWh(wh) => LimitValue::EnergyWh(wh),
            },
            from: l.from,
            reached: l.reached,
        }
    }
}

impl From<schema::VehicleLimit> for SessionLimit {
    fn from(l: schema::VehicleLimit) -> SessionLimit {
        SessionLimit {
            value: match l.value {
                schema::VehicleLimitValue::SocPct(pct) => LimitValue::SocPct(pct),
                schema::VehicleLimitValue::RangeKm(km) => LimitValue::RangeKm(km),
                schema::VehicleLimitValue::RangeMi(mi) => LimitValue::RangeMi(mi),
            },
            from: u32::from(l.with_car),
            reached: l.reached,
        }
    }
}

/// The settings of the user record; [`decode_user_record`] gives the rest too.
pub fn decode_user(bytes: &[u8]) -> Result<UserSettings, DecodeError> {
    decode_user_record(bytes).map(|u| u.settings)
}

/// The user record. A session limit out of range or of an unknown kind, in the fixed part or in its
/// entry, a slot or a zone that is not valid, or mode Scheduled without a schedule that is on makes
/// the whole record unreadable.
#[inline(never)]
pub fn decode_user_record(bytes: &[u8]) -> Result<UserRecord, DecodeError> {
    let (u, entries) = codec::decode::<schema::User>(bytes)?;
    let UserEntries {
        vehicle_limit,
        random_start_min,
        start_given,
    } = entries;
    let vehicle_limit = vehicle_limit.map(SessionLimit::from);
    if let Some(limit) = &vehicle_limit {
        // Also when the fixed part holds a limit, which is then the one that is read.
        validate_session_limit(limit).map_err(DecodeError::Invalid)?;
    }
    let change = |c: schema::ClockChange| Change {
        month: c.month,
        week: c.week,
        weekday: c.weekday,
        minute: c.minute,
    };
    let slots: Vec<Slot, MAX_SLOTS> = u
        .schedule_slots
        .iter()
        .map(|s| Slot {
            days: s.days,
            start_minute: s.start_minute,
            end_minute: s.end_minute,
        })
        .collect();
    let zone = match u.time_zone {
        None => None,
        Some(z) => Some(Zone {
            name: ZoneName::new(z.name).ok_or(DecodeError::Payload)?,
            offset_min: z.offset_min,
            summer: z.summer.map(|s| Summer {
                offset_min: s.offset_min,
                start: change(s.start),
                end: change(s.end),
            }),
        }),
    };
    let record = UserRecord {
        settings: UserSettings {
            mode: u.mode.into(),
            permanent_ma: u.permanent_ma,
            temporary: u.temporary.map(|t| TemporarySetting {
                limit_ma: t.limit_ma,
                set_at_unix_s: t.set_at_unix_s,
                until_unix_s: t.until_unix_s,
            }),
        },
        limit: u.session_limit.map(SessionLimit::from).or(vehicle_limit),
        schedule: Schedule {
            enabled: u.schedule_enabled,
            slots: Slots::new(&slots).ok_or(DecodeError::Payload)?,
            sun_outside: u.schedule_sun_outside,
            goal_wh: u.schedule_goal_wh,
            zone,
            random_start_min,
        },
        start_given,
    };
    validate_user_record(&record).map_err(DecodeError::Invalid)?;
    Ok(record)
}

// ---- installer ----

#[inline(never)]
fn encode_installer(i: &Installer) -> Result<RecordBytes, FieldError> {
    validate_installer(i.max_current_ma, i.phases)?;
    validate_stored_shedding(&i.shedding)?;
    validate_stored_solar(&i.solar)?;
    let stored = schema::Installer {
        max_current_ma: i.max_current_ma,
        phases: i.phases,
        shedding_enabled: i.shedding.enabled,
        shedding_power_limit_w: i.shedding.power_limit_w,
        shedding_current_limit_ma: i.shedding.current_limit_ma,
        refresh_delay_s: i.shedding.refresh_delay_s,
        shedding_fallback: i.shedding.fallback.into(),
        shedding_rise_filter_s: i.shedding.rise_filter_s,
        solar_enabled: i.solar.enabled,
        solar_reference: i.solar.reference.into(),
        solar_accepted_w: i.solar.accepted_w,
        solar_hold_s: i.solar.hold_s,
        solar_battery: i.solar.battery.into(),
    };
    codec::encode(&stored, &InstallerEntries {})
}

/// The installer record.
#[inline(never)]
pub fn decode_installer(bytes: &[u8]) -> Result<Installer, DecodeError> {
    let (i, InstallerEntries {}) = codec::decode::<schema::Installer>(bytes)?;
    let shedding = Shedding {
        enabled: i.shedding_enabled,
        power_limit_w: i.shedding_power_limit_w,
        current_limit_ma: i.shedding_current_limit_ma,
        refresh_delay_s: i.refresh_delay_s,
        fallback: i.shedding_fallback.into(),
        rise_filter_s: i.shedding_rise_filter_s,
    };
    let solar = Solar {
        enabled: i.solar_enabled,
        reference: i.solar_reference.into(),
        accepted_w: i.solar_accepted_w,
        hold_s: i.solar_hold_s,
        battery: i.solar_battery.into(),
    };
    let limits = validate_installer(i.max_current_ma, i.phases).map_err(DecodeError::Invalid)?;
    validate_stored_shedding(&shedding).map_err(DecodeError::Invalid)?;
    validate_stored_solar(&solar).map_err(DecodeError::Invalid)?;
    Ok(limits.with_shedding(shedding).with_solar(solar))
}

// ---- system ----

type HostNames<'a> = Vec<&'a str, EXTRA_HOST_NAMES_MAX>;

#[inline(never)]
fn encode_system(s: &SystemConfig) -> Result<RecordBytes, FieldError> {
    let wifi_psk = core::str::from_utf8(s.wifi_psk.expose())
        .map_err(|_| FieldError::format("wifi_psk", "printable ASCII"))?;
    // Cannot overflow: the source holds as many.
    let extra_host_names: HostNames<'_> = s.extra_host_names.iter().map(String::as_str).collect();
    // Re-validate: the fields are public, so the value may not come from `validate_system`.
    validate_system(&SystemInput {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: &s.hostname,
        wifi_ssid: &s.wifi_ssid,
        wifi_psk,
        sntp_server: &s.sntp_server,
        extra_host_names: &extra_host_names,
    })?;
    let led = s.led;
    validate_led(
        u32::from(led.brightness_pct),
        u32::from(led.rest_brightness_pct),
        u32::from(led.rest_delay_s),
    )?;
    let stored = schema::System {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: &s.hostname,
        wifi_ssid: &s.wifi_ssid,
        wifi_psk,
        sntp_server: &s.sntp_server,
        extra_host_names,
    };
    let entries = SystemEntries {
        voltage_lost: s.voltage_lost,
        extra_host_names_dropped: s.extra_host_names_dropped,
        led_brightness_pct: led.brightness_pct,
        led_rest_brightness_pct: led.rest_brightness_pct,
        led_rest_delay_s: led.rest_delay_s,
        display_text: match s.display_text {
            DisplayText::Controller => 0,
            DisplayText::En => 1,
            DisplayText::Fr => 2,
        },
        display_off_at_rest: s.display_off_at_rest,
        wake: (s.wake.wake_vehicle, s.wake.short_charge),
        manual_start: s.wake.manual_start,
    };
    codec::encode(&stored, &entries)
}

/// A list breaking the extra host name rule does not make the record unreadable: it is emptied,
/// which fails closed (fewer allowed names), and `extra_host_names_dropped` says so. A record
/// that no version of the rule allows (more than 4 names, a name over 64 bytes) stays unreadable.
#[inline(never)]
pub fn decode_system(bytes: &[u8]) -> Result<SystemConfig, DecodeError> {
    let (s, entries) = codec::decode::<schema::System>(bytes)?;
    let names = &s.extra_host_names;
    if names.iter().any(|n| n.len() > HOST_NAME_MAX_LEN) {
        return Err(DecodeError::Payload);
    }
    let dropped = !names.iter().all(|n| is_valid_host_name(n));
    let config = validate_system(&SystemInput {
        nominal_voltage_mv: s.nominal_voltage_mv,
        hostname: s.hostname,
        wifi_ssid: s.wifi_ssid,
        wifi_psk: s.wifi_psk,
        sntp_server: s.sntp_server,
        extra_host_names: if dropped { &[] } else { names },
    })
    .map_err(DecodeError::Invalid)?;
    let led = validate_led(
        u32::from(entries.led_brightness_pct),
        u32::from(entries.led_rest_brightness_pct),
        u32::from(entries.led_rest_delay_s),
    )
    .map_err(DecodeError::Invalid)?;
    // A language of a newer image reads as the controller's text, not as an unreadable record.
    let display_text = match entries.display_text {
        1 => DisplayText::En,
        2 => DisplayText::Fr,
        _ => DisplayText::Controller,
    };
    let (wake_vehicle, short_charge) = entries.wake;
    Ok(SystemConfig {
        wake: WakeOptions {
            wake_vehicle,
            short_charge,
            manual_start: entries.manual_start,
        },
        led,
        display_text,
        display_off_at_rest: entries.display_off_at_rest,
        voltage_lost: entries.voltage_lost,
        extra_host_names_dropped: dropped || entries.extra_host_names_dropped,
        ..config
    })
}

// ---- credentials ----

#[inline(never)]
fn encode_credentials(c: &Credentials) -> Result<RecordBytes, FieldError> {
    let pin = &c.installer_pin;
    validate_pin_record(pin)?;
    let stored = schema::Credentials {
        alg: pin.alg,
        iterations: pin.iterations,
        salt: pin.salt,
        hash: pin.hash,
    };
    let entries = CredentialsEntries {
        open_pages: c.open_pages.bits(),
    };
    codec::encode(&stored, &entries)
}

#[inline(never)]
pub fn decode_credentials(bytes: &[u8]) -> Result<Credentials, DecodeError> {
    let (c, CredentialsEntries { open_pages }) = codec::decode::<schema::Credentials>(bytes)?;
    let installer_pin = PinRecord {
        alg: c.alg,
        iterations: c.iterations,
        salt: c.salt,
        hash: c.hash,
    };
    validate_pin_record(&installer_pin).map_err(DecodeError::Invalid)?;
    Ok(Credentials {
        installer_pin,
        open_pages: Pages::from_bits(open_pages),
    })
}

// ---- provisioning ----

#[inline(never)]
fn encode_provisioning(p: &Provisioning) -> Result<RecordBytes, FieldError> {
    let ap_psk = core::str::from_utf8(p.ap_psk.expose())
        .map_err(|_| FieldError::format("ap_psk", "printable ASCII"))?;
    validate_ap_psk(ap_psk)?;
    codec::encode(&schema::Provisioning { ap_psk }, &ProvisioningEntries {})
}

#[inline(never)]
pub fn decode_provisioning(bytes: &[u8]) -> Result<Provisioning, DecodeError> {
    let (p, ProvisioningEntries {}) = codec::decode::<schema::Provisioning>(bytes)?;
    validate_ap_psk(p.ap_psk).map_err(DecodeError::Invalid)?;
    let ap_psk = Secret::from_bytes(p.ap_psk.as_bytes()).ok_or(DecodeError::Payload)?;
    Ok(Provisioning { ap_psk })
}

// ---- energy ----

#[inline(never)]
fn encode_energy(e: &EnergyRecord) -> Result<RecordBytes, FieldError> {
    let stored = schema::Energy {
        total_mwh: e.total_mwh,
        session_mwh: e.session_mwh,
        session_time_s: e.session_time_s,
        session_open: e.session_open,
        importable: e.importable,
    };
    let entries = EnergyEntries {
        session_started_at_s: e.session_started_at_s,
    };
    codec::encode(&stored, &entries)
}

/// The energy record. Any value is a valid meter: there is no range to check.
#[inline(never)]
pub fn decode_energy(bytes: &[u8]) -> Result<EnergyRecord, DecodeError> {
    let (e, entries) = codec::decode::<schema::Energy>(bytes)?;
    Ok(EnergyRecord {
        total_mwh: e.total_mwh,
        session_mwh: e.session_mwh,
        session_time_s: e.session_time_s,
        session_open: e.session_open,
        importable: e.importable,
        session_started_at_s: entries.session_started_at_s,
    })
}

// ---- MQTT ----

/// What is stored of `m`, for [`encode`] and for its length: they cannot differ.
#[inline(never)]
fn stored_mqtt(m: &MqttSettings) -> Result<(schema::Mqtt<'_>, MqttEntries), FieldError> {
    // Re-validate: the fields are public, so the value may not come from `validate_mqtt`.
    validate_mqtt_fields(m)?;
    let topics = &m.measurements;
    let fixed = schema::Mqtt {
        enabled: m.enabled,
        host: &m.host,
        port: m.port,
        protocol: m.protocol.into(),
        client_id: &m.client_id,
        user: &m.user,
        password: core::str::from_utf8(m.password.expose())
            .map_err(|_| FieldError::length("password", 0, 64))?,
        base_topic: &m.base_topic,
        grid_power_topic: &topics.grid_power_topic,
        grid_current_l1_topic: &topics.grid_current_l1_topic,
        grid_current_l2_topic: &topics.grid_current_l2_topic,
        grid_current_l3_topic: &topics.grid_current_l3_topic,
        grid_voltage_topic: &topics.grid_voltage_topic,
        use_retained: topics.use_retained,
        grid_power_limit_topic: &topics.grid_power_limit_topic,
        battery_power_topic: &topics.battery_power_topic,
        solar_power_topic: &topics.solar_power_topic,
        home_assistant: m.home_assistant,
        accept_commands: m.accept_commands,
    };
    Ok((fixed, MqttEntries { tls: m.tls }))
}

/// The fixed part of the version that holds the overrun signal. A signal at its default needs none.
fn with_overrun<'a>(
    m: &'a MqttSettings,
    record: schema::Mqtt<'a>,
) -> schema::WithOverrun<'a, schema::Mqtt<'a>> {
    let signal = &m.measurements.overrun;
    schema::WithOverrun {
        record: schema::WithHttpInputs {
            record,
            http_inputs: m.measurements.http_inputs,
        },
        overrun_http: signal.http,
        overrun_topic: &signal.topic,
        overrun_delay_s: signal.delay_s,
    }
}

#[inline(never)]
fn encode_mqtt(m: &MqttSettings) -> Result<RecordBytes, FieldError> {
    let (fixed, entries) = stored_mqtt(m)?;
    if m.measurements.overrun == OverrunSignal::default() {
        return codec::encode_with_http_inputs(&fixed, m.measurements.http_inputs, &entries);
    }
    let fixed = with_overrun(m, fixed);
    codec::encode_as::<schema::Mqtt, _>(schema::OVERRUN_VERSION, &fixed, &entries)
}

/// The length the MQTT record of `m` would have, envelope and entries included, above
/// [`MAX_RECORD_LEN`](crate::MAX_RECORD_LEN) or not: how much the texts are too long together
/// (m2-solar-divert D8). An invalid `m` is refused as [`encode`] refuses it.
#[inline(never)]
pub(crate) fn mqtt_record_len(m: &MqttSettings) -> Result<usize, FieldError> {
    let (fixed, entries) = stored_mqtt(m)?;
    if m.measurements.overrun == OverrunSignal::default() {
        return codec::size_with_http_inputs(&fixed, m.measurements.http_inputs, &entries);
    }
    codec::size_of(&with_overrun(m, fixed), &entries)
}

/// The MQTT record. A record that breaks the validation rules is unreadable, like any other.
#[inline(never)]
pub fn decode_mqtt(bytes: &[u8]) -> Result<MqttSettings, DecodeError> {
    let (m, http_inputs, overrun, tls) = match codec::intact(RecordKey::Mqtt, bytes)? {
        (schema::OVERRUN_VERSION, body) => {
            let (fixed, MqttEntries { tls }) = codec::parts(body)?;
            let schema::WithOverrun::<schema::Mqtt> {
                record,
                overrun_http,
                overrun_topic,
                overrun_delay_s,
            } = fixed;
            let overrun = OverrunSignal {
                topic: text(overrun_topic)?,
                http: overrun_http,
                delay_s: overrun_delay_s,
            };
            (record.record, record.http_inputs, overrun, tls)
        }
        // An earlier version, or one that no image before this one wrote.
        (version, _) if version > schema::OVERRUN_VERSION => {
            return Err(DecodeError::NewerVersion(version))
        }
        _ => {
            let (record, http_inputs, MqttEntries { tls }) =
                codec::decode_with_http_inputs::<schema::Mqtt>(bytes)?;
            (record, http_inputs, OverrunSignal::default(), tls)
        }
    };
    let settings = MqttSettings {
        enabled: m.enabled,
        host: text(m.host)?,
        port: m.port,
        protocol: m.protocol.into(),
        client_id: text(m.client_id)?,
        user: text(m.user)?,
        password: Secret::from_bytes(m.password.as_bytes()).ok_or(DecodeError::Payload)?,
        base_topic: text(m.base_topic)?,
        tls,
        home_assistant: m.home_assistant,
        accept_commands: m.accept_commands,
        measurements: MqttMeasurements {
            grid_power_topic: text(m.grid_power_topic)?,
            grid_current_l1_topic: text(m.grid_current_l1_topic)?,
            grid_current_l2_topic: text(m.grid_current_l2_topic)?,
            grid_current_l3_topic: text(m.grid_current_l3_topic)?,
            grid_voltage_topic: text(m.grid_voltage_topic)?,
            use_retained: m.use_retained,
            grid_power_limit_topic: text(m.grid_power_limit_topic)?,
            battery_power_topic: text(m.battery_power_topic)?,
            solar_power_topic: text(m.solar_power_topic)?,
            http_inputs,
            overrun,
        },
    };
    validate_mqtt_fields(&settings).map_err(DecodeError::Invalid)?;
    Ok(settings)
}

// ---- vehicle ----

#[inline(never)]
fn encode_vehicle(v: &VehicleSettings) -> Result<RecordBytes, FieldError> {
    // Re-validate: the fields are public, so the value may not come from `validate_vehicle`.
    validate_vehicle_fields(v)?;
    let stored = schema::Vehicle {
        soc_topic: &v.soc_topic,
        range_topic: &v.range_topic,
        range_unit: v.range_unit.into(),
        charge_time_left_topic: &v.charge_time_left_topic,
        charge_limit_topic: &v.charge_limit_topic,
    };
    codec::encode_with_http_inputs(&stored, v.http_inputs, &VehicleEntries {})
}

/// The vehicle record. A record that breaks the validation rules is unreadable, like any other.
#[inline(never)]
pub fn decode_vehicle(bytes: &[u8]) -> Result<VehicleSettings, DecodeError> {
    let (v, http_inputs, VehicleEntries {}) =
        codec::decode_with_http_inputs::<schema::Vehicle>(bytes)?;
    let settings = VehicleSettings {
        soc_topic: text(v.soc_topic)?,
        range_topic: text(v.range_topic)?,
        range_unit: v.range_unit.into(),
        charge_time_left_topic: text(v.charge_time_left_topic)?,
        charge_limit_topic: text(v.charge_limit_topic)?,
        http_inputs,
    };
    validate_vehicle_fields(&settings).map_err(DecodeError::Invalid)?;
    Ok(settings)
}

// ---- RFID ----

#[inline(never)]
fn encode_rfid(r: &RfidSettings) -> Result<RecordBytes, FieldError> {
    validate_rfid(r)?;
    let stored = schema::Rfid {
        required: r.required,
        remote_start: r.remote_start,
        slots: r.badges.map(|b| schema::BadgeSlot {
            number_len: b.number_len,
            name_len: b.name_len,
            number: b.number,
            name: b.name,
        }),
    };
    codec::encode(&stored, &RfidEntries {})
}

/// The RFID record. A record that breaks the validation rules is unreadable, like any other.
#[inline(never)]
pub fn decode_rfid(bytes: &[u8]) -> Result<RfidSettings, DecodeError> {
    let (r, RfidEntries {}) = codec::decode::<schema::Rfid>(bytes)?;
    let mut settings = RfidSettings {
        required: r.required,
        remote_start: r.remote_start,
        ..RfidSettings::default()
    };
    for (badge, slot) in settings.badges.iter_mut().zip(&r.slots) {
        if slot.number_len == 0 && slot.name_len == 0 {
            continue;
        }
        let number = slot.number.get(..usize::from(slot.number_len));
        let name = slot.name.get(..usize::from(slot.name_len));
        let name = name.and_then(|n| core::str::from_utf8(n).ok());
        let (Some(number), Some(name)) = (number, name) else {
            return Err(DecodeError::Payload);
        };
        *badge = Badge::new(number, name).map_err(DecodeError::Invalid)?;
    }
    validate_rfid(&settings).map_err(DecodeError::Invalid)?;
    Ok(settings)
}

// ---- input token ----

/// The verifier of the input token. Any digest is valid.
#[inline(never)]
pub fn decode_input_token(bytes: &[u8]) -> Result<InputVerifier, DecodeError> {
    let (t, InputTokenEntries {}) = codec::decode::<schema::InputToken>(bytes)?;
    Ok(InputVerifier { digest: t.digest })
}

/// A stored text longer than its field makes the record unreadable.
fn text<const N: usize>(stored: &str) -> Result<String<N>, DecodeError> {
    String::try_from(stored).map_err(|_| DecodeError::Payload)
}
