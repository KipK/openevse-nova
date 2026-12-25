//! Persisted DTOs (design D2): the flash format, independent of the domain types so an
//! `evse-core` refactor cannot change it. No `Debug`: `SystemV1`, `ProvisioningV1` and `MqttV1`
//! hold secrets.
//! Never reorder or retype a field: add a new version instead (design D5).
use evse_core::schedule::{MAX_SLOTS, MAX_ZONE_NAME_BYTES};
use heapless::{String, Vec};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(crate) enum ModeV1 {
    Normal,
    Off,
    /// Added within v1 (m2-solar-divert D7): an image from before it reads the record as
    /// unreadable, which is mode Off.
    Solar,
    /// Only in a user record of v3, beside a schedule that is on (m2-schedule-boost D8).
    Scheduled,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TemporaryV1 {
    pub limit_ma: u32,
    pub set_at_unix_s: u64,
    pub until_unix_s: u64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct UserV1 {
    pub mode: ModeV1,
    pub permanent_ma: u32,
    pub temporary: Option<TemporaryV1>,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum LimitValueV1 {
    DurationS(u32),
    EnergyWh(u32),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SessionLimitV1 {
    pub value: LimitValueV1,
    pub from: u32,
    pub reached: bool,
}

/// v1 plus the session limit (m2-session-limits D6). Written only with a limit.
#[derive(Serialize, Deserialize)]
pub(crate) struct UserV2 {
    pub v1: UserV1,
    pub session_limit: Option<SessionLimitV1>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SlotV1 {
    pub days: u8,
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ChangeV1 {
    pub month: u8,
    pub week: u8,
    pub weekday: u8,
    pub minute: u16,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SummerV1 {
    pub offset_min: i16,
    pub start: ChangeV1,
    pub end: ChangeV1,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ZoneV1 {
    pub name: String<MAX_ZONE_NAME_BYTES>,
    pub offset_min: i16,
    pub summer: Option<SummerV1>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ScheduleV1 {
    pub enabled: bool,
    pub slots: Vec<SlotV1, MAX_SLOTS>,
    pub sun_outside: bool,
    pub goal_wh: Option<u32>,
    pub zone: Option<ZoneV1>,
}

/// v2 plus the schedule (m2-schedule-boost D8). Written only with a schedule.
#[derive(Serialize, Deserialize)]
pub(crate) struct UserV3 {
    pub v2: UserV2,
    pub schedule: ScheduleV1,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct InstallerV1 {
    pub max_current_ma: u32,
}

/// v1 plus the phase count, 1 or 3 (m2-phases-energy-meter D9).
#[derive(Serialize, Deserialize)]
pub(crate) struct InstallerV2 {
    pub max_current_ma: u32,
    pub phases: u8,
}

/// The load shedding settings (m2-load-shedding D8); a limit of 0 is none.
#[derive(Serialize, Deserialize)]
pub(crate) struct SheddingV1 {
    pub enabled: bool,
    pub power_limit_w: u32,
    pub current_limit_ma: u32,
    pub refresh_delay_s: u16,
    /// 0 = stop, 1 = min.
    pub fallback: u8,
    pub rise_filter_s: u16,
}

/// v2 plus the shedding settings (m2-load-shedding D8).
#[derive(Serialize, Deserialize)]
pub(crate) struct InstallerV3 {
    pub v2: InstallerV2,
    pub shedding: SheddingV1,
}

/// The solar settings (m2-solar-divert D7). The refresh delay is the one of [`SheddingV1`].
#[derive(Serialize, Deserialize)]
pub(crate) struct SolarV1 {
    pub enabled: bool,
    /// 0 = grid, 1 = solar power.
    pub reference: u8,
    pub accepted_w: u32,
    pub hold_s: u16,
    /// 0 = none, 1 = battery first, 2 = car first.
    pub battery: u8,
}

/// v3 plus the solar settings (m2-solar-divert D7). Largest record: 29 B with the envelope.
#[derive(Serialize, Deserialize)]
pub(crate) struct InstallerV4 {
    pub v3: InstallerV3,
    pub solar: SolarV1,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SystemV1 {
    pub nominal_voltage_mv: u32,
    pub hostname: String<32>,
    pub wifi_ssid: String<32>,
    pub wifi_psk: String<63>,
    pub sntp_server: String<64>,
    /// Appended in place while v1 was still unfrozen (design D5).
    pub extra_host_names: Vec<String<64>, 4>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct CredentialsV1 {
    pub alg: u8,
    pub iterations: u32,
    pub salt: [u8; 16],
    pub hash: [u8; 32],
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ProvisioningV1 {
    pub ap_psk: String<63>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct EnergyV1 {
    pub total_mwh: u64,
    pub session_mwh: u64,
    pub session_time_s: u32,
    pub session_open: bool,
    pub importable: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum MqttProtocolV1 {
    V5,
    V3_1_1,
}

/// The MQTT client settings (m2-mqtt-client D7). Largest record: 490 B payload, 496 B with the
/// envelope.
#[derive(Serialize, Deserialize)]
pub(crate) struct MqttV1 {
    pub enabled: bool,
    pub host: String<64>,
    pub port: u16,
    pub protocol: MqttProtocolV1,
    pub client_id: String<23>,
    pub user: String<32>,
    pub password: String<64>,
    pub base_topic: String<32>,
    pub grid_power_topic: String<52>,
    pub grid_current_l1_topic: String<52>,
    pub grid_current_l2_topic: String<52>,
    pub grid_current_l3_topic: String<52>,
    pub grid_voltage_topic: String<52>,
}

/// Record v2 (m2-mqtt-client D11): the v1 payload, then the option's byte (postcard writes a
/// nested struct inline, so a v1 payload is a strict prefix of a v2 one, A31).
#[derive(Serialize, Deserialize)]
pub(crate) struct MqttV2 {
    pub v1: MqttV1,
    pub use_retained: bool,
}

/// Record v3 (m2-load-shedding D9): the v2 payload, then the topic of the dynamic power limit.
/// Six topics at their 52 bytes and every text at its bound keep the record under 560 B.
#[derive(Serialize, Deserialize)]
pub(crate) struct MqttV3 {
    pub v2: MqttV2,
    pub grid_power_limit_topic: String<52>,
}

/// Record v4 (m2-solar-divert D8): the v3 payload, then the topics of battery power and solar
/// power for the car.
#[derive(Serialize, Deserialize)]
pub(crate) struct MqttV4 {
    pub v3: MqttV3,
    pub battery_power_topic: String<52>,
    pub solar_power_topic: String<52>,
}

/// Record v5 (m3-mqtt-discovery D7): the v4 payload, then the two options. The only one written.
#[derive(Serialize, Deserialize)]
pub(crate) struct MqttV5 {
    pub v4: MqttV4,
    pub home_assistant: bool,
    pub accept_commands: bool,
}
