//! Absolute validity ranges (design D3). Used on write and on read: a record whose values
//! fail here is unreadable. Relative checks (a user limit against the installer maximum)
//! are not made here: the charger clamps (review item 4).
use core::ops::RangeInclusive;

use evse_core::charger::{
    LimitValue, Mode, SessionLimit, UserSettings, WakeOptions, BADGE_SLOTS, MIN_LIMIT_MA,
    SESSION_LIMIT_MAX_RANGE, SESSION_LIMIT_MAX_S, SESSION_LIMIT_MAX_SOC_PCT, SESSION_LIMIT_MAX_WH,
    SESSION_LIMIT_MIN_RANGE, SESSION_LIMIT_MIN_S, SESSION_LIMIT_MIN_SOC_PCT, SESSION_LIMIT_MIN_WH,
    TEMPORARY_MAX_S, TEMPORARY_MIN_S,
};
use evse_core::measurement::RangeUnit;
use evse_core::schedule::{Schedule, Slot, MAX_GOAL_WH, MAX_RANDOM_START_MIN, MIN_GOAL_WH};
use evse_core::screen::DisplayText;
use evse_core::shedding::{Fallback, Settings as Shedding};
use evse_core::solar::{Battery, Reference, Settings as Solar};
use evse_core::status_led::{
    Settings as LedSettings, MAX_BRIGHTNESS_PCT, REST_DELAY_MAX_S, REST_DELAY_MIN_S,
};

use heapless::{String, Vec};

use crate::error::FieldError;
use crate::record::{
    Installer, MqttMeasurements, MqttProtocol, MqttSettings, OverrunSignal, PinRecord,
    SystemConfig, UserRecord, VehicleSettings, OVERRUN_DELAY_MAX_S, OVERRUN_DELAY_MIN_S,
};
use crate::rfid::{RfidSettings, BADGE_NAME_MAX};
use crate::secret::Secret;

pub const INSTALLER_MAX_MA_RANGE: RangeInclusive<u32> = MIN_LIMIT_MA..=80_000;
/// Absolute range of a stored user limit. Equal to the installer range today, kept separate
/// so the two cannot drift silently: the charger, not the record, bounds a user limit to
/// the installer maximum (review item 4).
pub const USER_LIMIT_MA_RANGE: RangeInclusive<u32> = MIN_LIMIT_MA..=80_000;
pub const VOLTAGE_MV_RANGE: RangeInclusive<u32> = 100_000..=260_000;
/// 2026-01-01T00:00:00Z: no stored or sampled time may precede it.
pub const BUILD_FLOOR_UNIX_S: u64 = 1_767_225_600;

const PIN_ITERATIONS: RangeInclusive<u32> = 1_000..=100_000;

fn range_u32(field: &'static str, v: u32, r: &RangeInclusive<u32>) -> Result<(), FieldError> {
    if r.contains(&v) {
        Ok(())
    } else {
        Err(FieldError::range(
            field,
            u64::from(*r.start()),
            u64::from(*r.end()),
        ))
    }
}

/// The phase counts an installer may set (m2-phases-energy-meter D9).
pub const INSTALLER_PHASES: [u64; 2] = [1, 3];

pub fn validate_installer(max_current_ma: u32, phases: u8) -> Result<Installer, FieldError> {
    range_u32("max_current_ma", max_current_ma, &INSTALLER_MAX_MA_RANGE)?;
    if !INSTALLER_PHASES.contains(&u64::from(phases)) {
        return Err(FieldError::one_of("phases", &INSTALLER_PHASES));
    }
    Ok(Installer {
        max_current_ma,
        phases,
        shedding: Shedding::DISABLED,
        solar: Solar::DEFAULT,
    })
}

// The bounds of m2-load-shedding ("Defaults and bounds").
const POWER_LIMIT_W_RANGE: RangeInclusive<u32> = 1_000..=500_000;
const CURRENT_LIMIT_MA_RANGE: RangeInclusive<u32> = MIN_LIMIT_MA..=1_000_000;
const REFRESH_DELAY_S_RANGE: RangeInclusive<u32> = 5..=600;
const RISE_FILTER_S_RANGE: RangeInclusive<u32> = 0..=900;

/// Unvalidated load shedding settings as submitted by a client (m2-load-shedding D8).
#[derive(Clone, Copy, Debug)]
pub struct SheddingInput<'a> {
    pub enabled: bool,
    /// `None`: no power limit. `Some(0)` is refused.
    pub power_limit_w: Option<u32>,
    /// Per phase. `None`: no current limit. `Some(0)` is refused.
    pub current_limit_ma: Option<u32>,
    pub refresh_delay_s: u32,
    /// `"stop"` or `"min"`.
    pub fallback: &'a str,
    pub rise_filter_s: u32,
}

/// Saturated, a value is still over every range, so it is refused by the range checks.
fn seconds(v: u32) -> u16 {
    u16::try_from(v).unwrap_or(u16::MAX)
}

/// The delay shared by load shedding and solar charging.
fn refresh_delay(v: u16) -> Result<(), FieldError> {
    range_u32("refresh_delay_s", u32::from(v), &REFRESH_DELAY_S_RANGE)
}

/// The shedding rules of m2-load-shedding. Total: any input yields `Ok` or the first broken field.
pub fn validate_shedding(i: &SheddingInput<'_>) -> Result<Shedding, FieldError> {
    let limit = |field, value: Option<u32>, range| match value {
        None => Ok(0),
        Some(v) => range_u32(field, v, range).map(|()| v),
    };
    let settings = Shedding {
        enabled: i.enabled,
        power_limit_w: limit("power_limit_w", i.power_limit_w, &POWER_LIMIT_W_RANGE)?,
        current_limit_ma: limit(
            "current_limit_ma",
            i.current_limit_ma,
            &CURRENT_LIMIT_MA_RANGE,
        )?,
        refresh_delay_s: seconds(i.refresh_delay_s),
        fallback: match i.fallback {
            "stop" => Fallback::Stop,
            "min" => Fallback::Min,
            _ => return Err(FieldError::format("fallback", "\"stop\" or \"min\"")),
        },
        rise_filter_s: seconds(i.rise_filter_s),
    };
    validate_new_shedding(&settings)?;
    Ok(settings)
}

/// The rules of [`validate_shedding`] on a built value, for a store asked by the installer: the
/// fields are public.
pub(crate) fn validate_new_shedding(s: &Shedding) -> Result<(), FieldError> {
    if enabled_without_limit(s) {
        return Err(no_limit_error());
    }
    validate_stored_shedding(s)
}

/// What an installer record may hold, on write and on read: the rules of [`validate_shedding`],
/// and also "enabled with no limit" with the fallback `stop`, which means "settings lost" and is
/// written when the limits are stored again after an unreadable record (m2-load-shedding D8).
pub(crate) fn validate_stored_shedding(s: &Shedding) -> Result<(), FieldError> {
    if enabled_without_limit(s) && s.fallback != Fallback::Stop {
        return Err(no_limit_error());
    }
    if s.power_limit_w != 0 {
        range_u32("power_limit_w", s.power_limit_w, &POWER_LIMIT_W_RANGE)?;
    }
    if s.current_limit_ma != 0 {
        range_u32(
            "current_limit_ma",
            s.current_limit_ma,
            &CURRENT_LIMIT_MA_RANGE,
        )?;
    }
    refresh_delay(s.refresh_delay_s)?;
    range_u32(
        "rise_filter_s",
        u32::from(s.rise_filter_s),
        &RISE_FILTER_S_RANGE,
    )
}

// The bounds of m2-solar-divert ("Solar settings are validated").
const ACCEPTED_GRID_POWER_W_RANGE: RangeInclusive<u32> = 0..=5_000;
const HOLD_S_RANGE: RangeInclusive<u32> = 0..=3_600;

/// Unvalidated solar settings as submitted by a client (m2-solar-divert D7).
#[derive(Clone, Copy, Debug)]
pub struct SolarInput<'a> {
    pub enabled: bool,
    /// `"grid"` or `"solar_power"`.
    pub reference: &'a str,
    pub accepted_grid_power_w: u32,
    pub hold_s: u32,
    /// `"none"`, `"battery_first"` or `"car_first"`.
    pub battery: &'a str,
    /// Shared with load shedding.
    pub refresh_delay_s: u32,
}

/// One store of the solar resource: its settings and the refresh delay that it shares with load
/// shedding (m2-solar-divert D5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolarUpdate {
    pub settings: Solar,
    pub refresh_delay_s: u16,
}

/// The solar rules of m2-solar-divert. Total: any input yields `Ok` or the first broken field.
pub fn validate_solar(i: &SolarInput<'_>) -> Result<SolarUpdate, FieldError> {
    let reference = match i.reference {
        "grid" => Reference::Grid,
        "solar_power" => Reference::SolarPower,
        _ => {
            let rule = "\"grid\" or \"solar_power\"";
            return Err(FieldError::format("reference", rule));
        }
    };
    let battery = match i.battery {
        "none" => Battery::None,
        "battery_first" => Battery::BatteryFirst,
        "car_first" => Battery::CarFirst,
        _ => {
            let rule = "\"none\", \"battery_first\" or \"car_first\"";
            return Err(FieldError::format("battery", rule));
        }
    };
    let update = SolarUpdate {
        settings: Solar {
            enabled: i.enabled,
            reference,
            accepted_w: i.accepted_grid_power_w,
            hold_s: seconds(i.hold_s),
            battery,
        },
        refresh_delay_s: seconds(i.refresh_delay_s),
    };
    validate_solar_update(&update)?;
    Ok(update)
}

/// The rules of [`validate_solar`] on a built value: the fields are public.
pub(crate) fn validate_solar_update(u: &SolarUpdate) -> Result<(), FieldError> {
    validate_stored_solar(&u.settings)?;
    refresh_delay(u.refresh_delay_s)
}

/// What an installer record may hold, on write and on read.
pub(crate) fn validate_stored_solar(s: &Solar) -> Result<(), FieldError> {
    range_u32(
        "accepted_grid_power_w",
        s.accepted_w,
        &ACCEPTED_GRID_POWER_W_RANGE,
    )?;
    range_u32("hold_s", u32::from(s.hold_s), &HOLD_S_RANGE)
}

fn enabled_without_limit(s: &Shedding) -> bool {
    s.enabled && s.power_limit_w == 0 && s.current_limit_ma == 0
}

fn no_limit_error() -> FieldError {
    FieldError::range(
        "power_limit_w",
        u64::from(*POWER_LIMIT_W_RANGE.start()),
        u64::from(*POWER_LIMIT_W_RANGE.end()),
    )
}

pub fn validate_nominal_voltage(nominal_voltage_mv: u32) -> Result<u32, FieldError> {
    range_u32("nominal_voltage_mv", nominal_voltage_mv, &VOLTAGE_MV_RANGE)?;
    Ok(nominal_voltage_mv)
}

/// Every mode is valid; limits use [`USER_LIMIT_MA_RANGE`] as absolute bounds.
pub fn validate_user(s: &UserSettings) -> Result<(), FieldError> {
    range_u32("permanent_ma", s.permanent_ma, &USER_LIMIT_MA_RANGE)?;
    if let Some(t) = s.temporary {
        range_u32("temporary_limit_ma", t.limit_ma, &USER_LIMIT_MA_RANGE)?;
        if t.set_at_unix_s < BUILD_FLOOR_UNIX_S {
            return Err(FieldError::range(
                "temporary_set_at_unix_s",
                BUILD_FLOOR_UNIX_S,
                u64::MAX,
            ));
        }
        let ok = t
            .until_unix_s
            .checked_sub(t.set_at_unix_s)
            .is_some_and(|d| {
                (u64::from(TEMPORARY_MIN_S)..=u64::from(TEMPORARY_MAX_S)).contains(&d)
            });
        if !ok {
            return Err(FieldError::range(
                "temporary_duration_s",
                u64::from(TEMPORARY_MIN_S),
                u64::from(TEMPORARY_MAX_S),
            ));
        }
    }
    Ok(())
}

/// The value of a session limit, in the bounds of `evse-core`, which does not check a restored one.
/// Any `from` and `reached` is a state the charger handles: a `from` above the session moves back to
/// it (m2-session-limits D5).
pub fn validate_session_limit(limit: &SessionLimit) -> Result<(), FieldError> {
    let ranges = SESSION_LIMIT_MIN_RANGE..=SESSION_LIMIT_MAX_RANGE;
    let (field, value, range) = match limit.value {
        LimitValue::DurationS(s) => (
            "session_limit_duration_s",
            s,
            SESSION_LIMIT_MIN_S..=SESSION_LIMIT_MAX_S,
        ),
        LimitValue::EnergyWh(wh) => (
            "session_limit_energy_wh",
            wh,
            SESSION_LIMIT_MIN_WH..=SESSION_LIMIT_MAX_WH,
        ),
        LimitValue::SocPct(pct) => (
            "session_limit_soc_pct",
            pct,
            SESSION_LIMIT_MIN_SOC_PCT..=SESSION_LIMIT_MAX_SOC_PCT,
        ),
        LimitValue::RangeKm(km) => ("session_limit_range_km", km, ranges),
        LimitValue::RangeMi(mi) => ("session_limit_range_mi", mi, ranges),
    };
    range_u32(field, value, &range)
}

/// What the user sets for mode Scheduled (m2-schedule-boost D2, D3): each slot, the goal and the
/// zone in their bounds; while on, at least one slot and a zone. Accepts what
/// [`Schedule::is_valid`] accepts, and names the field that it refuses.
pub fn validate_schedule(s: &Schedule) -> Result<(), FieldError> {
    let slots = s.slots.as_slice();
    if !slots.iter().all(Slot::is_valid) {
        return Err(FieldError::format(
            "slots",
            "at least one day, minutes 0 to 1439",
        ));
    }
    if let Some(wh) = s.goal_wh {
        range_u32("goal_wh", wh, &(MIN_GOAL_WH..=MAX_GOAL_WH))?;
    }
    range_u32(
        "random_start_min",
        u32::from(s.random_start_min),
        &(0..=u32::from(MAX_RANDOM_START_MIN)),
    )?;
    if s.zone.as_ref().is_some_and(|z| !z.is_valid()) {
        return Err(FieldError::format("time_zone", "a valid time zone rule"));
    }
    if s.enabled && slots.is_empty() {
        return Err(FieldError::format("slots", "at least one while enabled"));
    }
    if s.enabled && s.zone.is_none() {
        return Err(FieldError::format("time_zone", "required while enabled"));
    }
    Ok(())
}

/// What a user record may hold, on write and on read: mode Scheduled only beside a schedule that is
/// on (m2-schedule-boost D8, INV9), which has a slot and a zone since it is valid.
pub(crate) fn validate_user_record(u: &UserRecord) -> Result<(), FieldError> {
    validate_user(&u.settings)?;
    if let Some(limit) = &u.limit {
        validate_session_limit(limit)?;
    }
    validate_schedule(&u.schedule)?;
    if u.settings.mode == Mode::Scheduled && !u.schedule.enabled {
        return Err(FieldError::format("mode", "scheduled needs a schedule"));
    }
    Ok(())
}

pub fn validate_pin_record(p: &PinRecord) -> Result<(), FieldError> {
    if p.alg != 1 {
        return Err(FieldError::range("pin_alg", 1, 1));
    }
    range_u32("pin_iterations", p.iterations, &PIN_ITERATIONS)
}

/// Unvalidated system settings as submitted by a client.
#[derive(Clone, Copy)]
pub struct SystemInput<'a> {
    pub nominal_voltage_mv: u32,
    pub hostname: &'a str,
    pub wifi_ssid: &'a str,
    pub wifi_psk: &'a str,
    pub sntp_server: &'a str,
    pub extra_host_names: &'a [&'a str],
}

/// Known limits, by design:
/// - the SSID is a `&str`, so an SSID that is not valid UTF-8 cannot be configured; it
///   must not contain U+0000..=U+001F, because a NUL truncates it in the C ESP-IDF APIs;
/// - the PSK is a passphrase of 8..=63 printable ASCII characters: a raw 64-hex-digit PMK
///   is refused;
/// - the hostname `localhost` is reserved: the API's Host/Origin allow-list includes
///   `<hostname>`.
pub fn validate_system(i: &SystemInput<'_>) -> Result<SystemConfig, FieldError> {
    validate_nominal_voltage(i.nominal_voltage_mv)?;
    check_hostname(i.hostname)?;
    check_ssid(i.wifi_ssid)?;
    check_psk(i.wifi_psk)?;
    check_sntp_server(i.sntp_server)?;
    check_extra_host_names(i.extra_host_names)?;
    // Lengths were checked above, so the conversions cannot fail.
    let fit = |f: &'static str, max: usize| FieldError::length(f, 0, max);
    let mut extra_host_names = Vec::new();
    for n in i.extra_host_names {
        let name = String::try_from(*n).map_err(|_| names_error())?;
        extra_host_names.push(name).map_err(|_| names_error())?;
    }
    Ok(SystemConfig {
        nominal_voltage_mv: i.nominal_voltage_mv,
        hostname: i.hostname.try_into().map_err(|_| fit("hostname", 32))?,
        wifi_ssid: i.wifi_ssid.try_into().map_err(|_| fit("wifi_ssid", 32))?,
        wifi_psk: Secret::from_bytes(i.wifi_psk.as_bytes()).ok_or(fit("wifi_psk", 63))?,
        sntp_server: i
            .sntp_server
            .try_into()
            .map_err(|_| fit("sntp_server", 64))?,
        extra_host_names,
        voltage_lost: false,
        extra_host_names_dropped: false,
        led: LedSettings::DEFAULT,
        display_text: DisplayText::Controller,
        display_off_at_rest: true,
        wake: WakeOptions::default(),
    })
}

/// The settings of the status LEDs. Wider than the stored types, so that any number submitted is
/// refused by name, never cut to fit.
pub fn validate_led(
    brightness_pct: u32,
    rest_brightness_pct: u32,
    rest_delay_s: u32,
) -> Result<LedSettings, FieldError> {
    let percent = 0..=u32::from(MAX_BRIGHTNESS_PCT);
    range_u32("brightness_pct", brightness_pct, &percent)?;
    range_u32("rest_brightness_pct", rest_brightness_pct, &percent)?;
    let delay = u32::from(REST_DELAY_MIN_S)..=u32::from(REST_DELAY_MAX_S);
    range_u32("rest_delay_s", rest_delay_s, &delay)?;
    // The casts keep the value: each one was bounded above by its own type.
    Ok(LedSettings {
        brightness_pct: brightness_pct as u8,
        rest_brightness_pct: rest_brightness_pct as u8,
        rest_delay_s: rest_delay_s as u16,
    })
}

/// Most extra host names a system record holds.
pub const EXTRA_HOST_NAMES_MAX: usize = 4;
/// Longest host name, in bytes: the API Host bound (`m1-api-v1` D8).
pub const HOST_NAME_MAX_LEN: usize = 64;

fn names_error() -> FieldError {
    FieldError::length("extra_host_names", 1, HOST_NAME_MAX_LEN)
}

fn check_extra_host_names(names: &[&str]) -> Result<(), FieldError> {
    if names.len() > EXTRA_HOST_NAMES_MAX {
        return Err(FieldError::format("extra_host_names", "at most 4 names"));
    }
    if names.iter().all(|n| is_valid_host_name(n)) {
        Ok(())
    } else {
        Err(names_error())
    }
}

/// The host name rule of design D3 for stored extra host names (`m1-api-v1` D9): 1..=64
/// bytes of lowercase RFC 1123 labels joined by single dots, last label not all digits (no
/// IPv4 literal), and not one of `RESERVED_NAMES` nor under one. Single-label names pass.
/// Total.
pub fn is_valid_host_name(name: &str) -> bool {
    let reserved =
        |r: &str| name == r || name.strip_suffix(r).is_some_and(|stem| stem.ends_with('.'));
    (1..=HOST_NAME_MAX_LEN).contains(&name.len())
        && name.split('.').all(|l| is_label(l, true))
        && name
            .rsplit('.')
            .next()
            .is_some_and(|last| !last.bytes().all(|c| c.is_ascii_digit()))
        && !RESERVED_NAMES.iter().any(|r| reserved(r))
}

/// Reserved names and everything under them: loopback (`localhost` and the aliases of a
/// stock `/etc/hosts`, which a dev server on the user's PC would answer for) and mDNS
/// (`local`, which only another host could answer for).
const RESERVED_NAMES: [&str; 7] = [
    "localhost",
    "localhost.localdomain",
    "localhost4",
    "localhost6",
    "ip6-localhost",
    "ip6-loopback",
    "local",
];

fn is_label(s: &str, lowercase_only: bool) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
        && b.iter().all(|&c| {
            c.is_ascii_digit()
                || c == b'-'
                || c.is_ascii_lowercase()
                || (!lowercase_only && c.is_ascii_uppercase())
        })
}

fn check_hostname(h: &str) -> Result<(), FieldError> {
    if h.is_empty() || h.len() > 32 {
        return Err(FieldError::length("hostname", 1, 32));
    }
    if h == "localhost" {
        return Err(FieldError::format("hostname", "localhost is reserved"));
    }
    if is_label(h, true) {
        Ok(())
    } else {
        Err(FieldError::format(
            "hostname",
            "lowercase letters, digits and '-', no leading or trailing '-', no dots",
        ))
    }
}

/// The network of a Wi-Fi join (`m1-setup-network` D5): the stored settings' rules for the SSID
/// and the password, and the SSID must not be empty, since an empty one means "no network".
pub fn validate_wifi_join(ssid: &str, psk: &str) -> Result<(), FieldError> {
    if ssid.is_empty() {
        return Err(FieldError::length("wifi_ssid", 1, 32));
    }
    check_ssid(ssid)?;
    check_psk(psk)
}

fn check_ssid(s: &str) -> Result<(), FieldError> {
    if s.len() > 32 {
        return Err(FieldError::length("wifi_ssid", 0, 32));
    }
    if s.bytes().any(|c| c < 0x20 || c == 0x7f) {
        return Err(FieldError::format("wifi_ssid", "no control characters"));
    }
    Ok(())
}

fn check_psk(p: &str) -> Result<(), FieldError> {
    if !p.is_empty() && !(8..=63).contains(&p.len()) {
        return Err(FieldError::length("wifi_psk", 8, 63));
    }
    if p.bytes().all(|c| (0x20..=0x7e).contains(&c)) {
        Ok(())
    } else {
        Err(FieldError::format("wifi_psk", "printable ASCII"))
    }
}

/// The provisioning AP password: WPA2 needs 8..=63 printable ASCII, and unlike the
/// station PSK it can never be empty.
pub fn validate_ap_psk(p: &str) -> Result<(), FieldError> {
    if !(8..=63).contains(&p.len()) {
        return Err(FieldError::length("ap_psk", 8, 63));
    }
    if p.bytes().all(|c| (0x20..=0x7e).contains(&c)) {
        Ok(())
    } else {
        Err(FieldError::format("ap_psk", "printable ASCII"))
    }
}

fn check_sntp_server(s: &str) -> Result<(), FieldError> {
    if s.is_empty() {
        return Ok(()); // SNTP disabled
    }
    check_host("sntp_server", s)
}

/// A host name or IPv4 literal of at most 64 bytes, no trailing dot (SNTP server, MQTT broker).
fn check_host(field: &'static str, s: &str) -> Result<(), FieldError> {
    if s.len() > 64 {
        return Err(FieldError::length(field, 0, 64));
    }
    let bad = || FieldError::format(field, "host name or IPv4 address, no trailing dot");
    if s.bytes().all(|c| c.is_ascii_digit() || c == b'.') {
        let mut parts = 0;
        for p in s.split('.') {
            parts += 1;
            if p.is_empty() || p.len() > 3 || p.parse::<u16>().map_or(true, |n| n > 255) {
                return Err(bad());
            }
        }
        return if parts == 4 { Ok(()) } else { Err(bad()) };
    }
    if s.split('.').all(|l| is_label(l, false)) {
        Ok(())
    } else {
        Err(bad())
    }
}

/// The unvalidated measurement part ([`MqttMeasurements`]). Its HTTP inputs are set on the validated
/// value, once the fields that a client left out are filled in: staging checks them.
#[derive(Clone, Copy, Default)]
pub struct MqttMeasurementsInput<'a> {
    pub grid_power_topic: &'a str,
    pub grid_current_l1_topic: &'a str,
    pub grid_current_l2_topic: &'a str,
    pub grid_current_l3_topic: &'a str,
    pub grid_voltage_topic: &'a str,
    /// Accept retained messages (D11).
    pub use_retained: bool,
    /// The dynamic power limit (m2-load-shedding D9).
    pub grid_power_limit_topic: &'a str,
    /// Home battery power and solar power for the car (m2-solar-divert D8).
    pub battery_power_topic: &'a str,
    pub solar_power_topic: &'a str,
    /// The topic of the overrun signal. Its HTTP selection and its delay are set on the validated
    /// value, as the HTTP inputs are.
    pub grid_overrun_topic: &'a str,
}

/// The rules the measurement part can be held to alone (m2-measurements-page D2): lengths, topic
/// syntax, distinct topics. "Not under the base topic" needs the stored connection: it is checked
/// with the whole record at staging.
pub fn validate_mqtt_measurements(
    i: &MqttMeasurementsInput<'_>,
) -> Result<MqttMeasurements, FieldError> {
    let measurements = bounded_measurements(i)?;
    check_topics(&measurements.all_topics(), &[], None)?;
    Ok(measurements)
}

/// A badge number of 4, 7 or 10 bytes. A 4-byte one starting with 0x08 changes at each
/// presentation (ISO 14443-3, most phones), and one starting with 0x88 (the cascade tag) is only a
/// part of a longer number: neither is stored.
pub fn validate_badge_number(number: &[u8]) -> Result<(), FieldError> {
    match number {
        [0x08 | 0x88, _, _, _] => Err(FieldError::format(
            "number",
            "a number of its own, the same at each presentation",
        )),
        _ if matches!(number.len(), 4 | 7 | 10) => Ok(()),
        _ => Err(FieldError::one_of("number", &[4, 7, 10])),
    }
}

/// A badge name of 1 to 20 UTF-8 bytes, not blank, without control characters.
pub fn validate_badge_name(name: &str) -> Result<(), FieldError> {
    if name.is_empty() || name.len() > BADGE_NAME_MAX {
        return Err(FieldError::length("name", 1, BADGE_NAME_MAX));
    }
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(FieldError::format(
            "name",
            "not blank, no control characters",
        ));
    }
    Ok(())
}

/// The rules between the places and the options of the RFID record; each badge was checked when it
/// was built.
pub(crate) fn validate_rfid(r: &RfidSettings) -> Result<(), FieldError> {
    let used = (0..BADGE_SLOTS)
        .zip(&r.badges)
        .filter(|(_, b)| !b.is_empty());
    for (slot, badge) in used {
        // The first badge with this number, and with this name, is this one.
        if r.slot_of(badge.number()) != Some(slot)
            || r.slot_named(badge.name()) != Some(usize::from(slot))
        {
            return Err(FieldError::format("badges", "distinct numbers and names"));
        }
    }
    if r.required && r.is_empty() {
        return Err(FieldError::format("required", "at least one badge"));
    }
    if r.remote_start && !r.required {
        return Err(FieldError::format(
            "remote_start",
            "only with a required badge",
        ));
    }
    Ok(())
}

/// Unvalidated vehicle settings as submitted by a client (m3-vehicle-data D6). The HTTP inputs are set
/// later, as for [`MqttMeasurementsInput`].
#[derive(Clone, Copy, Default)]
pub struct VehicleInput<'a> {
    pub soc_topic: &'a str,
    pub range_topic: &'a str,
    /// `"km"` or `"mi"`.
    pub range_unit: &'a str,
    pub charge_time_left_topic: &'a str,
    pub charge_limit_topic: &'a str,
}

/// The rules that the vehicle settings can be held to alone; those against the MQTT settings are
/// checked at staging, as for [`validate_mqtt_measurements`].
pub fn validate_vehicle(i: &VehicleInput<'_>) -> Result<VehicleSettings, FieldError> {
    let settings = VehicleSettings {
        soc_topic: bounded("soc_topic", i.soc_topic, 0)?,
        range_topic: bounded("range_topic", i.range_topic, 0)?,
        range_unit: RangeUnit::parse(i.range_unit)
            .ok_or_else(|| FieldError::format("range_unit", "\"km\" or \"mi\""))?,
        charge_time_left_topic: bounded("charge_time_left_topic", i.charge_time_left_topic, 0)?,
        charge_limit_topic: bounded("charge_limit_topic", i.charge_limit_topic, 0)?,
        http_inputs: 0,
    };
    validate_vehicle_fields(&settings)?;
    Ok(settings)
}

/// The rules of [`validate_vehicle`] on a built value: used on write and on read.
pub(crate) fn validate_vehicle_fields(v: &VehicleSettings) -> Result<(), FieldError> {
    check_topics(&v.topics(), &[], None)?;
    check_http_inputs(v.http_inputs, &v.topics())
}

/// The rules of [`validate_vehicle`], and those against the MQTT settings in force (m3-vehicle-data
/// D5).
pub(crate) fn check_vehicle_beside(
    v: &VehicleSettings,
    mqtt: &MqttSettings,
) -> Result<(), FieldError> {
    let measured = mqtt.measurements.all_topics();
    check_topics(&v.topics(), &measured, Some(&mqtt.base_topic))?;
    check_http_inputs(v.http_inputs, &v.topics())
}

/// The topics of valid MQTT settings against the vehicle ones in force: names a measurement on a
/// vehicle topic, else a vehicle topic that the base topic covers.
pub(crate) fn check_mqtt_beside(m: &MqttSettings, v: &VehicleSettings) -> Result<(), FieldError> {
    check_topics(&m.measurements.all_topics(), &v.topics(), None)?;
    check_topics(&v.topics(), &[], Some(&m.base_topic))
}

fn bounded_measurements(i: &MqttMeasurementsInput<'_>) -> Result<MqttMeasurements, FieldError> {
    Ok(MqttMeasurements {
        grid_power_topic: bounded("grid_power_topic", i.grid_power_topic, 0)?,
        grid_current_l1_topic: bounded("grid_current_l1_topic", i.grid_current_l1_topic, 0)?,
        grid_current_l2_topic: bounded("grid_current_l2_topic", i.grid_current_l2_topic, 0)?,
        grid_current_l3_topic: bounded("grid_current_l3_topic", i.grid_current_l3_topic, 0)?,
        grid_voltage_topic: bounded("grid_voltage_topic", i.grid_voltage_topic, 0)?,
        use_retained: i.use_retained,
        grid_power_limit_topic: bounded("grid_power_limit_topic", i.grid_power_limit_topic, 0)?,
        battery_power_topic: bounded("battery_power_topic", i.battery_power_topic, 0)?,
        solar_power_topic: bounded("solar_power_topic", i.solar_power_topic, 0)?,
        http_inputs: 0,
        overrun: OverrunSignal {
            topic: bounded("grid_overrun_topic", i.grid_overrun_topic, 0)?,
            ..OverrunSignal::default()
        },
    })
}

/// Unvalidated MQTT settings as submitted by a client (m2-mqtt-client D7). The password is the
/// one to store: the API fills in the stored one when the field was absent.
#[derive(Clone, Copy)]
pub struct MqttInput<'a> {
    pub enabled: bool,
    pub host: &'a str,
    pub port: u32,
    /// `"5"` or `"3.1.1"`.
    pub protocol: &'a str,
    /// Empty: the default `nova-<device id>`.
    pub client_id: &'a str,
    pub user: &'a str,
    pub password: &'a str,
    pub base_topic: &'a str,
    pub tls: bool,
    pub home_assistant: bool,
    pub accept_commands: bool,
    /// A PUT of the connection alone leaves it at its default.
    pub measurements: MqttMeasurementsInput<'a>,
}

fn bounded<const N: usize>(
    field: &'static str,
    s: &str,
    min: usize,
) -> Result<String<N>, FieldError> {
    String::try_from(s).map_err(|_| FieldError::length(field, min, N))
}

/// The MQTT rules of m2-mqtt-client D7. `device_id` (the last 3 MAC bytes) names the default
/// client id of an empty one. Total: any input yields `Ok` or the first broken field.
pub fn validate_mqtt(i: &MqttInput<'_>, device_id: [u8; 3]) -> Result<MqttSettings, FieldError> {
    let default = MqttSettings::fail_safe(device_id);
    let protocol = MqttProtocol::parse(i.protocol)
        .ok_or_else(|| FieldError::format("protocol", "\"5\" or \"3.1.1\""))?;
    let port = u16::try_from(i.port).map_err(|_| FieldError::range("port", 1, 65535))?;
    let client_id = if i.client_id.is_empty() {
        default.client_id
    } else {
        bounded("client_id", i.client_id, 1)?
    };
    let settings = MqttSettings {
        enabled: i.enabled,
        host: bounded("host", i.host, 1)?,
        port,
        protocol,
        client_id,
        user: bounded("user", i.user, 0)?,
        password: Secret::from_bytes(i.password.as_bytes())
            .ok_or(FieldError::length("password", 0, 64))?,
        base_topic: bounded("base_topic", i.base_topic, 1)?,
        tls: i.tls,
        home_assistant: i.home_assistant,
        accept_commands: i.accept_commands,
        measurements: bounded_measurements(&i.measurements)?,
    };
    validate_mqtt_fields(&settings)?;
    check_base_topic_of_others(&settings.base_topic)?;
    Ok(settings)
}

/// Nova's own topics must not land among those of others (m3-mqtt-discovery D7): `homeassistant`
/// is Home Assistant's, and under `<base of another charger>/set` they would be commands for it.
/// Refused from a client only, not in a record stored before the rule.
fn check_base_topic_of_others(base: &str) -> Result<(), FieldError> {
    if base.split('/').next() == Some("homeassistant") || base.rsplit('/').next() == Some("set") {
        return Err(FieldError::format(
            "base_topic",
            "not under homeassistant, not ending in set",
        ));
    }
    Ok(())
}

/// The rules of [`validate_mqtt`] on a built value (lengths are the types'), except the one on
/// the topics of others: used on write and on read, so a record that breaks one is unreadable.
pub(crate) fn validate_mqtt_fields(m: &MqttSettings) -> Result<(), FieldError> {
    if m.host.is_empty() {
        if m.enabled {
            return Err(FieldError::length("host", 1, 64));
        }
    } else {
        check_host("host", &m.host)?;
        // mDNS names are out of v1 (m2-mqtt-client Q1): only a unicast DNS name or an IPv4 address.
        if m.host
            .rsplit('.')
            .next()
            .is_some_and(|l| l.eq_ignore_ascii_case("local"))
        {
            return Err(FieldError::format("host", "no .local name"));
        }
    }
    if m.port == 0 {
        return Err(FieldError::range("port", 1, 65535));
    }
    let id = m.client_id.as_bytes();
    if id.is_empty()
        || !id
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
    {
        return Err(FieldError::format(
            "client_id",
            "1 to 23 letters, digits, '_' or '-'",
        ));
    }
    // A NUL cannot be sent in an MQTT string.
    if m.user.contains('\0') {
        return Err(FieldError::format("user", "no NUL"));
    }
    if m.password.expose().contains(&0) {
        return Err(FieldError::format("password", "no NUL"));
    }
    if m.password.is_set() && m.user.is_empty() {
        return Err(FieldError::format("password", "needs a user"));
    }
    if m.base_topic.is_empty() {
        return Err(FieldError::length("base_topic", 1, 32));
    }
    check_topic("base_topic", &m.base_topic)?;
    check_topics(&m.measurements.all_topics(), &[], Some(&m.base_topic))?;
    check_http_inputs(m.measurements.http_inputs, &m.topics())?;
    check_overrun(&m.measurements.overrun)
}

/// The signal has its own byte beside the HTTP inputs, and one source at most.
fn check_overrun(signal: &OverrunSignal) -> Result<(), FieldError> {
    if signal.http && !signal.topic.is_empty() {
        return Err(two_sources());
    }
    let bounds = OVERRUN_DELAY_MIN_S..=OVERRUN_DELAY_MAX_S;
    if !bounds.contains(&signal.delay_s) {
        return Err(FieldError::range(
            "grid_overrun_delay_s",
            u64::from(OVERRUN_DELAY_MIN_S),
            u64::from(OVERRUN_DELAY_MAX_S),
        ));
    }
    Ok(())
}

/// Each bit stands for one of `topics`, which is then empty: a reading never has two sources.
fn check_http_inputs(http_inputs: u8, topics: &[(&'static str, &str)]) -> Result<(), FieldError> {
    let allowed = |n: usize| topics.get(n).is_some_and(|(_, topic)| topic.is_empty());
    if (0..8).all(|n| http_inputs & (1 << n) == 0 || allowed(n)) {
        Ok(())
    } else {
        Err(two_sources())
    }
}

fn two_sources() -> FieldError {
    FieldError::format("http_inputs", "readings that have no topic")
}

/// Each set topic is valid, not under `base_topic` when one is given, and unlike the ones before it
/// and the `others`.
fn check_topics(
    topics: &[(&'static str, &str)],
    others: &[(&'static str, &str)],
    base_topic: Option<&str>,
) -> Result<(), FieldError> {
    for (n, (field, topic)) in topics.iter().enumerate() {
        if topic.is_empty() {
            continue;
        }
        check_topic(field, topic)?;
        let under_base = base_topic
            .and_then(|base| topic.strip_prefix(base))
            .is_some_and(|rest| rest.starts_with('/'));
        if under_base {
            return Err(FieldError::format(field, "not under the base topic"));
        }
        let mut before = topics.iter().take(n).chain(others);
        if before.any(|(_, other)| other == topic) {
            return Err(FieldError::format(field, "distinct from the other topics"));
        }
    }
    Ok(())
}

fn check_topic(field: &'static str, t: &str) -> Result<(), FieldError> {
    if t.bytes().any(|c| c == 0 || c == b'+' || c == b'#') {
        return Err(FieldError::format(field, "no NUL, '+' or '#'"));
    }
    if t.starts_with('$') {
        return Err(FieldError::format(field, "not starting with '$'"));
    }
    if t.starts_with('/') || t.ends_with('/') {
        return Err(FieldError::format(field, "no leading or trailing '/'"));
    }
    Ok(())
}
