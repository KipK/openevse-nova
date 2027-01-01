//! Strict request DTOs (design D2, D5), read as `crate::json::body!` says. Every struct denies
//! unknown fields, matching `additionalProperties: false` in `api/openapi.yaml`. String fields use
//! fixed buffers sized to the contract `maxLength` (UTF-8 bytes), so an over-long string is a 400.
//! Secrets are held in [`Text`], whose `Debug` is redacted.

use core::fmt;
use core::ops::Deref;

use config::Pages;
use heapless::{String, Vec};

use evse_core::measurement::Quantity;

use crate::json::{body, Milli, Read, Reader};
use crate::mqtt::resource::reading_name;

body! {
    /// `{}`: the body of the commands and routes that carry no data.
    pub struct Empty {}
}

/// Persistent mode, as the `evse-core` mode but with a default to read into.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize), serde(rename_all = "lowercase"))]
pub enum Mode {
    Normal,
    /// The default until the body is read, and never given out: the value that does the least.
    #[default]
    Off,
    Solar,
    Scheduled,
}

impl From<Mode> for evse_core::charger::Mode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Normal => Self::Normal,
            Mode::Off => Self::Off,
            Mode::Solar => Self::Solar,
            Mode::Scheduled => Self::Scheduled,
        }
    }
}

impl Read for Mode {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        *self = match r.string()? {
            "normal" => Mode::Normal,
            "off" => Mode::Off,
            "solar" => Mode::Solar,
            "scheduled" => Mode::Scheduled,
            _ => return None,
        };
        Some(())
    }
}

body! {
    pub struct ModeCommand {
        pub mode: Mode,
    }

    /// Range checks belong to the charger (422 `limit_out_of_range`, task 3.1); only the JSON type
    /// (u32) is checked here.
    pub struct PermanentLimitCommand {
        pub limit_ma: u32,
    }

    pub struct TemporaryLimitCommand {
        pub limit_ma: u32,
        pub duration_s: u32,
    }

    /// Exactly one of them, checked by the router; the ranges are the charger's (422). An explicit
    /// `null` is a wrong type.
    pub struct SessionLimitCommand {
        pub duration_s: Option<u32> = optional,
        pub energy_wh: Option<u32> = optional,
        pub soc_pct: Option<u32> = optional,
        pub range_km: Option<u32> = optional,
        pub range_mi: Option<u32> = optional,
    }
}

/// A JSON string of at most `N` UTF-8 bytes, escapes decoded (RFC 8259): the two-character
/// escapes, `\uXXXX`, and surrogate pairs. A lone surrogate, an unknown escape, a raw control
/// character U+0000 to U+001F or a result longer than `N` bytes is an error (400).
///
/// `Debug` prints `<redacted>` because the type carries PINs and passwords.
/// No `PartialEq`: a PIN must never be compared by accident in non-constant time.
#[derive(Clone, Default)]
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

impl<const N: usize> Read for Text<N> {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        self.0.clear();
        decode(r.string()?, &mut self.0)
    }
}

/// A [`Text`] for a password: its buffer, all `N` bytes, is wiped when it is dropped, and at once
/// when its decoding fails half-way (I13, safety review 6.2 L1). Not `Clone`, `Debug` redacted. The
/// request buffer it was decoded from is not its own (see the I13 gap record in the design).
#[derive(Default)]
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

impl<const N: usize> Read for SecretText<N> {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        self.0.clear();
        let read = decode(r.string()?, &mut self.0);
        if read.is_none() {
            self.wipe();
        }
        read
    }
}

body! {
    /// `POST commands/boost`: `null` is until the vehicle is unplugged; the field is required. The
    /// range is the charger's (422 `duration_out_of_range`).
    pub struct BoostCommand {
        pub duration_s: Option<u32>,
    }

    /// A slot of a `PUT schedule`. Like the other numbers of this body, wider than its range, so
    /// any integer is a 422 and not a 400.
    pub struct ScheduleSlotUpdate {
        pub days: u32,
        pub start_minute: u32,
        pub end_minute: u32,
    }

    pub struct ClockChangeUpdate {
        pub month: u32,
        pub week: u32,
        pub weekday: u32,
        pub minute: u32,
    }

    pub struct SummerTimeUpdate {
        pub offset_min: i32,
        pub start: ClockChangeUpdate,
        pub end: ClockChangeUpdate,
    }

    pub struct TimeZoneUpdate {
        pub name: Text<64>,
        pub offset_min: i32,
        pub summer: Option<SummerTimeUpdate>,
    }
}

/// A list of page names, in any order and with repeats, or `None` when one of them is no page that
/// can be open. Read name by name, so that no length of the list or of a name is a 400.
#[derive(Debug, Default)]
pub struct PageNames(pub Option<Pages>);

impl Read for PageNames {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        let mut pages = Some(Pages::NONE);
        r.items(b"[", b"]", &mut |r| {
            let page = Pages::named(r.string()?);
            pages = pages.zip(page).map(|(all, page)| all.with(page));
            Some(())
        })?;
        self.0 = pages;
        Some(())
    }
}

/// A list of names of readings, as one bit per [`Quantity::index`], or `None` when a name is unknown
/// or twice there. Read as [`PageNames`].
#[derive(Debug, Default)]
pub struct ReadingNames(pub Option<u16>);

impl Read for ReadingNames {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        let mut set = Some(0);
        r.items(b"[", b"]", &mut |r| {
            let name = r.string()?;
            let mut all = Quantity::ALL.into_iter();
            let bit = all
                .find(|q| reading_name(*q) == name)
                .map(|q| 1 << q.index());
            set = set
                .zip(bit)
                .filter(|(set, bit)| set & bit == 0)
                .map(|(set, bit)| set | bit);
            Some(())
        })?;
        self.0 = set;
        Some(())
    }
}

/// What to do with the token of the HTTP reports (m3-http-inputs D2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub enum TokenAction {
    /// The default until the body is read, and never given out.
    #[default]
    Issue,
    Revoke,
}

impl Read for TokenAction {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        *self = match r.string()? {
            "issue" => TokenAction::Issue,
            "revoke" => TokenAction::Revoke,
            _ => return None,
        };
        Some(())
    }
}

/// Room for more slots than a request body can hold (a slot is at least 42 B of its 1024), so
/// that too many are a 422 naming `slots` and never a 400.
pub const SLOT_DTO_ROOM: usize = 24;

body! {
    /// `PUT schedule` (m2-schedule-boost D9): the whole document, every field required.
    pub struct ScheduleUpdate {
        pub enabled: bool,
        pub slots: Vec<ScheduleSlotUpdate, SLOT_DTO_ROOM>,
        pub sun_outside: bool,
        pub goal_wh: Option<u32>,
        /// Wider than its range, so that any integer is a 422 and not a 400.
        pub random_start_min: u32,
        pub time_zone: Option<TimeZoneUpdate>,
    }

    /// `POST inputs/measurements`, each value in the unit of its MQTT topic. Absent is `None`, `null`
    /// is `Some(None)`.
    pub(crate) struct MeasurementsReport {
        pub grid_power_w: Option<Option<Milli>> = optional,
        pub grid_current_l1_a: Option<Option<Milli>> = optional,
        pub grid_current_l2_a: Option<Option<Milli>> = optional,
        pub grid_current_l3_a: Option<Option<Milli>> = optional,
        pub grid_voltage_v: Option<Option<Milli>> = optional,
        pub grid_power_limit_w: Option<Option<Milli>> = optional,
        pub battery_power_w: Option<Option<Milli>> = optional,
        pub solar_power_w: Option<Option<Milli>> = optional,
        /// `true`, `false` or `null` only.
        pub grid_overrun: Option<Option<bool>> = optional,
    }

    /// `POST inputs/vehicle`, as [`MeasurementsReport`].
    pub(crate) struct VehicleReport {
        pub soc_pct: Option<Option<Milli>> = optional,
        pub range_km: Option<Option<Milli>> = optional,
        pub range_mi: Option<Option<Milli>> = optional,
        pub charge_time_left_s: Option<Option<Milli>> = optional,
        pub charge_limit_pct: Option<Option<Milli>> = optional,
    }

    pub struct LoginRequest {
        pub pin: Text<32>,
    }

    pub struct PinRequest {
        pub new_pin: Text<32>,
        pub current_pin: Option<Text<32>> = optional,
    }

    pub struct InstallerLimitsUpdate {
        pub max_current_ma: u32,
        /// Required (400 when missing). A wider type than the wire values (1 or 3) so any integer
        /// is a 422 `invalid_field` and not a 400.
        pub phases: u32,
    }

    /// `PUT installer/shedding` (m2-load-shedding D10): the whole document. A missing field is a
    /// 400, the nullable limits included; the numbers are wider than their ranges, so any integer is
    /// a 422 and not a 400.
    pub struct InstallerSheddingUpdate {
        pub enabled: bool,
        pub power_limit_w: Option<u32>,
        pub current_limit_ma: Option<u32>,
        pub refresh_delay_s: u32,
        pub fallback: Text<8>,
        pub rise_filter_s: u32,
    }

    /// `PUT installer/solar` (m2-solar-divert D7): the whole document, bounds as for
    /// [`InstallerSheddingUpdate`].
    pub struct InstallerSolarUpdate {
        pub enabled: bool,
        pub reference: Text<16>,
        pub accepted_grid_power_w: u32,
        pub hold_s: u32,
        pub battery: Text<16>,
        pub refresh_delay_s: u32,
    }

    /// `POST installer/energy/import`: the controller's total the installer read and confirmed.
    pub struct EnergyImportRequest {
        pub controller_total_wh: u64,
    }

    /// `POST installer/energy/reset`: must equal `"energy-reset"`; anything else, or nothing, is an
    /// unconfirmed reset (400).
    pub struct EnergyResetRequest {
        pub confirm: Text<16>,
    }

    pub struct InstallerSystemUpdate {
        pub hostname: Text<32>,
        pub sntp_server: Text<64>,
    }

    pub struct InstallerVoltageUpdate {
        pub nominal_voltage_mv: u32,
    }

    /// The whole list: more than 4 names, or one over 64 bytes, is 400.
    pub struct InstallerHostNamesUpdate {
        pub extra_host_names: Vec<Text<64>, { config::EXTRA_HOST_NAMES_MAX }>,
    }

    /// `PUT installer/led`. Wider than the stored types, so any integer is a 422 and not a 400.
    pub struct InstallerLedUpdate {
        pub brightness_pct: u32,
        pub rest_brightness_pct: u32,
        pub rest_delay_s: u32,
    }

    pub struct InstallerWakeUpdate {
        pub wake_vehicle: bool,
        pub short_charge: bool,
        pub manual_start: bool,
    }

    /// `PUT installer/display-text`: `controller`, `en` or `fr`, else 422.
    pub struct InstallerDisplayTextUpdate {
        pub display_text: Text<16>,
        pub off_at_rest: bool,
    }

    /// `PUT installer/access` (m3-settings-by-subject D6).
    /// `PUT installer/rfid` (`m4-rfid` D6): both options.
    pub struct RfidUpdate {
        pub required: bool,
        pub remote_start: bool,
    }

    /// A badge by its name: to remove, or to add. The length is that of `config`
    /// (`BADGE_NAME_MAX`), so a longer one is a 400 like any other invalid name.
    pub struct BadgeName {
        pub name: Text<20>,
    }

    pub struct AccessRequest {
        pub open_pages: PageNames,
        pub current_pin: Text<32>,
    }

    pub struct InputTokenRequest {
        pub action: TokenAction,
        pub current_pin: Text<32>,
    }

    /// `PUT installer/mqtt` (m2-mqtt-client D7): the whole connection settings; a measurement topic
    /// or `use_retained` here is a 400 (m2-measurements-page D3). Every string has a little more
    /// room than `config`'s bound, so a value that is only too long is a 422 naming its field and
    /// bounds, and a value far beyond is a 400. `password` absent keeps the stored one, a string
    /// replaces it and `""` clears it; `SecretText` redacts its `Debug` and wipes on drop (I13). An
    /// absent option keeps its stored value too (m3-mqtt-discovery D7).
    pub struct InstallerMqttUpdate {
        pub enabled: bool,
        pub host: Text<96>,
        /// Wider than the wire range, so any integer is a 422 and not a 400.
        pub port: u32,
        pub protocol: Text<8>,
        pub client_id: Text<48>,
        pub user: Text<48>,
        pub password: Option<SecretText<96>> = optional,
        pub base_topic: Text<48>,
        /// Absent keeps the stored value (`m6-mqtt-tls`).
        pub tls: Option<bool> = optional,
        pub home_assistant: Option<bool> = optional,
        pub accept_commands: Option<bool> = optional,
    }

    /// `PUT installer/measurements` (m2-measurements-page D3): the topics, whole. Bounds as for
    /// [`InstallerMqttUpdate`].
    pub struct InstallerMeasurementsUpdate {
        pub grid_power_topic: Text<72>,
        pub grid_current_l1_topic: Text<72>,
        pub grid_current_l2_topic: Text<72>,
        pub grid_current_l3_topic: Text<72>,
        pub grid_voltage_topic: Text<72>,
        /// Absent keeps the stored topic (m2-load-shedding D9): a client that does not know the
        /// field never lifts a lowered limit. `""` clears it.
        pub grid_power_limit_topic: Option<Text<72>> = optional,
        /// Absent keeps the stored topic, `""` clears it, as for the limit (m2-solar-divert D8).
        pub battery_power_topic: Option<Text<72>> = optional,
        pub solar_power_topic: Option<Text<72>> = optional,
        /// The overrun signal (`m5-overrun-signal` D6): absent keeps the stored value, `""` clears
        /// the topic.
        pub grid_overrun_topic: Option<Text<72>> = optional,
        pub grid_overrun_delay_s: Option<u32> = optional,
        /// Absent is `false`, the safe default: a client that does not know the option turns it off
        /// rather than keeping it silently (D11).
        pub use_retained: bool = default,
        /// The readings that come over HTTP. Absent keeps the stored choice (m3-http-inputs D3).
        pub http_inputs: Option<ReadingNames> = optional,
    }

    /// `PUT installer/vehicle` (m3-vehicle-data D6): the whole document. Bounds as for
    /// [`InstallerMqttUpdate`].
    pub struct InstallerVehicleUpdate {
        pub soc_topic: Text<72>,
        pub range_topic: Text<72>,
        pub range_unit: Text<8>,
        pub charge_time_left_topic: Text<72>,
        pub charge_limit_topic: Text<72>,
        /// As in [`InstallerMeasurementsUpdate`].
        pub http_inputs: Option<ReadingNames> = optional,
    }

    /// `POST installer/wifi-join`. Over 32 or 63 bytes is 400; the configuration's rules are 422
    /// (`config::validate_wifi_join`). `wifi_psk` absent reuses the stored password for the stored
    /// network only (`wifi_join::admit`), `""` is an open network. `SecretText` redacts its `Debug`,
    /// so this type never formats the password, and wipes its buffer on drop (I13).
    pub struct WifiJoinRequest {
        pub wifi_ssid: Text<32>,
        pub wifi_psk: Option<SecretText<63>> = optional,
    }

    /// `PUT installer/ap-password`. Over 63 bytes is 400; the WPA2 rule is `config`'s (422).
    pub struct InstallerApPasswordUpdate {
        pub ap_psk: Text<63>,
    }

    pub struct FactoryResetRequest {
        /// Must equal `"factory-reset"`; anything else is an unconfirmed reset (400).
        pub confirm: Text<16>,
        pub current_pin: Text<32>,
    }

    /// `POST installer/firmware/download`. Room for more than a version, so that an address in its
    /// place is a 422 that names the field.
    pub struct DownloadRequest {
        pub version: Text<64>,
    }

    /// `PUT installer/console`: the runtime-only `rapi_console` option.
    pub struct ConsoleToggle {
        pub rapi_console: bool,
    }

    /// `POST installer/console/rapi`. The command is parsed by `rapi::ConsoleCommand::parse` (422
    /// `command_refused` for any refusal, including text over 32 bytes); the 128 here only keeps
    /// the body fixed-size, and the text is never logged.
    pub struct ConsoleRapiRequest {
        pub command: Text<128>,
    }

    /// `PUT` of the three resources of the controller: one setting of the resource, and `confirm`
    /// with its name when it needs a confirmation. The numbers are wider than their ranges, so a
    /// value outside is a 422.
    pub struct ControllerUpdate {
        pub cable_detection: Option<bool> = optional,
        pub max_current_ma: Option<u32> = optional,
        pub hardware_max_current_ma: Option<u32> = optional,
        pub service_level: Option<u32> = optional,
        pub diode: Option<bool> = optional,
        pub vent: Option<bool> = optional,
        pub ground: Option<bool> = optional,
        pub stuck_relay: Option<bool> = optional,
        pub gfi_self_test: Option<bool> = optional,
        pub temperature: Option<bool> = optional,
        pub over_current: Option<bool> = optional,
        pub boot_lock: Option<bool> = optional,
        pub fault_counters: Option<u32> = optional,
        pub current_calibration: Option<CalibrationUpdate> = optional,
        pub display_type: Option<DisplayType> = optional,
        pub confirm: Option<Text<24>> = optional,
    }

    pub struct CalibrationUpdate {
        pub scale: i32,
        pub offset_ma: i32,
    }
}

/// Backlight of the controller's display, in a request and in an answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayType {
    #[default]
    Colour,
    Monochrome,
}

impl Read for DisplayType {
    fn read(&mut self, r: &mut Reader<'_>) -> Option<()> {
        *self = match r.string()? {
            "colour" => DisplayType::Colour,
            "monochrome" => DisplayType::Monochrome,
            _ => return None,
        };
        Some(())
    }
}
