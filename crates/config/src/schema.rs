//! Every stored record: its fixed part, in the order of the bytes, then its optional entries.
//! The bytes around them are in [`crate::codec`], the ranges in [`crate::validate`], the conversions
//! to and from the domain types in [`crate::record`].
//!
//! These types are the flash format. They stay apart from the domain types, so that a change in
//! `evse-core` cannot change what is stored, and private to this crate: they hold secrets in clear.
//! Texts are borrowed, from the record on read and from the settings on write; their longest length
//! is the one of the domain type.
//!
//! # Adding an option
//!
//! 1. One line in the `entries!` of the record:
//!    ```text
//!    entries! {
//!        RecordKey::User, version FIRST_VERSION, User<'_>, UserEntries {
//!            /// Stop at this state of charge, %.
//!            1 => target_soc_pct: Option<u8> = None, if dropped "the charge goes on without this limit";
//!        }
//!    }
//!    ```
//! 2. The field of the domain type, and its range in `validate.rs`.
//! 3. The conversion: the build fails in `record.rs` where the entry must be read and written.
//! 4. An option of the user record that is a new field of `UserRecord`: the build fails in
//!    `manager.rs` where it must be taken from the record (`load`), compared (`Candidate::is`) and
//!    written (`Candidate::record`, then `UserWriter::as_written`). By hand: the function that sets
//!    it calls `refresh_dirty`, and `factory_reset` puts back its default.
//!
//! An option at its default is not stored. **An older image** ignores an entry that it does not know,
//! and drops it when it next writes that record: "if dropped" says what the user then loses.
//!
//! # Rules
//!
//! - A number is above the last one ever used in that record. It is never used again, nor given
//!   another meaning, unit or type.
//! - An entry never carries, lowers, or changes the meaning of: Off, the installer maximum, the phase
//!   count, a load shedding limit, fallback or input (topic, unit, sign), a permission gate, or
//!   access. Six may be entries: the list of open pages, whose loss closes every page but
//!   Schedule; a comfort limit on a session (time, energy, state of charge, range); the random
//!   start window of the schedule, which holds back the gate of the schedule and whose loss starts a
//!   charge at the planned time; the manual start option, whose loss gives back the automatic start;
//!   the start given to a car, whose loss makes it wait; and the encryption of the broker
//!   connection, whose loss makes it go in clear (`m6-mqtt-tls` D3: an older image can only come
//!   back before the option can be changed).
//! - The fixed part and the entries that exist never change: no new field, variant or accepted value,
//!   no wider or narrower range. An older image would find the whole record unreadable.
//! - The order of the variants of an enum is part of the format, as the order of the fields is: a
//!   variant is stored as its position, not as its name.
//!   A test counts the variants of each enum.
//! - The fixed part holds what an older image must apply (Off, for example), an entry holds the rest.
//!   An entry stays valid whatever an older image changes in the rest of the record.
//! - An entry of the user record never blocks an Off. One that cannot be encoded is left out of the
//!   write; if one is out of range, all are (`codec::encode_despite_entries`).
//! - Anything else needs a new version of the record, and the versions from 0x80 on stay readable.
use evse_core::schedule::MAX_SLOTS;
use heapless::Vec;
use serde::{Deserialize, Serialize};

use crate::codec::{entries, FIRST_VERSION};
use crate::pages::Pages;
use crate::record::RecordKey;
use crate::rfid::{BADGES, BADGE_NAME_MAX, BADGE_NUMBER_MAX};
use crate::validate::EXTRA_HOST_NAMES_MAX;

// ---- key 1: what the user chose ----

#[derive(Serialize, Deserialize)]
pub(crate) struct User<'a> {
    /// `Scheduled` only with `schedule_enabled`.
    pub mode: Mode,
    /// Per phase.
    pub permanent_ma: u32,
    pub temporary: Option<TemporaryLimit>,
    pub session_limit: Option<SessionLimit>,
    pub schedule_enabled: bool,
    pub schedule_slots: Vec<Slot, MAX_SLOTS>,
    /// The sun may decide outside the slots.
    pub schedule_sun_outside: bool,
    /// Counted from plug-in.
    pub schedule_goal_wh: Option<u32>,
    #[serde(borrow)]
    pub time_zone: Option<TimeZone<'a>>,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum Mode {
    Normal,
    Off,
    Solar,
    Scheduled,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TemporaryLimit {
    /// Per phase.
    pub limit_ma: u32,
    pub set_at_unix_s: u64,
    pub until_unix_s: u64,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SessionLimit {
    pub value: LimitValue,
    /// Where the count started, in the unit of `value`.
    pub from: u32,
    pub reached: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum LimitValue {
    DurationS(u32),
    EnergyWh(u32),
}

/// A session limit on what the car says of itself.
#[derive(PartialEq, Serialize, Deserialize)]
pub(crate) struct VehicleLimit {
    pub value: VehicleLimitValue,
    pub reached: bool,
    /// It was set with a car connected.
    pub with_car: bool,
}

#[derive(PartialEq, Serialize, Deserialize)]
pub(crate) enum VehicleLimitValue {
    SocPct(u32),
    RangeKm(u32),
    RangeMi(u32),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Slot {
    /// The days it starts, bit 0 being Monday.
    pub days: u8,
    /// Minutes of the local day. An end that is not after the start is on the next day.
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct TimeZone<'a> {
    pub name: &'a str,
    /// From UTC, outside summer time.
    pub offset_min: i16,
    pub summer: Option<SummerTime>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SummerTime {
    /// From UTC.
    pub offset_min: i16,
    pub start: ClockChange,
    pub end: ClockChange,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ClockChange {
    /// 1 to 12.
    pub month: u8,
    /// 1 to 4, or 5 for the last one of the month.
    pub week: u8,
    /// 1 (Monday) to 7.
    pub weekday: u8,
    /// Of the local time in force before the change.
    pub minute: u16,
}

entries! { RecordKey::User, version FIRST_VERSION, User<'_>, UserEntries {
    /// The session limit is `session_limit` or this one, never both: with both, that one is read.
    1 => vehicle_limit: Option<VehicleLimit> = None, if dropped "the charge goes on without this limit";
    /// The random start window of the schedule, min.
    2 => random_start_min: u8 = 0, if dropped "each charge starts at the planned time of its slot";
    /// A car seen connected was started (`m5-manual-start` D4).
    3 => start_given: bool = false, if dropped "the car waits for a new start";
} }

// ---- key 2: what the installer chose ----

#[derive(Serialize, Deserialize)]
pub(crate) struct Installer {
    /// Per phase.
    pub max_current_ma: u32,
    /// 1 or 3.
    pub phases: u8,
    /// Enabled without any limit, and with the fallback `Stop`: the settings were lost.
    pub shedding_enabled: bool,
    /// Of the whole installation; 0 is none.
    pub shedding_power_limit_w: u32,
    /// Per phase; 0 is none.
    pub shedding_current_limit_ma: u32,
    /// Shared with solar charging.
    pub refresh_delay_s: u16,
    pub shedding_fallback: SheddingFallback,
    /// 0 is off.
    pub shedding_rise_filter_s: u16,
    pub solar_enabled: bool,
    pub solar_reference: SolarReference,
    /// Grid power accepted to reach the minimum current.
    pub solar_accepted_w: u32,
    /// How long a charge stays at the minimum without enough sun.
    pub solar_hold_s: u16,
    pub solar_battery: SolarBattery,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum SheddingFallback {
    Stop,
    Min,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum SolarReference {
    Grid,
    SolarPower,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum SolarBattery {
    None,
    BatteryFirst,
    CarFirst,
}

entries! { RecordKey::Installer, version FIRST_VERSION, Installer, InstallerEntries {} }

// ---- key 3: the network ----

#[derive(Serialize, Deserialize)]
pub(crate) struct System<'a> {
    pub nominal_voltage_mv: u32,
    pub hostname: &'a str,
    /// Empty: no network.
    pub wifi_ssid: &'a str,
    /// A secret. Empty: an open network.
    pub wifi_psk: &'a str,
    /// Empty: no time server.
    pub sntp_server: &'a str,
    /// Extra names that the API accepts.
    #[serde(borrow)]
    pub extra_host_names: Vec<&'a str, EXTRA_HOST_NAMES_MAX>,
}

entries! { RecordKey::System, version FIRST_VERSION, System<'_>, SystemEntries {
    /// `nominal_voltage_mv` is the default in place of a stored one that was lost, not a choice.
    1 => voltage_lost: bool = false, if dropped "the warning goes, the default voltage stays";
    /// `extra_host_names` is empty in place of a stored list that broke the rule, not by choice.
    2 => extra_host_names_dropped: bool = false, if dropped "the warning goes, the list stays empty";
    /// Brightness of the status LEDs, %.
    3 => led_brightness_pct: u8 = 40, if dropped "the light is back at its default brightness";
    /// Their brightness at rest, %.
    4 => led_rest_brightness_pct: u8 = 5, if dropped "the light rests at its default brightness";
    /// The time without a change before they rest, s.
    5 => led_rest_delay_s: u16 = 60, if dropped "the light rests after its default delay";
    /// Who writes the controller's display: 0 the controller, 1 to 8 Nova in `en`, `fr`, `es`,
    /// `de`, `cs`, `nl`, `it`, `pt` (`DisplayText`).
    6 => display_text: u8 = 0, if dropped "the controller writes its display again";
    /// The display that Nova writes goes dark while the LEDs rest.
    7 => display_off_at_rest: bool = true, if dropped "the display goes dark at rest again";
    /// Wake after a failed start, then short charge at plug-in.
    8 => wake: (bool, bool) = (false, false), if dropped "both vehicle wake options are off";
    /// A car charges only once started (`m5-manual-start` D7).
    9 => manual_start: bool = false, if dropped "a car charges as soon as it is plugged in";
} }

// ---- key 4: the installer PIN ----

#[derive(Serialize, Deserialize)]
pub(crate) struct Credentials {
    /// 1 is PBKDF2.
    pub alg: u8,
    pub iterations: u32,
    pub salt: [u8; 16],
    pub hash: [u8; 32],
}

entries! { RecordKey::Credentials, version FIRST_VERSION, Credentials, CredentialsEntries {
    /// The pages that do not ask for the password, one bit each ([`Pages`]).
    1 => open_pages: u16 = Pages::DEFAULT.bits(), if dropped "every page but Schedule asks for the password";
} }

// ---- key 5: Nova's own access point ----

#[derive(Serialize, Deserialize)]
pub(crate) struct Provisioning<'a> {
    /// A secret.
    pub ap_psk: &'a str,
}

entries! { RecordKey::Provisioning, version FIRST_VERSION, Provisioning<'_>, ProvisioningEntries {} }

// ---- key 6: the energy meter ----

#[derive(Serialize, Deserialize)]
pub(crate) struct Energy {
    pub total_mwh: u64,
    pub session_mwh: u64,
    pub session_time_s: u32,
    pub session_open: bool,
    /// The controller's total may still be imported.
    pub importable: bool,
}

entries! { RecordKey::Energy, version FIRST_VERSION, Energy, EnergyEntries {
    /// When the session opened, UTC; 0 when unknown.
    1 => session_started_at_s: u32 = 0, if dropped "the history lists the open session without its date";
} }

// ---- keys 7 and 8: where the readings come from ----

/// The version of the two records that may hold HTTP inputs.
pub(crate) const HTTP_INPUTS_VERSION: u8 = FIRST_VERSION + 1;

/// The fixed part of that version: the one of the first version, then one byte. Without an HTTP
/// input the first version is written.
#[derive(Serialize, Deserialize)]
pub(crate) struct WithHttpInputs<T> {
    pub record: T,
    /// The readings that come over HTTP and have no topic: bit n for the n-th topic of `record`, the
    /// first being 0.
    pub http_inputs: u8,
}

// ---- key 7: the MQTT client ----

/// The version of the MQTT record that holds the overrun signal (`m5-overrun-signal` D6).
pub(crate) const OVERRUN_VERSION: u8 = HTTP_INPUTS_VERSION + 1;

/// The fixed part of that version: the one of the HTTP inputs, mask included even when it is 0,
/// then the signal. A signal at its default is written in an earlier version.
#[derive(Serialize, Deserialize)]
pub(crate) struct WithOverrun<'a, T> {
    pub record: WithHttpInputs<T>,
    /// The signal comes over HTTP and has no topic.
    pub overrun_http: bool,
    pub overrun_topic: &'a str,
    pub overrun_delay_s: u8,
}

/// The only record that can be too long: the texts share 560 bytes with its entries.
#[derive(Serialize, Deserialize)]
pub(crate) struct Mqtt<'a> {
    pub enabled: bool,
    pub host: &'a str,
    pub port: u16,
    pub protocol: MqttProtocol,
    pub client_id: &'a str,
    pub user: &'a str,
    /// A secret.
    pub password: &'a str,
    pub base_topic: &'a str,
    /// The topics that Nova reads, empty when not subscribed. Units and signs: `evse_core::measurement`.
    pub grid_power_topic: &'a str,
    pub grid_current_l1_topic: &'a str,
    pub grid_current_l2_topic: &'a str,
    pub grid_current_l3_topic: &'a str,
    pub grid_voltage_topic: &'a str,
    /// Accept retained messages as readings.
    pub use_retained: bool,
    /// The dynamic power limit.
    pub grid_power_limit_topic: &'a str,
    pub battery_power_topic: &'a str,
    /// Solar power for the car.
    pub solar_power_topic: &'a str,
    /// Announce the entities.
    pub home_assistant: bool,
    pub accept_commands: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum MqttProtocol {
    V5,
    V3_1_1,
}

entries! { RecordKey::Mqtt, version OVERRUN_VERSION, Mqtt<'_>, MqttEntries {
    /// The broker connection is encrypted and verified.
    1 => tls: bool = false, if dropped "the connection to the broker is made in clear";
} }

// ---- key 8: what the car says of itself ----

/// The topics that Nova reads, empty when not subscribed. Units: `evse_core::measurement`.
#[derive(Serialize, Deserialize)]
pub(crate) struct Vehicle<'a> {
    pub soc_topic: &'a str,
    pub range_topic: &'a str,
    /// Of the values that arrive on `range_topic`.
    pub range_unit: RangeUnit,
    pub charge_time_left_topic: &'a str,
    /// Where the car stops by itself.
    pub charge_limit_topic: &'a str,
}

#[derive(Serialize, Deserialize)]
pub(crate) enum RangeUnit {
    Km,
    Mi,
}

entries! { RecordKey::Vehicle, version HTTP_INPUTS_VERSION, Vehicle<'_>, VehicleEntries {} }

// ---- key 9: who may charge ----

/// The access settings and the badges (m4-rfid D5), at most 520 B: the places are fixed, so that a
/// removal moves no other badge.
#[derive(Serialize, Deserialize)]
pub(crate) struct Rfid {
    /// A badge is needed to charge.
    pub required: bool,
    /// A remote Resume may stand for a badge.
    pub remote_start: bool,
    pub slots: [BadgeSlot; BADGES],
}

/// 32 B. Both lengths are 0 in an empty place.
#[derive(Serialize, Deserialize)]
pub(crate) struct BadgeSlot {
    pub number_len: u8,
    pub name_len: u8,
    pub number: [u8; BADGE_NUMBER_MAX],
    pub name: [u8; BADGE_NAME_MAX],
}

entries! { RecordKey::Rfid, version FIRST_VERSION, Rfid, RfidEntries {} }

// ---- key 10: who may send readings ----

#[derive(Serialize, Deserialize)]
pub(crate) struct InputToken {
    /// SHA-256 of the 32 random bytes of the token, which is not stored.
    pub digest: [u8; 32],
}

entries! { RecordKey::InputToken, version FIRST_VERSION, InputToken, InputTokenEntries {} }

#[cfg(test)]
mod tests {
    use serde::de::DeserializeOwned;

    use super::*;

    /// How many positions of `T` can be read, from 0 on. The byte after the position is the value of
    /// a [`LimitValue`] or a [`VehicleLimitValue`].
    fn variants<T: DeserializeOwned>() -> usize {
        (0..=0x7F)
            .take_while(|position| postcard::take_from_bytes::<T>(&[*position, 0]).is_ok())
            .count()
    }

    /// An older image finds the whole record unreadable if it meets a variant that it does not know:
    /// a new one needs a new version of the record.
    #[test]
    fn stored_enums_have_the_variants_of_version_0x80() {
        assert_eq!(variants::<Mode>(), 4);
        assert_eq!(variants::<LimitValue>(), 2);
        assert_eq!(variants::<SheddingFallback>(), 2);
        assert_eq!(variants::<SolarReference>(), 2);
        assert_eq!(variants::<SolarBattery>(), 3);
        assert_eq!(variants::<MqttProtocol>(), 2);
        assert_eq!(variants::<VehicleLimitValue>(), 3);
        assert_eq!(variants::<RangeUnit>(), 2);
    }

    /// An option of these records can open the unit or raise a limit. Adding a number here is a
    /// decision to review against the rules of the module.
    #[test]
    fn safety_records_have_only_the_allowed_entries() {
        const NONE: &[u8] = &[];
        assert_eq!(InstallerEntries::NUMBERS, NONE);
        assert_eq!(ProvisioningEntries::NUMBERS, NONE);
        // Access.
        assert_eq!(RfidEntries::NUMBERS, NONE);
        assert_eq!(InputTokenEntries::NUMBERS, NONE);
        // The inputs of load shedding are in the fixed part. The one entry encrypts the connection
        // (`m6-mqtt-tls` D3).
        assert_eq!(MqttEntries::NUMBERS, [1]);
        assert_eq!(VehicleEntries::NUMBERS, NONE);
        // The open pages, whose loss closes every page but Schedule.
        assert_eq!(CredentialsEntries::NUMBERS, [1]);
        // A limit on a session, which only stops a charge; the random start window, without
        // which a charge starts at its planned time; the start given to a car, without which it
        // waits.
        assert_eq!(UserEntries::NUMBERS, [1, 2, 3]);
        // The manual start option (9), without which a car charges when plugged in.
        assert_eq!(SystemEntries::NUMBERS, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    }
}
