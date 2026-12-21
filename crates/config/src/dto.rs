//! Persisted DTOs (design D2): the flash format, independent of the domain types so an
//! `evse-core` refactor cannot change it. No `Debug`: `SystemV1`, `ProvisioningV1` and `MqttV1`
//! hold secrets.
//! Never reorder or retype a field: add a new version instead (design D5).
use heapless::{String, Vec};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(crate) enum ModeV1 {
    Normal,
    Off,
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
pub(crate) struct InstallerV1 {
    pub max_current_ma: u32,
}

/// v1 plus the phase count, 1 or 3 (m2-phases-energy-meter D9).
#[derive(Serialize, Deserialize)]
pub(crate) struct InstallerV2 {
    pub max_current_ma: u32,
    pub phases: u8,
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
/// envelope, which is why a measurement topic is bounded at 52 bytes (design review 0.6).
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
