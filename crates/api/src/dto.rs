//! Strict request DTOs (design D2, D5). Every struct denies unknown fields, matching
//! `additionalProperties: false` in `api/openapi.yaml`. String fields use fixed buffers sized to
//! the contract `maxLength` (UTF-8 bytes), so an over-long string is a deserialisation error
//! (400). Secrets are held in [`Text`], whose `Debug` is redacted.

use core::fmt;
use core::ops::Deref;

use heapless::String;
use serde::{de::Error as _, Deserialize, Deserializer};

/// `{}`: the body of the commands and routes that carry no data.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

/// Persistent mode; `command::command_of` maps it to the `evse-core` mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Normal,
    Off,
    Solar,
    Scheduled,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeCommand {
    pub mode: Mode,
}

/// Range checks belong to the charger (422 `limit_out_of_range`, task 3.1); only the JSON type
/// (u32) is checked here.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermanentLimitCommand {
    pub limit_ma: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemporaryLimitCommand {
    pub limit_ma: u32,
    pub duration_s: u32,
}

/// Exactly one of them, checked by the router; the ranges are the charger's (422). An explicit
/// `null` is a wrong type.
#[derive(Debug, Deserialize)]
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

/// A JSON string of at most `N` UTF-8 bytes, escapes decoded. `serde-json-core` hands escapes
/// through verbatim, which would silently alter a PIN or password containing `"` or `\`, so
/// this decodes them itself (RFC 8259): the two-character escapes, `\uXXXX`, and surrogate
/// pairs. A lone surrogate, an unknown escape, a raw control character U+0000 to U+001F or a
/// result longer than `N` bytes is an error (400).
///
/// `Debug` prints `<redacted>` because the type carries PINs and passwords.
/// No `PartialEq`: a PIN must never be compared by accident in non-constant time.
#[derive(Clone)]
pub struct Text<const N: usize>(String<N>);

impl<const N: usize> Text<N> {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const N: usize> Deref for Text<N> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl<const N: usize> fmt::Debug for Text<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Four hex digits of a `\u` escape.
fn hex4(chars: &mut core::str::Chars<'_>) -> Option<u32> {
    (0..4).try_fold(0u32, |code, _| {
        chars.next()?.to_digit(16).map(|d| code * 16 + d)
    })
}

/// The character after a backslash, with the iterator past the escape.
fn unescape(chars: &mut core::str::Chars<'_>) -> Option<char> {
    Some(match chars.next()? {
        e @ ('"' | '\\' | '/') => e,
        'b' => '\u{8}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'u' => match hex4(chars)? {
            high @ 0xD800..=0xDBFF => {
                // A high half must be followed by a low half; the pair is one scalar value.
                if chars.next()? != '\\' || chars.next()? != 'u' {
                    return None;
                }
                let low = hex4(chars).filter(|l| (0xDC00..=0xDFFF).contains(l))?;
                char::from_u32(0x10000 + ((high - 0xD800) << 10) + (low - 0xDC00))?
            }
            // A lone low half is not a scalar value, so `from_u32` refuses it.
            code => char::from_u32(code)?,
        },
        _ => return None,
    })
}

/// Decode the JSON string `raw` into `out` (the rules of [`Text`]); `None` on an invalid or
/// over-long string, with `out` holding a part of it.
///
/// One copy for every `N`: `out` is a `dyn Write` (a `heapless::String`'s `write_char` fails when
/// full), so the decoder is not instantiated per buffer size (m2-mqtt-client 5.9).
#[inline(never)]
fn decode(raw: &str, out: &mut dyn fmt::Write) -> Option<()> {
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        let decoded = match c {
            '\\' => unescape(&mut chars)?,
            '\0'..='\u{1f}' => return None,
            c => c,
        };
        out.write_char(decoded).ok()?;
    }
    Some(())
}

impl<'de, const N: usize> Deserialize<'de> for Text<N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <&str>::deserialize(d)?;
        let mut out = String::new();
        decode(raw, &mut out).ok_or_else(|| D::Error::custom("invalid string"))?;
        Ok(Self(out))
    }
}

/// A [`Text`] for a password: its buffer, all `N` bytes, is wiped when it is dropped, also when
/// its decoding fails half-way (I13, safety review 6.2 L1). Not `Clone`, `Debug` redacted. The
/// request buffer it was decoded from is not its own (see the I13 gap record in the design).
pub struct SecretText<const N: usize>(String<N>);

impl<const N: usize> SecretText<N> {
    /// Overwrite the whole buffer with zeros, then empty it, as `config::Secret::wipe` does;
    /// `crate` forbids `unsafe`, so the bytes are overwritten through `push`.
    pub fn wipe(&mut self) {
        self.0.clear();
        for _ in 0..N {
            let _ = self.0.push('\0');
        }
        core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
        core::hint::black_box(self.0.as_bytes());
        self.0.clear();
    }
}

impl<const N: usize> Drop for SecretText<N> {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl<const N: usize> Deref for SecretText<N> {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl<const N: usize> fmt::Debug for SecretText<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl<'de, const N: usize> Deserialize<'de> for SecretText<N> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <&str>::deserialize(d)?;
        // Decoded in place, so a failure drops (and wipes) the part already decoded.
        let mut out = SecretText(String::new());
        decode(raw, &mut out.0).ok_or_else(|| D::Error::custom("invalid string"))?;
        Ok(out)
    }
}

/// For an optional field whose explicit `null` is a wrong type: absent is `None` (via
/// `default`), present is `Some`.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

/// For a required field that may be `null`: without this, serde reads an absent `Option` field
/// as `None`.
fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

/// `POST commands/boost`: `null` is until the vehicle is unplugged; the field is required. The
/// range is the charger's (422 `duration_out_of_range`).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoostCommand {
    #[serde(deserialize_with = "nullable")]
    pub duration_s: Option<u32>,
}

/// A slot of a `PUT schedule`. Like the other numbers of this body, wider than its range, so any
/// integer is a 422 and not a 400.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleSlotUpdate {
    pub days: u32,
    pub start_minute: u32,
    pub end_minute: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockChangeUpdate {
    pub month: u32,
    pub week: u32,
    pub weekday: u32,
    pub minute: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummerTimeUpdate {
    pub offset_min: i32,
    pub start: ClockChangeUpdate,
    pub end: ClockChangeUpdate,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeZoneUpdate {
    pub name: Text<64>,
    pub offset_min: i32,
    #[serde(deserialize_with = "nullable")]
    pub summer: Option<SummerTimeUpdate>,
}

/// Room for more slots than a request body can hold (a slot is at least 42 B of its 1024), so
/// that too many are a 422 naming `slots` and never a 400.
pub const SLOT_DTO_ROOM: usize = 24;

/// `PUT schedule` (m2-schedule-boost D9): the whole document, every field required.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleUpdate {
    pub enabled: bool,
    pub slots: heapless::Vec<ScheduleSlotUpdate, SLOT_DTO_ROOM>,
    pub sun_outside: bool,
    #[serde(deserialize_with = "nullable")]
    pub goal_wh: Option<u32>,
    #[serde(deserialize_with = "nullable")]
    pub time_zone: Option<TimeZoneUpdate>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    pub pin: Text<32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PinRequest {
    pub new_pin: Text<32>,
    #[serde(default, deserialize_with = "present")]
    pub current_pin: Option<Text<32>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerLimitsUpdate {
    pub max_current_ma: u32,
    /// Required (400 when missing). A wider type than the wire values (1 or 3) so any integer
    /// is a 422 `invalid_field` and not a 400.
    pub phases: u32,
}

/// `PUT installer/shedding` (m2-load-shedding D10): the whole document. A missing field is a
/// 400, the nullable limits included; the numbers are wider than their ranges, so any integer is
/// a 422 and not a 400.
#[derive(Debug, Deserialize)]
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

/// `PUT installer/solar` (m2-solar-divert D7): the whole document, bounds as for
/// [`InstallerSheddingUpdate`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerSolarUpdate {
    pub enabled: bool,
    pub reference: Text<16>,
    pub accepted_grid_power_w: u32,
    pub hold_s: u32,
    pub battery: Text<16>,
    pub refresh_delay_s: u32,
}

/// `POST installer/energy/import`: the controller's total the installer read and confirmed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnergyImportRequest {
    pub controller_total_wh: u64,
}

/// `POST installer/energy/reset`: must equal `"energy-reset"`; anything else, or nothing, is an
/// unconfirmed reset (400).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnergyResetRequest {
    pub confirm: Text<16>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerSystemUpdate {
    pub nominal_voltage_mv: u32,
    pub hostname: Text<32>,
    /// Absent keeps the stored names; more than 4, or one over 64 bytes, is 400.
    #[serde(default, deserialize_with = "present")]
    pub extra_host_names: Option<heapless::Vec<Text<64>, { config::EXTRA_HOST_NAMES_MAX }>>,
    pub sntp_server: Text<64>,
}

/// `PUT installer/mqtt` (m2-mqtt-client D7): the whole connection settings; a measurement topic
/// or `use_retained` here is a 400 (m2-measurements-page D3). Every string has a little more
/// room than `config`'s bound, so a value that is only too long is a 422 naming its field and
/// bounds, and a value far beyond is a 400. `password` absent keeps the stored one, a string
/// replaces it and `""` clears it; `SecretText` redacts its `Debug` and wipes on drop (I13). An
/// absent option keeps its stored value too (m3-mqtt-discovery D7).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerMqttUpdate {
    pub enabled: bool,
    pub host: Text<96>,
    /// Wider than the wire range, so any integer is a 422 and not a 400.
    pub port: u32,
    pub protocol: Text<8>,
    pub client_id: Text<48>,
    pub user: Text<48>,
    #[serde(default, deserialize_with = "present")]
    pub password: Option<SecretText<96>>,
    pub base_topic: Text<48>,
    #[serde(default, deserialize_with = "present")]
    pub home_assistant: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub accept_commands: Option<bool>,
}

/// `PUT installer/measurements` (m2-measurements-page D3): the topics, whole. Bounds as for
/// [`InstallerMqttUpdate`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerMeasurementsUpdate {
    pub grid_power_topic: Text<72>,
    pub grid_current_l1_topic: Text<72>,
    pub grid_current_l2_topic: Text<72>,
    pub grid_current_l3_topic: Text<72>,
    pub grid_voltage_topic: Text<72>,
    /// Absent keeps the stored topic (m2-load-shedding D9): a client that does not know the
    /// field never lifts a lowered limit. `""` clears it.
    #[serde(default, deserialize_with = "present")]
    pub grid_power_limit_topic: Option<Text<72>>,
    /// Absent keeps the stored topic, `""` clears it, as for the limit (m2-solar-divert D8).
    #[serde(default, deserialize_with = "present")]
    pub battery_power_topic: Option<Text<72>>,
    #[serde(default, deserialize_with = "present")]
    pub solar_power_topic: Option<Text<72>>,
    /// Absent is `false`, the safe default: a client that does not know the option turns it off
    /// rather than keeping it silently (D11).
    #[serde(default)]
    pub use_retained: bool,
}

/// `PUT installer/vehicle` (m3-vehicle-data D6): the whole document. Bounds as for
/// [`InstallerMqttUpdate`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerVehicleUpdate {
    pub soc_topic: Text<72>,
    pub range_topic: Text<72>,
    pub range_unit: Text<8>,
    pub charge_time_left_topic: Text<72>,
    pub charge_limit_topic: Text<72>,
}

/// `POST installer/wifi-join`. Over 32 or 63 bytes is 400; the configuration's rules are 422
/// (`config::validate_wifi_join`). `wifi_psk` absent reuses the stored password for the stored
/// network only (`wifi_join::admit`), `""` is an open network. `SecretText` redacts its `Debug`,
/// so this type never formats the password, and wipes its buffer on drop (I13).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WifiJoinRequest {
    pub wifi_ssid: Text<32>,
    #[serde(default, deserialize_with = "present")]
    pub wifi_psk: Option<SecretText<63>>,
}

/// `PUT installer/ap-password`. Over 63 bytes is 400; the WPA2 rule is `config`'s (422).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstallerApPasswordUpdate {
    pub ap_psk: Text<63>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryResetRequest {
    /// Must equal `"factory-reset"`; anything else is an unconfirmed reset (400).
    pub confirm: Text<16>,
    pub current_pin: Text<32>,
}

/// `PUT installer/console`: the runtime-only `rapi_console` option.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsoleToggle {
    pub rapi_console: bool,
}

/// `POST installer/console/rapi`. The command is parsed by `rapi::ConsoleCommand::parse` (422
/// `command_refused` for any refusal, including text over 32 bytes); the 128 here only keeps
/// the body fixed-size, and the text is never logged.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsoleRapiRequest {
    pub command: Text<128>,
}
