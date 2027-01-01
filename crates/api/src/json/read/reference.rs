//! The body types as `serde-json-core` read them for the first releases: the reference of the reader.
//! A body type of a later date has no twin here; its own scenarios test it.

use std::{format, string::String, vec::Vec};

use serde::{de::Error, Deserialize, Deserializer, Serialize};

use crate::dto::SLOT_DTO_ROOM;

/// A text as `serde_json` decodes it.
#[derive(Serialize)]
pub struct Text<const N: usize>(heapless::String<N>);

impl<'de, const N: usize> Deserialize<'de> for Text<N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <&str>::deserialize(d)?;
        let text: String = serde_json::from_str(&format!("\"{raw}\"")).map_err(D::Error::custom)?;
        let text = text.as_str().try_into();
        text.map(Self).map_err(|_| D::Error::custom("too long"))
    }
}

const READINGS: [&str; 12] = [
    "grid_power",
    "grid_current_l1",
    "grid_current_l2",
    "grid_current_l3",
    "grid_voltage",
    "grid_power_limit",
    "battery_power",
    "solar_power",
    "soc",
    "range",
    "charge_time_left",
    "charge_limit",
];

/// The names that were given, in the order of [`READINGS`]; `None` when one is unknown or twice there.
#[derive(Serialize)]
pub struct ReadingNames(Option<Vec<&'static str>>);

impl<'de> Deserialize<'de> for ReadingNames {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let given = Vec::<&str>::deserialize(d)?;
        let known: Vec<_> = (READINGS.into_iter().filter(|name| given.contains(name))).collect();
        Ok(Self((known.len() == given.len()).then_some(known)))
    }
}

/// For an optional field whose explicit `null` is a wrong type.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// For a required field that may be `null`: without this, serde reads an absent `Option` as `None`.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Normal,
    Off,
    Solar,
    Scheduled,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModeCommand {
    pub mode: Mode,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PermanentLimitCommand {
    pub limit_ma: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TemporaryLimitCommand {
    pub limit_ma: u32,
    pub duration_s: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SessionLimitCommand {
    #[serde(default, deserialize_with = "present")]
    pub duration_s: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    pub energy_wh: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    pub soc_pct: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    pub range_km: Option<u32>,
    #[serde(default, deserialize_with = "present")]
    pub range_mi: Option<u32>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BoostCommand {
    #[serde(deserialize_with = "nullable")]
    pub duration_s: Option<u32>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSlotUpdate {
    pub days: u32,
    pub start_minute: u32,
    pub end_minute: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ClockChangeUpdate {
    pub month: u32,
    pub week: u32,
    pub weekday: u32,
    pub minute: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SummerTimeUpdate {
    pub offset_min: i32,
    pub start: ClockChangeUpdate,
    pub end: ClockChangeUpdate,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimeZoneUpdate {
    pub name: Text<64>,
    pub offset_min: i32,
    #[serde(deserialize_with = "nullable")]
    pub summer: Option<SummerTimeUpdate>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleUpdate {
    pub enabled: bool,
    pub slots: heapless::Vec<ScheduleSlotUpdate, SLOT_DTO_ROOM>,
    pub sun_outside: bool,
    #[serde(deserialize_with = "nullable")]
    pub goal_wh: Option<u32>,
    pub random_start_min: u32,
    #[serde(deserialize_with = "nullable")]
    pub time_zone: Option<TimeZoneUpdate>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub pin: Text<32>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PinRequest {
    pub new_pin: Text<32>,
    #[serde(default, deserialize_with = "present")]
    pub current_pin: Option<Text<32>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerLimitsUpdate {
    pub max_current_ma: u32,
    pub phases: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerSheddingUpdate {
    pub enabled: bool,
    #[serde(deserialize_with = "nullable")]
    pub power_limit_w: Option<u32>,
    #[serde(deserialize_with = "nullable")]
    pub current_limit_ma: Option<u32>,
    pub refresh_delay_s: u32,
    pub fallback: Text<8>,
    pub rise_filter_s: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerSolarUpdate {
    pub enabled: bool,
    pub reference: Text<16>,
    pub accepted_grid_power_w: u32,
    pub hold_s: u32,
    pub battery: Text<16>,
    pub refresh_delay_s: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnergyImportRequest {
    pub controller_total_wh: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnergyResetRequest {
    pub confirm: Text<16>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerSystemUpdate {
    pub hostname: Text<32>,
    pub sntp_server: Text<64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerVoltageUpdate {
    pub nominal_voltage_mv: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerLedUpdate {
    pub brightness_pct: u32,
    pub rest_brightness_pct: u32,
    pub rest_delay_s: u32,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerWakeUpdate {
    pub wake_vehicle: bool,
    pub short_charge: bool,
    pub manual_start: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerDisplayTextUpdate {
    pub display_text: Text<16>,
    pub off_at_rest: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerHostNamesUpdate {
    pub extra_host_names: heapless::Vec<Text<64>, { config::EXTRA_HOST_NAMES_MAX }>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerMqttUpdate {
    pub enabled: bool,
    pub host: Text<96>,
    pub port: u32,
    pub protocol: Text<8>,
    pub client_id: Text<48>,
    pub user: Text<48>,
    #[serde(default, deserialize_with = "present")]
    pub password: Option<Text<96>>,
    pub base_topic: Text<48>,
    #[serde(default, deserialize_with = "present")]
    pub tls: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub home_assistant: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub accept_commands: Option<bool>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerMeasurementsUpdate {
    pub grid_power_topic: Text<72>,
    pub grid_current_l1_topic: Text<72>,
    pub grid_current_l2_topic: Text<72>,
    pub grid_current_l3_topic: Text<72>,
    pub grid_voltage_topic: Text<72>,
    #[serde(default, deserialize_with = "present")]
    pub grid_power_limit_topic: Option<Text<72>>,
    #[serde(default, deserialize_with = "present")]
    pub battery_power_topic: Option<Text<72>>,
    #[serde(default, deserialize_with = "present")]
    pub solar_power_topic: Option<Text<72>>,
    #[serde(default, deserialize_with = "present")]
    pub grid_overrun_topic: Option<Text<72>>,
    #[serde(default, deserialize_with = "present")]
    pub grid_overrun_delay_s: Option<u32>,
    #[serde(default)]
    pub use_retained: bool,
    #[serde(default, deserialize_with = "present")]
    pub http_inputs: Option<ReadingNames>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerVehicleUpdate {
    pub soc_topic: Text<72>,
    pub range_topic: Text<72>,
    pub range_unit: Text<8>,
    pub charge_time_left_topic: Text<72>,
    pub charge_limit_topic: Text<72>,
    #[serde(default, deserialize_with = "present")]
    pub http_inputs: Option<ReadingNames>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WifiJoinRequest {
    pub wifi_ssid: Text<32>,
    #[serde(default, deserialize_with = "present")]
    pub wifi_psk: Option<Text<63>>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerApPasswordUpdate {
    pub ap_psk: Text<63>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryResetRequest {
    pub confirm: Text<16>,
    pub current_pin: Text<32>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConsoleToggle {
    pub rapi_console: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConsoleRapiRequest {
    pub command: Text<128>,
}
