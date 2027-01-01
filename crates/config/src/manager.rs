//! Sans-IO configuration manager (design D1, D4, D6, D8).
//!
//! Ownership: one task (the flash writer) owns the manager. It hands the stored records to
//! [`ConfigManager::load`] at boot, then loops on [`ConfigManager::poll_write`]: a
//! [`Step::Run`] is performed on flash and reported with [`ConfigManager::done`]; a
//! [`Step::Report`] is delivered as is. It polls again after every `done`,
//! `observe_user`, `stage_*` and `factory_reset` (staged writes are due at once), and
//! at [`ConfigManager::next_deadline_ms`]. One operation is in flight at a time, so records
//! reach flash in the order chosen here. There is no cancellation: an operation in flight
//! completes or fails before the next one starts. A reboot drops everything not yet
//! written; the next `load` sees the flash as it is, and D4 makes every prefix safe.
//!
//! Record formats wait for the image mark (m1-ota D7, [`ROLLBACK_SAFE`]): until
//! [`ConfigManager::image_confirmed`], a write in a format outside the rollback-safe set stays
//! queued ([`ConfigManager::writes_wait_for_mark`]); it is written once the image is confirmed (poll
//! again after `image_confirmed`), or refused by a factory reset like any queued job. The user
//! record is never deferred: it carries the Off.
//!
//! An image installed over a newer one may find a user record of a newer format
//! (m6-github-update 2.7). It runs on the fail-safe values, and leaves the record as it is for the
//! newer image, until the user asks for a change ([`ConfigManager::user_settings_asked`], the
//! schedule, the first installer maximum), a factory reset, or the image is confirmed. The record is
//! then replaced like any unreadable one. A start given to the car alone does not replace it.
//!
//! The manager owns the installer verdict (design D6): the accepted maximum, whether it is
//! saved, and whether a failed write is a decrease. The `m1-api-v1` applier keeps only its
//! generation counter, the commissioning flag and the submit path to the charger, and
//! adopts the [`Completion`] whose [`InstallerTicket`] matches the job its request staged.
//! Every staged installer, system or credentials job ends with exactly one completion,
//! through `done` or a [`Step::Report`]; retries carry no ticket.
//!
//! The user record holds the user settings, the session limit and the start given to a car
//! (m5-manual-start D7), which the charger publishes apart (m2-session-limits D6), and the schedule,
//! which this manager owns (m2-schedule-boost D8): [`ConfigManager::observe_user`] takes the first
//! three, [`ConfigManager::set_schedule`] the fourth, and they are compared and written as one
//! [`UserRecord`]. Mode Scheduled is written as Off while no schedule that is on goes with it in the
//! record.
//!
//! The installer record also holds the load shedding settings (m2-load-shedding D8) and the solar
//! settings (m2-solar-divert D7), each with its own job ([`ConfigManager::stage_shedding`],
//! [`ConfigManager::stage_solar`]). Requested writes of limits, shedding or solar settings never
//! wait or run together (`Busy`), and each one is built when it starts from the values in force, so
//! none overwrites what another stored. An unreadable record reads as "enabled with no limit"
//! ([`Shedding::UNREADABLE`]), kept across limits writes until the installer stores shedding
//! settings, and as the solar option off.
//!
//! The manager also owns core 0's energy [`Meter`] (m2-phases-energy-meter D1, D5, D7): the
//! `config` task feeds it each snapshot's counters ([`ConfigManager::observe_energy`]), and the
//! manager stores it, lowest priority, every [`ENERGY_SAVE_PERIOD_MS`] while it changes, at once
//! when a session closes (at most once per [`ENERGY_CLOSE_SAVE_MIN_SPACING_MS`]), and once
//! before a restart ([`ConfigManager::flush_energy`]). A meter reset or import is a staged job
//! with an [`EnergyTicket`], applied when its store completes. Energy writes wait for the image
//! mark, whether a record exists or not (D4).
//!
//! The last sessions ([`ConfigManager::history`], m4-session-history) are listed when the meter
//! closes them, and stored one [`Step::History`] at a time, after every other operation due.
//!
//! The MQTT settings and the vehicle topics share one job (m3-vehicle-data D5): no topic may be in
//! both records nor under the base topic, and one store at a time makes that check sure, against
//! topics that no other store is about to replace.
//!
//! The access settings and the badges (m4-rfid D5) are one list, changed by one small job at a
//! time: the record is built when its store starts, and the list changes when that store succeeds.
//!
//! The broker certificate (m6-mqtt-tls D2, D3) is not a record: one [`Step::Certificate`] at a time,
//! after every record operation due. It takes the slot of the MQTT settings.
//!
//! The input token (m3-http-inputs D2, D3) is known by its verifier, which works once its store
//! succeeded. A revocation works at once and for good, stored or not; one that could not be stored
//! says so, because the token would be back after a restart. A store during which the storage turned
//! read-only ([`OpResult`]) counts as failed, whatever the map says of it: nothing tells which verifier
//! the next start will read, so none is accepted until then.
use crate::crc32;
use alloc::vec::Vec;

use evse_core::charger::{
    ChargerConfig, EnergyCounters, Mode, RfidPolicy, SessionLimit, UserSettings, MIN_LIMIT_MA,
};
use evse_core::energy::{self, ClosedSession, Meter, Observation, Saved};
use evse_core::schedule::Schedule;
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings as Solar;
use heapless::{Deque, String};

use crate::codec::{RecordBytes, MAX_RECORD_LEN};
use crate::error::{DecodeError, FieldError};
use crate::formats::{holds_current, RecordFormat, ROLLBACK_SAFE};
use crate::history::{History, HistoryOp, HistoryResult, HistoryStorage, HISTORY_SECTORS};
use crate::record::{
    charger_config, decode_credentials, decode_energy, decode_input_token, decode_installer,
    decode_mqtt, decode_provisioning, decode_rfid, decode_system, decode_user_record,
    decode_vehicle, encode, mqtt_record_len, Credentials, EnergyBoot, EnergyRecord, InputVerifier,
    Installer, MqttMeasurements, MqttSettings, Provisioning, Record, RecordKey, SystemConfig,
    UserRecord, VehicleSettings,
};
use crate::rfid::{Badge, RfidError, RfidJob, RfidSettings};
use crate::secret::Secret;
use crate::validate::{
    check_mqtt_beside, check_vehicle_beside, validate_badge_name, validate_installer,
    validate_new_shedding, validate_schedule, validate_session_limit, validate_solar_update,
    SolarUpdate,
};

/// The longest broker certificate stored, DER (`m6-mqtt-tls` D2).
pub const CERTIFICATE_MAX: usize = 2048;
/// A mode that buys less is written at once, another at once too, but at most once per this period.
pub const NORMAL_WRITE_PERIOD_MS: u64 = 10_000;
/// A change of limits only is written this long after the first unsaved change.
pub const LIMIT_WRITE_DELAY_MS: u64 = 30_000;
/// Failed user writes, unsaved installer decreases and reset steps are retried after this.
pub const RETRY_MS: u64 = 1_000;
/// Consecutive failures of one reset step after which the reset is reported stalled.
pub const RESET_STALLED_FAILURES: u32 = 3;
/// A changed meter is saved this long after the start of the last energy store attempt, or
/// after the first observation of this boot (m2-phases-energy-meter D5, S8).
pub const ENERGY_SAVE_PERIOD_MS: u64 = 300_000;
/// A session-close save starts at least this long after the start of the last attempt to store
/// the values (pre-archive safety review of m2-phases-energy-meter): a flapping pilot would
/// otherwise store every few seconds. A sooner close waits for it, or for the periodic save.
pub const ENERGY_CLOSE_SAVE_MIN_SPACING_MS: u64 = 60_000;

/// Factory reset erase order (design D8), after the user record was stored Off: every
/// prefix leaves the unit fresh, or commissioned and claimed, never commissioned and
/// unclaimed.
///
/// The energy meter goes first (m2-phases-energy-meter D5): it is not configuration, so a cut
/// after it only loses an old total, and no later prefix keeps the old meter. The session history,
/// which is not a record, goes even before it (m4-session-history D5).
///
/// The `provisioning` record goes just before the credentials: a reset unit comes back with
/// the default AP password and stays reachable (m1-firmware-integration D8, owner Q1), and
/// credentials stay last so no prefix leaves it unclaimed while commissioned.
///
/// The MQTT settings (a broker password) go before the access-point password and the
/// credentials (m2-mqtt-client D7), so the claim order is unchanged. The vehicle topics follow them,
/// then the access settings and the badges (m4-rfid D5), then the verifier of the input token.
pub const RESET_ORDER: [RecordKey; 10] = [
    RecordKey::Energy,
    RecordKey::Installer,
    RecordKey::User,
    RecordKey::System,
    RecordKey::Mqtt,
    RecordKey::Vehicle,
    RecordKey::Rfid,
    RecordKey::InputToken,
    RecordKey::Provisioning,
    RecordKey::Credentials,
];

/// [`RESET_ORDER`] when the installer credentials are lost already (m4-physical-recovery D3): the
/// installer record goes last instead. Until then it keeps the unit in "recovery required", so no
/// prefix opens the first claim on a unit that still holds badges or passwords. With the user record
/// gone and this one there, the unit starts in mode Off.
pub const LOST_CREDENTIALS_RESET_ORDER: [RecordKey; RESET_ORDER.len()] = [
    RecordKey::Energy,
    RecordKey::User,
    RecordKey::System,
    RecordKey::Mqtt,
    RecordKey::Vehicle,
    RecordKey::Rfid,
    RecordKey::InputToken,
    RecordKey::Provisioning,
    RecordKey::Credentials,
    RecordKey::Installer,
];

/// The provisioning AP password in force when no valid `provisioning` record is stored
/// (m1-firmware-integration D10, "Known default password"). Public by design.
pub const DEFAULT_AP_PSK: &str = "openevse";
const _: () = assert!(DEFAULT_AP_PSK.len() >= 8 && DEFAULT_AP_PSK.len() <= 63);

fn default_ap_psk() -> Secret<63> {
    // Infallible: the const assert above checks the default fits.
    Secret::from_bytes(DEFAULT_AP_PSK.as_bytes()).unwrap_or_default()
}

/// What the flash writer must do. `Debug` hides the bytes: a system record holds the PSK.
#[derive(Clone)]
#[allow(clippy::large_enum_variant)] // no allocator to box into; one `Op` exists at a time
pub enum Op {
    Write { key: RecordKey, bytes: RecordBytes },
    Erase { key: RecordKey },
}

impl Op {
    pub fn key(&self) -> RecordKey {
        match self {
            Op::Write { key, .. } | Op::Erase { key } => *key,
        }
    }
}

impl core::fmt::Debug for Op {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Op::Write { key, bytes } => f
                .debug_struct("Write")
                .field("key", key)
                .field("len", &bytes.len())
                .finish(),
            Op::Erase { key } => f.debug_struct("Erase").field("key", key).finish(),
        }
    }
}

/// The flash writer's next step.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)] // as `Op`
pub enum Step {
    /// Perform on flash, then call [`ConfigManager::done`].
    Run(Op),
    /// A job ended without a flash operation (dropped by a factory reset, or a record
    /// that failed to encode): deliver it like a `done` result.
    Report(Completion),
    /// Perform on the flash of the session history, then call [`ConfigManager::done_history`].
    History(HistoryOp),
    /// Perform on the sector of the broker certificate, then give the operation back to
    /// [`ConfigManager::done_certificate`].
    Certificate(CertificateOp),
}

/// A certificate to store: what follows the mark in its sector (`nvs-map` `certificate`), and the
/// room to read that back. Both are taken at the staging, so that nothing is allocated after the
/// erase: low memory never costs the former certificate.
#[derive(Debug)]
pub struct StagedCertificate {
    /// The length, `u32` LE, the [`certificate_checksum`] and the DER, padded with `0xFF`.
    pub image: Vec<u8>,
    /// As long as `image`.
    pub read_back: Vec<u8>,
}

impl StagedCertificate {
    /// `None` without memory.
    fn new(der: &[u8]) -> Option<Self> {
        let len = u32::try_from(der.len()).ok()?.to_le_bytes();
        let size = (8 + der.len()).next_multiple_of(4);
        let (mut image, mut read_back) = (Vec::new(), Vec::new());
        image.try_reserve_exact(size).ok()?;
        read_back.try_reserve_exact(size).ok()?;
        image.extend_from_slice(&len);
        image.extend_from_slice(&certificate_checksum(&len, der).to_le_bytes());
        image.extend_from_slice(der);
        image.resize(size, 0xFF);
        read_back.resize(size, 0);
        Some(StagedCertificate { image, read_back })
    }
}

/// The CRC-32 of the length and the certificate, as stored.
pub fn certificate_checksum(len: &[u8; 4], der: &[u8]) -> u32 {
    // `crc32` takes one slice: the CRC of the certificate, then of that with the length.
    let mut head = [0; 8];
    head[..4].copy_from_slice(len);
    head[4..].copy_from_slice(&crc32(der).to_le_bytes());
    crc32(&head)
}

/// One flash call on the sector of the broker certificate (`m6-mqtt-tls` D2). The certificate
/// goes with the operation and comes back with it.
#[derive(Debug)]
pub enum CertificateOp {
    /// `then` is written next; `None` removes.
    Erase { then: Option<StagedCertificate> },
    /// Everything but the mark.
    Write(StagedCertificate),
    /// Read it back.
    Verify(StagedCertificate),
    /// Write the mark.
    Mark,
    /// After a failed call: whether a mark is there, so that what is reported is what the flash
    /// holds. Its verdict is `true` for "there".
    Check,
}

/// Identifies one staged installer job; its completion echoes it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallerTicket(u32);

/// Identifies one staged meter reset or import (m2-phases-energy-meter D7); its completion
/// echoes it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnergyTicket(u32);

/// How a record was found at boot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordStatus {
    Absent,
    Loaded,
    /// Present but unreadable: corrupt, newer version or out of range.
    Unreadable(DecodeError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinStatus {
    /// No credentials and no installer record: the first PIN may be set.
    Unclaimed,
    Claimed,
    /// Credentials unreadable, or missing on a commissioned unit: no claim and no login;
    /// only a physical erase recovers (design D4, D8).
    RecoveryRequired,
}

/// Warnings for clients (spec `config`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Warnings {
    /// "installer configuration unreadable"; cleared when an installer record is stored.
    pub installer_unreadable: bool,
    /// The user record was unreadable, or missing on a commissioned unit: the charger
    /// started Off at 6000 mA. Kept until the next restart.
    pub user_settings_lost: bool,
    /// The system record was unreadable and its voltage is still the default: kept over restarts
    /// and writes of the other parts, cleared when a voltage is stored.
    pub system_unreadable: bool,
    /// "extra_host_names_dropped": the stored extra host names broke the current rule and
    /// were emptied (design D3); kept like the one above, cleared when a list is stored.
    pub extra_host_names_dropped: bool,
    /// "settings not saved": a user write failed and the latest settings are not stored, or a
    /// session limit out of range, which no charger gives, was left out of the record.
    pub settings_not_saved: bool,
    /// "installer configuration not saved": a decrease runs unsaved and is being retried.
    pub installer_not_saved: bool,
    /// A factory reset step failed [`RESET_STALLED_FAILURES`] times in a row; it is still
    /// retried every [`RETRY_MS`].
    pub reset_stalled: bool,
    /// "ap_password_default": the AP was started with [`DEFAULT_AP_PSK`] (no valid
    /// `provisioning` record at boot). Derived from the boot state, never stored.
    pub ap_password_default: bool,
    /// "energy_meter_unreadable": the saved meter was unreadable at boot and started from 0;
    /// cleared when a meter store succeeds (m2-phases-energy-meter D4). Before the image mark
    /// that store waits, so the warning lasts until the mark.
    pub energy_meter_unreadable: bool,
    /// "mqtt_config_unreadable": the MQTT record was unreadable at boot, so MQTT is disabled;
    /// cleared when an MQTT record is stored (m2-mqtt-client D7).
    pub mqtt_config_unreadable: bool,
}

/// How a [`Step::Run`] ended, as `RecordMap::perform` of `nvs-map` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpResult {
    /// Stored; the record of before is intact otherwise (m1-config D5).
    pub ok: bool,
    /// The storage turned read-only during this operation. With `ok`, what the next start reads is not
    /// sure: the map also reports a write that it could not read back as stored.
    pub turned_read_only: bool,
}

impl OpResult {
    /// An operation that left the storage as writable, or as read-only, as before.
    pub const fn unlatched(ok: bool) -> OpResult {
        OpResult {
            ok,
            turned_read_only: false,
        }
    }
}

/// Result of a job, for the applier and the API. Installer verdicts carry the ticket of
/// the job (`None`: the retry of an unsaved decrease, never a request's result).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    UserStored,
    /// Retried after [`RETRY_MS`] with the latest settings.
    UserFailed,
    /// Apply `max_ma` and `phases` now. Commissioning: then `SetPermanentLimit { limit_ma:
    /// max_ma }` in the same core message (design D4).
    InstallerStored {
        ticket: Option<InstallerTicket>,
        max_ma: u32,
        phases: u8,
        commissioning: bool,
    },
    /// A decrease (below the accepted value) whose write failed: apply it now anyway; the
    /// accepted value is retried every [`RETRY_MS`] (design D6 exception). `phases` is the
    /// stored phase count, never the one of the failed write: a phase count is always
    /// persisted before it applies (m2-phases-energy-meter D9).
    InstallerUnsaved {
        ticket: Option<InstallerTicket>,
        max_ma: u32,
        phases: u8,
    },
    /// Not stored: nothing applies; report a storage error.
    InstallerRefused {
        ticket: InstallerTicket,
        max_ma: u32,
    },
    /// The shedding settings are stored: hand [`ConfigManager::shedding`] to core 1
    /// (m2-load-shedding D8). An unsaved installer decrease was stored with them.
    SheddingStored,
    /// Not stored, or dropped by a factory reset: nothing applies; report a storage error.
    SheddingRefused,
    /// The solar settings are stored, with the refresh delay shared with load shedding: hand both
    /// [`ConfigManager::solar`] and [`ConfigManager::shedding`] to core 1 (m2-solar-divert D5, D7).
    /// An unsaved installer decrease was stored with them.
    SolarStored,
    /// Not stored, or dropped by a factory reset: nothing applies; report a storage error.
    SolarRefused,
    /// Applies at the next restart.
    SystemStored,
    SystemRefused,
    CredentialsStored,
    CredentialsRefused,
    ProvisioningStored,
    ProvisioningRefused,
    /// The MQTT settings are stored: apply them (bump `mqtt_rev`, clear the cells, signal the
    /// task; m2-mqtt-client D3, D7).
    MqttStored,
    /// Not stored, or dropped by a factory reset: nothing applies; report a storage error.
    MqttRefused,
    /// The vehicle topics are stored: apply [`ConfigManager::vehicle`].
    VehicleStored,
    /// Not stored, or dropped by a factory reset: nothing applies; report a storage error.
    VehicleRefused,
    /// The broker certificate is stored or removed: act as on [`Completion::MqttStored`].
    CertificateStored,
    /// Not stored, or dropped by a factory reset: report a storage error. The former certificate
    /// may be erased, so act on the MQTT session as on [`Completion::CertificateStored`].
    CertificateRefused,
    /// The access settings or a badge change are stored: apply [`ConfigManager::rfid`] and
    /// [`ConfigManager::rfid_policy`].
    RfidStored,
    /// Not stored, or dropped by a factory reset: nothing applies; report a storage error.
    RfidRefused,
    /// The new verifier of the input token is stored and in force, or its revocation is stored.
    InputTokenStored,
    /// Not stored for sure, or dropped by a factory reset: report a storage error, never the token.
    InputTokenRefused,
    /// The staged meter reset or import is stored and applied (m2-phases-energy-meter D7).
    EnergyStored {
        ticket: EnergyTicket,
    },
    /// The staged meter reset or import was not stored (a failed store, or dropped by a
    /// factory reset): the meter is unchanged; report a storage error.
    EnergyRefused {
        ticket: EnergyTicket,
    },
    Erased(RecordKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    Invalid(FieldError),
    /// Credentials cannot be set while recovery is required.
    RecoveryRequired,
    /// Installer changes need a claimed unit (defence in depth: the API already requires
    /// an installer session).
    NotClaimed,
    /// A job for this record is queued or in flight; wait for its completion. For
    /// credentials on an unclaimed unit: a first claim is pending. The MQTT settings, the
    /// vehicle topics and the broker certificate share one job.
    Busy,
    /// No place in flash for the broker certificate.
    NoStorage,
    /// No memory to hold the broker certificate until it is stored.
    NoMemory,
    /// A factory reset is running.
    Resetting,
    /// This change waits for the image mark: shedding, solar and MQTT settings, vehicle topics, input
    /// token, and the limits over an installer record that was unreadable at boot (evolve-nvs-config D4).
    /// Nothing was queued; the API answers 409 `image_not_confirmed`.
    ImageNotConfirmed,
    /// Shedding or solar settings while no installer maximum is accepted, or while the installer
    /// record is unreadable (m2-load-shedding D8): 409 `limits_not_set`. Nothing was queued.
    LimitsNotSet,
    /// Solar settings with the option off in mode Solar (m2-solar-divert D7): 409
    /// `solar_mode_active`. Nothing was queued.
    SolarModeActive,
    /// The MQTT connection texts and measurement topics are each valid but do not fit in the
    /// record together: `over_bytes` must go (m2-solar-divert D8). Nothing was queued; the API
    /// answers 422 `texts_too_long`.
    TextsTooLong {
        over_bytes: u16,
    },
}

/// Why a schedule was refused (m2-schedule-boost D8). Nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleError {
    Invalid(FieldError),
    /// Turned off while the mode is Scheduled: 409 `schedule_mode_active`.
    ScheduledModeActive,
    /// A factory reset is running.
    Resetting,
}

/// Why a meter reset or import was not staged (m2-phases-energy-meter D7). Nothing was queued
/// and the meter is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnergyStageError {
    /// A factory reset is running.
    Resetting,
    /// Energy writes wait for the image mark (D4): 409 `image_not_confirmed`.
    ImageNotConfirmed,
    /// A reset or import is already queued or in flight: 503 `busy`.
    Busy,
    /// An import was already done since the last reset.
    NotImportable,
    /// The `$GU` value differs from the one the installer confirmed: 409
    /// `controller_total_changed`.
    ControllerTotalChanged,
    /// The meter has not yet observed a status reading taken after the `$GU` answer. Call
    /// again after the next [`ConfigManager::observe_energy`], within the request's bound
    /// (5000 ms); past it, answer as [`EnergyStageError::SessionChanging`].
    AwaitingReading,
    /// A session is opening or closing, or the vehicle presence disagrees with it: 409
    /// `session_changing`.
    SessionChanging,
}

#[derive(Clone, Copy, Debug)]
struct InstallerJob {
    /// `None` for the retry of an unsaved decrease.
    ticket: Option<InstallerTicket>,
    max_ma: u32,
    /// 1 or 3; a retry carries the stored phase count.
    phases: u8,
    not_before_ms: u64,
    /// Commissioning, first half done: the user record is stored.
    user_written: bool,
}

/// A store of the settings that the installer record holds beside the limits.
#[derive(Clone, Copy, Debug)]
enum SettingsJob {
    Shedding(Shedding),
    Solar(SolarUpdate),
}

impl SettingsJob {
    /// `value` with the settings of this job; everything else is kept.
    fn apply(self, value: Installer) -> Installer {
        match self {
            SettingsJob::Shedding(settings) => value.with_shedding(settings),
            SettingsJob::Solar(update) => {
                value.with_solar(update.settings).with_shedding(Shedding {
                    refresh_delay_s: update.refresh_delay_s,
                    ..value.shedding()
                })
            }
        }
    }

    fn stored(self) -> Completion {
        match self {
            SettingsJob::Shedding(_) => Completion::SheddingStored,
            SettingsJob::Solar(_) => Completion::SolarStored,
        }
    }

    fn refused(self) -> Completion {
        match self {
            SettingsJob::Shedding(_) => Completion::SheddingRefused,
            SettingsJob::Solar(_) => Completion::SolarRefused,
        }
    }
}

/// A store of the MQTT settings or of the vehicle topics.
// No allocator in this crate, as for `InFlight`.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
enum MqttJob {
    Mqtt(MqttSettings),
    Vehicle(VehicleSettings),
}

impl MqttJob {
    fn key(&self) -> RecordKey {
        match self {
            MqttJob::Mqtt(_) => RecordKey::Mqtt,
            MqttJob::Vehicle(_) => RecordKey::Vehicle,
        }
    }

    fn record(&self) -> Record {
        match self {
            MqttJob::Mqtt(settings) => Record::Mqtt(settings.clone()),
            MqttJob::Vehicle(settings) => Record::Vehicle(settings.clone()),
        }
    }

    fn refused(&self) -> Completion {
        match self {
            MqttJob::Mqtt(_) => Completion::MqttRefused,
            MqttJob::Vehicle(_) => Completion::VehicleRefused,
        }
    }
}

#[derive(Clone, Debug)]
enum InputTokenJob {
    Issue(InputVerifier),
    Revoke,
}

/// The input token (module doc).
#[derive(Clone, Debug)]
struct InputToken {
    /// What a report is checked against; `None` accepts none.
    verifier: Option<InputVerifier>,
    /// A verifier is stored, or may be. Without `verifier`: the next start may accept a token.
    configured: bool,
    /// The flash may hold something of this record, readable or not. A revocation writes only then.
    on_flash: bool,
    job: Option<InputTokenJob>,
}

impl InputToken {
    fn boot(stored: Option<Result<InputVerifier, DecodeError>>) -> InputToken {
        let on_flash = stored.is_some();
        let verifier = stored.and_then(Result::ok);
        InputToken {
            configured: verifier.is_some(),
            verifier,
            on_flash,
            job: None,
        }
    }

    /// The store of `job` ended: whether it is in force.
    fn stored(&mut self, job: InputTokenJob, ok: bool, turned_read_only: bool) -> bool {
        // Also after a failure: part of it may be there.
        self.on_flash |= matches!(job, InputTokenJob::Issue(_));
        if turned_read_only {
            self.verifier = None;
            self.configured |= matches!(job, InputTokenJob::Issue(_));
            return false;
        }
        if ok {
            self.verifier = match job {
                InputTokenJob::Issue(verifier) => Some(verifier),
                InputTokenJob::Revoke => None,
            };
            self.configured = self.verifier.is_some();
            self.on_flash = self.configured;
        }
        ok
    }
}

// No allocator in this crate: boxing the system record is not available.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
enum InFlight {
    /// The user record held by [`UserWriter::in_flight`].
    User {
        /// Set when this write is the first half of a commissioning.
        commissioning: Option<InstallerTicket>,
        /// Write start, when it changes the mode to one that charges (rate limit).
        normal_at_ms: Option<u64>,
    },
    Installer {
        job: InstallerJob,
        commissioning: bool,
    },
    /// The installer record `value`: the settings of `job` and the limits in force.
    Settings {
        job: SettingsJob,
        value: Installer,
    },
    System(SystemConfig),
    Credentials(Credentials),
    Provisioning(Provisioning),
    Mqtt(MqttJob),
    /// The job, not the list, which changes only when its store is done.
    Rfid(RfidJob),
    InputToken(InputTokenJob),
    ResetOff,
    Erase(RecordKey),
    /// A meter store: the values (`ticket: None`) or a staged reset or import.
    Energy {
        record: Saved,
        ticket: Option<EnergyTicket>,
        started_ms: u64,
        /// The sessions listed when `record` was built.
        listed: u32,
    },
    /// The row of this number, as [`History`] counts them.
    HistoryRow(u32),
    HistoryErase,
    /// An operation of the certificate job.
    Certificate,
    /// The erase of the certificate in a factory reset.
    CertificateErase,
}

impl InFlight {
    /// `None` for the session history, which is not a record.
    fn key(&self) -> Option<RecordKey> {
        Some(match self {
            InFlight::User { .. } | InFlight::ResetOff => RecordKey::User,
            InFlight::Installer { .. } | InFlight::Settings { .. } => RecordKey::Installer,
            InFlight::System(_) => RecordKey::System,
            InFlight::Credentials(_) => RecordKey::Credentials,
            InFlight::Provisioning(_) => RecordKey::Provisioning,
            InFlight::Mqtt(job) => job.key(),
            InFlight::Rfid(_) => RecordKey::Rfid,
            InFlight::InputToken(_) => RecordKey::InputToken,
            InFlight::Energy { .. } => RecordKey::Energy,
            InFlight::Erase(k) => *k,
            InFlight::HistoryRow(_)
            | InFlight::HistoryErase
            | InFlight::Certificate
            | InFlight::CertificateErase => return None,
        })
    }
}

/// Value-based user persistence (design D6, review item 3): the reference is a value, so
/// a dropped event or a restarted `settings_rev` cannot hide a change.
#[derive(Debug)]
struct UserWriter {
    /// The settings and the session limit at boot, for the charger.
    boot: UserSettings,
    boot_limit: Option<SessionLimit>,
    boot_start: bool,
    /// The settings last observed; `None` before the first observation.
    observed: Option<UserSettings>,
    /// The session limit last observed; the one of the boot before any.
    limit: Option<SessionLimit>,
    /// The start last observed; the one of the boot before any.
    start_given: bool,
    /// The schedule in force, always valid: the one at boot, then the last one accepted.
    schedule: Schedule,
    /// Last value known complete in flash (on a fresh unit: the boot settings, which an
    /// absent record gives again); `None` when absent or unreadable. The fail-safe values while
    /// `newer_kept`, so that they are not written.
    stored: Option<UserRecord>,
    /// The flash holds a record of a newer format, left as it is (module doc).
    newer_kept: bool,
    in_flight: Option<UserRecord>,
    /// The installer maximum is below 6000 mA (absent or unreadable): the charger's clamp
    /// is not the user's choice, so only mode changes are stored, with the stored limits.
    hold_limits: bool,
    /// When the candidate started to differ from the reference.
    dirty_since_ms: Option<u64>,
    /// Start of the last successful write that changed the mode to one that charges.
    last_normal_ms: Option<u64>,
    /// After a failure: the next attempt.
    retry_at_ms: Option<u64>,
    failed: bool,
    /// Until then a restart that waits makes any pending write due (m4-restart-saves-settings D1).
    restart_until_ms: Option<u64>,
}

/// What a user write would store now: a [`UserRecord`] that borrows its schedule, because it is
/// built several times per turn.
#[derive(Clone, Copy)]
struct Candidate<'a> {
    settings: UserSettings,
    limit: Option<SessionLimit>,
    schedule: &'a Schedule,
    start_given: bool,
}

impl Candidate<'_> {
    fn is(&self, r: &UserRecord) -> bool {
        // Every field is named: one that is forgotten would never be stored.
        let UserRecord {
            settings,
            limit,
            schedule,
            start_given,
        } = r;
        self.settings == *settings
            && self.limit == *limit
            && self.schedule == schedule
            && self.start_given == *start_given
    }

    fn record(&self) -> UserRecord {
        UserRecord {
            settings: self.settings,
            limit: self.limit,
            schedule: *self.schedule,
            start_given: self.start_given,
        }
    }
}

/// Orders the modes by what they may buy from the grid: Normal, Scheduled, Solar, Off
/// (m2-schedule-boost D8).
fn buys(mode: Mode) -> u8 {
    match mode {
        Mode::Off => 0,
        Mode::Solar => 1,
        Mode::Scheduled => 2,
        Mode::Normal => 3,
    }
}

impl UserWriter {
    fn reference(&self) -> Option<&UserRecord> {
        self.in_flight.as_ref().or(self.stored.as_ref())
    }

    /// `settings` with the session limit and the schedule, as they can be written. A limit that the
    /// record could not hold (a charger gives none) is left out: it must never keep an Off from being
    /// written. For the optional entries of this record, `encode` does it.
    ///
    /// The mode and the schedule are judged together only here, where they are written: core 1
    /// accepts a mode and core 0 a schedule, each by a value of the other a little old. Mode
    /// Scheduled without a schedule that is on beside it is written as Off (m2-schedule-boost D8).
    fn as_written(&self, mut settings: UserSettings) -> Candidate<'_> {
        if settings.mode == Mode::Scheduled && !self.schedule.enabled {
            settings.mode = Mode::Off;
        }
        Candidate {
            settings,
            limit: self.limit.filter(|l| validate_session_limit(l).is_ok()),
            schedule: &self.schedule,
            start_given: self.start_given,
        }
    }

    /// What would be written now: the observed settings, or with `hold_limits` the
    /// reference limits with the observed mode, the session limit and the schedule.
    fn candidate(&self) -> Option<Candidate<'_>> {
        let observed = self.observed?;
        let settings = match (self.hold_limits, self.reference()) {
            (true, Some(r)) => UserSettings {
                mode: observed.mode,
                ..r.settings
            },
            _ => observed,
        };
        Some(self.as_written(settings))
    }

    /// From now on a record of a newer format is replaced like any unreadable one.
    fn release_newer(&mut self) {
        if core::mem::take(&mut self.newer_kept) {
            self.stored = None;
        }
    }

    /// The candidate, if it differs from the reference.
    fn pending(&self) -> Option<Candidate<'_>> {
        self.candidate()
            .filter(|c| !self.reference().is_some_and(|r| c.is(r)))
    }

    /// The session limit in force is one that [`UserWriter::as_written`] leaves out: a restart would
    /// lose it, although nothing is pending.
    fn limit_left_out(&self) -> bool {
        self.limit
            .is_some_and(|l| validate_session_limit(&l).is_err())
    }

    fn mode_changed(&self, mode: Mode) -> bool {
        self.reference().is_none_or(|r| r.settings.mode != mode)
    }

    /// `limit` is a session limit that becomes reached. It is stored at once and a restart waits
    /// for it: an update waits for the end of the charge, which this limit may be, and a restart
    /// without it would charge again.
    fn reaches_limit(&self, limit: Option<SessionLimit>) -> bool {
        let reached = |l: Option<SessionLimit>| l.is_some_and(|l| l.reached);
        reached(limit) && !self.reference().is_some_and(|r| reached(r.limit))
    }

    /// `start` differs from the stored one. It is written at once and a restart waits for it: the
    /// charge goes on by it, and after a restart without it the car would wait (m5-manual-start D7).
    fn changes_start(&self, start: bool) -> bool {
        self.reference().map_or(start, |r| r.start_given != start)
    }

    /// A change of mode that never waits: until it is stored, a restart would bring back a mode
    /// that may buy more than the user now wants. Off always, any other mode over a stored one
    /// that buys more.
    fn mode_urgent(&self, mode: Mode) -> bool {
        match self.reference() {
            Some(r) => buys(mode) < buys(r.settings.mode),
            None => mode == Mode::Off,
        }
    }

    /// A mode that buys less, a limit that becomes reached or a change of the start: at once. Any
    /// other change of mode: at once, at most once per 10000 ms after the last write of a mode that
    /// charges. The rest, the session limit and the schedule included: 30000 ms after the first
    /// unsaved change. After a failure: [`RETRY_MS`] after it, but never before the floor of a change of mode. A restart
    /// that waits ([`ConfigManager::restart_allows_user_write`]) lifts the delay and the floor.
    fn due_ms(&self) -> Option<u64> {
        let value = self.pending()?;
        let since = self.dirty_since_ms.unwrap_or(0);
        if self.restart_until_ms.is_some() {
            return Some(self.retry_at_ms.unwrap_or(since));
        }
        let mode = value.settings.mode;
        let mode_changed = self.mode_changed(mode);
        // Neither the delay nor the floor of a change of mode holds these.
        let at_once = self.reaches_limit(value.limit) || self.changes_start(value.start_given);
        let base = if mode_changed || at_once {
            since
        } else {
            since.saturating_add(LIMIT_WRITE_DELAY_MS)
        };
        let floor = match self.last_normal_ms {
            Some(t) if mode_changed && !at_once && !self.mode_urgent(mode) => {
                t.saturating_add(NORMAL_WRITE_PERIOD_MS)
            }
            _ => 0,
        };
        Some(self.retry_at_ms.unwrap_or(base).max(floor))
    }

    /// Back at the reference: nothing is unsaved, so no failure or retry remains (S3).
    fn refresh_dirty(&mut self, now_ms: u64) {
        if self.pending().is_none() {
            self.dirty_since_ms = None;
            self.retry_at_ms = None;
            // While a write is in flight the candidate equals it: only its success clears.
            self.failed &= self.in_flight.is_some();
        } else if self.dirty_since_ms.is_none() {
            self.dirty_since_ms = Some(now_ms);
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct InstallerState {
    /// A record is present in flash, readable or not: the unit is commissioned.
    present: bool,
    /// The value accepted and running (design D6): stored, or an unsaved decrease; 0 when
    /// the record is absent or unreadable. The next write is a commissioning while it is 0.
    accepted_ma: u32,
    saved: bool,
    /// The stored phase count (D9): 1 when the record is absent or unreadable. Never part of
    /// an unsaved decrease.
    phases: u8,
    /// The shedding settings in force (m2-load-shedding D8): the stored ones, disabled without
    /// them, [`Shedding::UNREADABLE`] when the record is unreadable. Never unsaved.
    shedding: Shedding,
    /// The solar settings in force (m2-solar-divert D7): the stored ones, or the defaults (option
    /// off) without them or when the record is unreadable. Never unsaved.
    solar: Solar,
    job: Option<InstallerJob>,
    /// The staged shedding or solar settings. Never queued with a `job` that carries a ticket.
    settings_job: Option<SettingsJob>,
    next_ticket: u32,
}

/// The meter and its one pending job (m2-phases-energy-meter D5, D7). The periodic job is
/// implicit: the meter is dirty and due. A staged reset or import is never replaced by it:
/// while one is staged the meter has no save record, and the periodic save waits behind it.
#[derive(Clone, Debug)]
struct EnergyWriter {
    meter: Meter,
    /// The boot record was unreadable: `energy_meter_unreadable` until a store succeeds.
    unreadable: bool,
    /// The staged reset or import, queued or in flight; the meter holds its record.
    job: Option<EnergyTicket>,
    /// The sessions listed when it was staged.
    job_listed: u32,
    next_ticket: u32,
    /// A restart flushes: the next save of the values is due at once. Cleared when such a save
    /// starts, never by a staged job.
    due_now: bool,
    /// A session closed: the next save of the values is due
    /// [`ENERGY_CLOSE_SAVE_MIN_SPACING_MS`] after `last_save_ms` (at once if none). Cleared
    /// when a save of the values starts, never by a staged job, so a close behind a queued
    /// reset is saved right after it when the spacing allows.
    close_due: bool,
    /// Start of the last attempt to store the values (not a reset or import); before any, the
    /// first observation of this boot. The periodic save is due [`ENERGY_SAVE_PERIOD_MS`]
    /// after it.
    period_from_ms: Option<u64>,
    /// Start of the last attempt to store the values this boot (not a reset or import).
    last_save_ms: Option<u64>,
    /// Start of the last store attempt that ended.
    last_ended_started_ms: Option<u64>,
    /// A restart flush asked at this time is not served yet: no attempt that started at or
    /// after it has ended. `due_now` is kept until one has.
    flush_from_ms: Option<u64>,
}

impl EnergyWriter {
    fn boot(boot: EnergyBoot) -> EnergyWriter {
        EnergyWriter {
            meter: Meter::restore(saved_of(boot.record)),
            unreadable: boot.unreadable,
            job: None,
            job_listed: 0,
            next_ticket: 0,
            due_now: false,
            close_due: false,
            period_from_ms: None,
            last_save_ms: None,
            last_ended_started_ms: None,
            flush_from_ms: None,
        }
    }

    /// When a save of the values is due; `None` when the meter has nothing to save (or a
    /// reset or import is staged: it goes first).
    fn save_due_ms(&self) -> Option<u64> {
        if !self.meter.dirty() {
            return None;
        }
        if self.due_now {
            return Some(0);
        }
        let close = self.close_due.then(|| {
            self.last_save_ms
                .map_or(0, |t| t.saturating_add(ENERGY_CLOSE_SAVE_MIN_SPACING_MS))
        });
        let periodic = self
            .period_from_ms
            .map(|t| t.saturating_add(ENERGY_SAVE_PERIOD_MS));
        close.into_iter().chain(periodic).min()
    }

    /// The meter just staged a reset or import, with `listed` sessions listed: it becomes the job,
    /// under a new ticket.
    fn job_staged(&mut self, listed: u32) -> EnergyTicket {
        let ticket = EnergyTicket(self.next_ticket);
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.job = Some(ticket);
        self.job_listed = listed;
        ticket
    }
}

fn saved_of(r: EnergyRecord) -> Saved {
    Saved {
        total_mwh: r.total_mwh,
        session_mwh: r.session_mwh,
        session_time_s: r.session_time_s,
        session_open: r.session_open,
        importable: r.importable,
        session_started_at_s: r.session_started_at_s,
    }
}

fn record_of(s: Saved) -> EnergyRecord {
    EnergyRecord {
        total_mwh: s.total_mwh,
        session_mwh: s.session_mwh,
        session_time_s: s.session_time_s,
        session_open: s.session_open,
        importable: s.importable,
        session_started_at_s: s.session_started_at_s,
    }
}

#[derive(Clone, Copy, Debug)]
struct Reset {
    /// The user record to store first (mode Off); `None` once stored.
    off: Option<UserSettings>,
    /// The sector of the session history to erase next; [`HISTORY_SECTORS`] once done.
    sector: u8,
    /// The broker certificate is still to erase.
    certificate: bool,
    order: &'static [RecordKey; RESET_ORDER.len()],
    /// Index into `order` of the next erase.
    next: usize,
    not_before_ms: u64,
    /// Consecutive failures of the current step.
    failures: u32,
}

impl Reset {
    fn finished(&self) -> bool {
        self.off.is_none() && !self.certificate && self.next >= self.order.len()
    }

    fn step_done(&mut self, now_ms: u64, ok: bool) {
        if ok {
            self.failures = 0;
            self.not_before_ms = now_ms;
        } else {
            self.failures = self.failures.saturating_add(1);
            self.not_before_ms = now_ms.saturating_add(RETRY_MS);
        }
    }

    /// The history never blocks a reset: a sector that fails as often as a stalled step is given up
    /// in the same call, so the reset never reads as stalled for it (m4-session-history D5).
    fn sector_done(&mut self, now_ms: u64, ok: bool) {
        if self.given_up(now_ms, ok) {
            self.sector = self.sector.saturating_add(1);
        }
    }

    /// As [`Reset::sector_done`], for the broker certificate (`m6-mqtt-tls`).
    fn certificate_done(&mut self, now_ms: u64, ok: bool) {
        if self.given_up(now_ms, ok) {
            self.certificate = false;
        }
    }

    /// Whether the reset goes past this step: done, or failed too often.
    fn given_up(&mut self, now_ms: u64, ok: bool) -> bool {
        self.step_done(now_ms, ok);
        let past = ok || self.failures >= RESET_STALLED_FAILURES;
        if past {
            self.step_done(now_ms, true);
        }
        past
    }
}

/// See the module documentation. `Debug` shows no secret (`SystemConfig` and `Credentials`
/// redact theirs).
#[derive(Debug)]
pub struct ConfigManager {
    statuses: [RecordStatus; 10],
    /// The saved meter at boot (D4).
    energy_boot: EnergyBoot,
    energy: EnergyWriter,
    history: History,
    installer: InstallerState,
    user: UserWriter,
    system: SystemConfig,
    credentials: Option<Credentials>,
    /// The provisioning AP password; erased by a factory reset (before the credentials).
    provisioning: Option<Provisioning>,
    /// The AP password in force since `load`: the stored one, else the default. Fixed at boot, so
    /// the AP and the `ap_password_default` warning (derived from it) cannot disagree.
    ap_psk_at_boot: Secret<63>,
    /// The MQTT settings in force: the stored ones, or the defaults (disabled).
    mqtt: MqttSettings,
    /// The vehicle topics in force: the stored ones, or none.
    vehicle: VehicleSettings,
    /// The access settings and the badges in force. With an unreadable record: a badge required
    /// and none stored, so nothing opens.
    rfid: RfidSettings,
    /// The stored record is unreadable: kept until both options are stored off.
    rfid_damaged: bool,
    /// Moved with each stored change of `required`, and of `remote_start`.
    rfid_required_rev: u32,
    rfid_remote_start_rev: u32,
    /// Places emptied since [`ConfigManager::take_rfid_revoked`], one bit each.
    rfid_revoked: u16,
    input_token: InputToken,
    pin: PinStatus,
    warnings: Warnings,
    system_job: Option<SystemConfig>,
    credentials_job: Option<Credentials>,
    provisioning_job: Option<Provisioning>,
    mqtt_job: Option<MqttJob>,
    /// Whether a broker certificate is stored, a damaged one included; `None` without a place
    /// for it.
    certificate: Option<bool>,
    /// The next operation of the certificate job.
    certificate_job: Option<CertificateOp>,
    rfid_job: Option<RfidJob>,
    in_flight: Option<InFlight>,
    reset: Option<Reset>,
    /// Completions of jobs dropped by a factory reset: at most one per record kind with jobs
    /// (installer, system, credentials, provisioning, energy, MQTT or vehicle, RFID, input token;
    /// m2-phases-energy-meter A13).
    reports: Deque<Completion, 8>,
    /// The running image is marked valid, or cannot be rolled back. Never undone.
    confirmed: bool,
    /// What may be written before that: [`ROLLBACK_SAFE`], but in tests.
    rollback_safe: &'static [RecordFormat],
}

fn status_index(key: RecordKey) -> usize {
    match key {
        RecordKey::User => 0,
        RecordKey::Installer => 1,
        RecordKey::System => 2,
        RecordKey::Credentials => 3,
        RecordKey::Provisioning => 4,
        RecordKey::Energy => 5,
        RecordKey::Mqtt => 6,
        RecordKey::Vehicle => 7,
        RecordKey::Rfid => 8,
        RecordKey::InputToken => 9,
    }
}

fn status_of<T>(r: &Option<Result<T, DecodeError>>) -> RecordStatus {
    match r {
        None => RecordStatus::Absent,
        Some(Ok(_)) => RecordStatus::Loaded,
        Some(Err(e)) => RecordStatus::Unreadable(*e),
    }
}

fn fail_safe_user(mode: Mode) -> UserSettings {
    UserSettings {
        mode,
        permanent_ma: MIN_LIMIT_MA,
        temporary: None,
    }
}

fn write(record: &Record) -> Option<Op> {
    let bytes = encode(record).ok()?;
    Some(Op::Write {
        key: record.key(),
        bytes,
    })
}

impl ConfigManager {
    /// Boot from the stored records (design D4). "Present" means the key is listed,
    /// readable or not; a key listed twice: the last entry wins. `device_id` is the last
    /// 3 MAC bytes, for the fail-safe hostname.
    pub fn load(stored: &[(RecordKey, &[u8])], device_id: [u8; 3]) -> ConfigManager {
        let find = |key: RecordKey| stored.iter().rev().find(|(k, _)| *k == key).map(|e| e.1);
        let user = find(RecordKey::User).map(decode_user_record);
        let installer = find(RecordKey::Installer).map(decode_installer);
        let system = find(RecordKey::System).map(decode_system);
        let credentials = find(RecordKey::Credentials).map(decode_credentials);
        // Unreadable reads as absent; the status tells the firmware to log a warning.
        let provisioning = find(RecordKey::Provisioning).map(decode_provisioning);
        let energy = find(RecordKey::Energy).map(decode_energy);
        let mqtt = find(RecordKey::Mqtt).map(decode_mqtt);
        // Unreadable reads as no topic; the status tells the firmware to log it.
        let vehicle = find(RecordKey::Vehicle).map(decode_vehicle);
        // Unreadable blocks access; no older list is used.
        let rfid = find(RecordKey::Rfid).map(decode_rfid);
        // Unreadable reads as no token; the status tells the firmware to log it.
        let input_token = find(RecordKey::InputToken).map(decode_input_token);
        let statuses = [
            status_of(&user),
            status_of(&installer),
            status_of(&system),
            status_of(&credentials),
            status_of(&provisioning),
            status_of(&energy),
            status_of(&mqtt),
            status_of(&vehicle),
            status_of(&rfid),
            status_of(&input_token),
        ];
        let system = match system {
            Some(Ok(s)) => s,
            absent_or_unreadable => SystemConfig {
                voltage_lost: absent_or_unreadable.is_some(),
                ..SystemConfig::fail_safe(device_id)
            },
        };
        let present = installer.is_some();
        let (accepted_ma, phases, shedding, solar) = match &installer {
            Some(Ok(i)) => (i.max_current_ma(), i.phases(), i.shedding(), i.solar()),
            // Unreadable: the shedding settings are lost, which is never the same as disabled. A
            // lost solar option is off: mode Solar then permits no current.
            Some(Err(_)) => (0, 1, Shedding::UNREADABLE, Solar::DEFAULT),
            None => (0, 1, Shedding::DISABLED, Solar::DEFAULT),
        };
        let newer_kept = matches!(user, Some(Err(DecodeError::NewerVersion(_))));
        let (stored_user, user_lost) = match (user, present) {
            (Some(Ok(u)), _) => (Some(u), false),
            // Fresh: Normal; the limit follows the installer maximum (0, so 6000 mA). An
            // absent record gives these settings again, so there is nothing to write.
            (None, false) => (Some(fail_safe_user(Mode::Normal).into()), false),
            // Absent and unreadable are indistinguishable after a fault: Off.
            _ => (None, true),
        };
        let (boot, boot_limit, schedule, boot_start) = match &stored_user {
            Some(UserRecord {
                settings,
                limit,
                schedule,
                start_given,
            }) => (*settings, *limit, *schedule, *start_given),
            None => (fail_safe_user(Mode::Off), None, Schedule::default(), false),
        };
        let pin = match (&credentials, present) {
            (Some(Ok(_)), _) => PinStatus::Claimed,
            (None, false) => PinStatus::Unclaimed,
            _ => PinStatus::RecoveryRequired,
        };
        let warnings = Warnings {
            installer_unreadable: matches!(installer, Some(Err(_))),
            user_settings_lost: user_lost,
            system_unreadable: system.voltage_lost,
            extra_host_names_dropped: system.extra_host_names_dropped,
            mqtt_config_unreadable: matches!(mqtt, Some(Err(_))),
            ..Warnings::default()
        };
        let energy_boot = EnergyBoot::from_decoded(energy);
        ConfigManager {
            statuses,
            energy_boot,
            energy: EnergyWriter::boot(energy_boot),
            history: History::new(),
            installer: InstallerState {
                present,
                accepted_ma,
                saved: true,
                phases,
                shedding,
                solar,
                job: None,
                settings_job: None,
                next_ticket: 0,
            },
            user: UserWriter {
                boot,
                boot_limit,
                boot_start,
                observed: None,
                limit: boot_limit,
                start_given: boot_start,
                schedule,
                stored: if newer_kept {
                    Some(boot.into())
                } else {
                    stored_user
                },
                newer_kept,
                in_flight: None,
                hold_limits: accepted_ma < MIN_LIMIT_MA,
                dirty_since_ms: None,
                last_normal_ms: None,
                retry_at_ms: None,
                failed: false,
                restart_until_ms: None,
            },
            system,
            credentials: credentials.and_then(Result::ok),
            ap_psk_at_boot: match &provisioning {
                Some(Ok(p)) => p.ap_psk.clone(),
                _ => default_ap_psk(),
            },
            provisioning: provisioning.and_then(Result::ok),
            mqtt: match mqtt {
                Some(Ok(m)) => m,
                _ => MqttSettings::fail_safe(device_id),
            },
            vehicle: vehicle.and_then(Result::ok).unwrap_or_default(),
            rfid_damaged: matches!(rfid, Some(Err(_))),
            rfid: match rfid {
                Some(Ok(r)) => r,
                Some(Err(_)) => RfidSettings {
                    required: true,
                    ..RfidSettings::default()
                },
                None => RfidSettings::default(),
            },
            rfid_required_rev: 0,
            rfid_remote_start_rev: 0,
            rfid_revoked: 0,
            input_token: InputToken::boot(input_token),
            pin,
            warnings,
            system_job: None,
            credentials_job: None,
            provisioning_job: None,
            mqtt_job: None,
            certificate: None,
            certificate_job: None,
            rfid_job: None,
            in_flight: None,
            reset: None,
            reports: Deque::new(),
            confirmed: false,
            rollback_safe: ROLLBACK_SAFE,
        }
    }

    /// Boot, right after [`ConfigManager::load`]: what the flash of the session history allows, and
    /// its rows, from the oldest to the newest. Apart from `load`, which would hold the list on the
    /// stack a second time. Without it the list lives in RAM only.
    pub fn restore_history(
        &mut self,
        storage: HistoryStorage,
        rows: impl IntoIterator<Item = ClosedSession>,
    ) {
        self.history.storage = storage;
        for row in rows {
            self.history.restore(row);
        }
    }

    /// Boot, right after [`ConfigManager::load`]: whether the sector of the broker certificate
    /// holds one; `None` without a sector for it.
    pub fn restore_certificate(&mut self, stored: Option<bool>) {
        self.certificate = stored;
    }

    /// Whether a broker certificate is stored, a damaged one included.
    pub fn certificate_set(&self) -> bool {
        self.certificate == Some(true)
    }

    /// A store or a removal of the certificate is not ended: the sector may be half written, so it
    /// is not read for a connection meanwhile.
    pub fn certificate_busy(&self) -> bool {
        self.certificate_job.is_some() || matches!(self.in_flight, Some(InFlight::Certificate))
    }

    /// Stage the broker certificate (DER), or its removal with `None` (`m6-mqtt-tls` D3). It takes
    /// the slot of the MQTT settings, so it is refused as they are; [`StageError::NoStorage`]
    /// without a sector, [`StageError::NoMemory`] when the copy cannot be held. Ends with
    /// [`Completion::CertificateStored`] or [`Completion::CertificateRefused`].
    pub fn stage_certificate(&mut self, certificate: Option<&[u8]>) -> Result<(), StageError> {
        self.mqtt_stage_allowed()?;
        if certificate.is_some_and(|der| der.is_empty() || der.len() > CERTIFICATE_MAX) {
            return Err(StageError::Invalid(FieldError::length(
                "certificate",
                1,
                CERTIFICATE_MAX,
            )));
        }
        if self.certificate.is_none() {
            return Err(StageError::NoStorage);
        }
        let then = match certificate {
            Some(der) => Some(StagedCertificate::new(der).ok_or(StageError::NoMemory)?),
            None => None,
        };
        self.certificate_job = Some(CertificateOp::Erase { then });
        Ok(())
    }

    /// The result of the [`Step::Certificate`] in flight, `op` being the one it gave; ignored when
    /// there is none. Poll again after it.
    pub fn done_certificate(
        &mut self,
        now_ms: u64,
        op: CertificateOp,
        ok: bool,
    ) -> Option<Completion> {
        match self.in_flight {
            Some(InFlight::CertificateErase) => {
                self.in_flight = None;
                if ok {
                    self.certificate = Some(false);
                }
                if let Some(r) = &mut self.reset {
                    r.certificate_done(now_ms, ok);
                }
                return None;
            }
            Some(InFlight::Certificate) => self.in_flight = None,
            _ => return None,
        }
        // The step under way ended; the reset erases the sector in its turn.
        if self.reset.is_some() {
            return Some(Completion::CertificateRefused);
        }
        let next = match (op, ok) {
            (CertificateOp::Check, set) => {
                self.certificate = Some(set);
                return Some(Completion::CertificateRefused);
            }
            (_, false) => CertificateOp::Check,
            (CertificateOp::Erase { then }, true) => {
                self.certificate = Some(false);
                match then {
                    Some(staged) => CertificateOp::Write(staged),
                    None => return Some(Completion::CertificateStored),
                }
            }
            (CertificateOp::Write(staged), true) => CertificateOp::Verify(staged),
            (CertificateOp::Verify(_), true) => CertificateOp::Mark,
            (CertificateOp::Mark, true) => {
                self.certificate = Some(true);
                return Some(Completion::CertificateStored);
            }
        };
        self.certificate_job = Some(next);
        None
    }

    /// Replace the rollback-safe set (default [`ROLLBACK_SAFE`]); for tests of the m1-ota D7
    /// rule with a fake new kind or version.
    pub fn with_rollback_safe(self, rollback_safe: &'static [RecordFormat]) -> ConfigManager {
        ConfigManager {
            rollback_safe,
            ..self
        }
    }

    /// The running image is marked valid, or cannot be rolled back (m1-ota D7): every record may
    /// be written from now on, and deferred writes become due. Call `poll_write` after it.
    /// Idempotent.
    pub fn image_confirmed(&mut self) {
        self.confirmed = true;
        self.user.release_newer();
    }

    pub fn is_image_confirmed(&self) -> bool {
        self.confirmed
    }

    /// Whether `key` may be written now: after the image mark, or in a format that the previous
    /// image reads.
    fn may_write(&self, key: RecordKey) -> bool {
        self.confirmed || holds_current(self.rollback_safe, key)
    }

    /// A staged job waits for the image mark (m1-ota D7): the previous image cannot read its
    /// record. It stays queued (a new one for the same record is `Busy`) and is written after
    /// [`ConfigManager::image_confirmed`].
    pub fn writes_wait_for_mark(&self) -> bool {
        let waits = |queued: bool, key| queued && !self.may_write(key);
        waits(self.installer.job.is_some(), RecordKey::Installer)
            || waits(self.credentials_job.is_some(), RecordKey::Credentials)
            || waits(self.system_job.is_some(), RecordKey::System)
            || waits(self.provisioning_job.is_some(), RecordKey::Provisioning)
    }

    /// The installer record with these limits, and the shedding and solar settings in force.
    fn limits_record(&self, max_ma: u32, phases: u8) -> Result<Installer, FieldError> {
        Ok(validate_installer(max_ma, phases)?
            .with_shedding(self.installer.shedding)
            .with_solar(self.installer.solar))
    }

    /// A requested write of the installer record (limits, shedding or solar) waits or runs. The
    /// retry of an unsaved decrease is not one: the next write carries its value.
    fn installer_busy(&self) -> bool {
        let in_flight = match &self.in_flight {
            Some(InFlight::Installer { job, .. }) => job.ticket.is_some(),
            Some(InFlight::Settings { .. }) => true,
            // The user record of a commissioning included: its limits job stays queued below.
            _ => false,
        };
        in_flight
            || self.installer.job.is_some_and(|j| j.ticket.is_some())
            || self.installer.settings_job.is_some()
    }

    /// The mode last observed; the one of the boot before any observation.
    fn live_mode(&self) -> Mode {
        self.user.observed.unwrap_or(self.user.boot).mode
    }

    /// The user record is never deferred: it carries the Off (m1-config D6), and a deferred
    /// Off would let a stored Normal resume after a restart.
    fn user_write(&self, value: UserRecord) -> Option<Op> {
        write(&Record::User(value))
    }

    // ---- boot results and status ----

    /// For `Charger::new`: the accepted installer maximum (0 when the record is absent or
    /// unreadable, which closes the gate "installer configuration invalid") and the
    /// stored voltage; every other link setting at its default.
    pub fn charger_config(&self) -> ChargerConfig {
        let installer = validate_installer(self.installer.accepted_ma, self.installer.phases).ok();
        charger_config(installer.as_ref(), &self.system)
    }

    /// For `Charger::new`: the stored user settings, or the D4 fail-safe.
    pub fn boot_settings(&self) -> UserSettings {
        self.user.boot
    }

    /// For `Charger::restore_session`, with [`ConfigManager::boot_session`]: the stored session
    /// limit, in range; `None` without one or without a readable record.
    pub fn boot_session_limit(&self) -> Option<SessionLimit> {
        self.user.boot_limit
    }

    /// For `Charger::restore_start`: the stored start; false without a readable record.
    pub fn boot_start_given(&self) -> bool {
        self.user.boot_start
    }

    /// The schedule in force: the stored one at boot, then the last one that
    /// [`ConfigManager::set_schedule`] accepted, stored or not. Off and empty without a readable
    /// record. Always valid.
    pub fn schedule(&self) -> &Schedule {
        &self.user.schedule
    }

    /// For `Charger::restore_session`: the saved meter at boot.
    pub fn boot_session(&self) -> Saved {
        saved_of(self.energy_boot.record)
    }

    /// The meter saved before this boot (D4): zeros when absent or unreadable.
    pub fn boot_energy(&self) -> EnergyBoot {
        self.energy_boot
    }

    /// How the record was found by `load`; not updated by later writes.
    pub fn boot_status(&self, key: RecordKey) -> RecordStatus {
        self.statuses[status_index(key)]
    }

    /// The stored system settings: what applies at the next restart.
    pub fn system(&self) -> &SystemConfig {
        &self.system
    }

    pub fn credentials(&self) -> Option<&Credentials> {
        self.credentials.as_ref()
    }

    /// The stored AP password, `None` until staged (or when the record is unreadable: see
    /// `boot_status(RecordKey::Provisioning)`).
    pub fn provisioning(&self) -> Option<&Secret<63>> {
        self.provisioning.as_ref().map(|p| &p.ap_psk)
    }

    /// The AP password the next start will use: the stored one, else [`DEFAULT_AP_PSK`]
    /// (absent or unreadable record). Follows stores and the reset's erase at once; the
    /// running AP keeps the password it started with (see
    /// [`ConfigManager::ap_password_default_in_force`]). A secret: never log it.
    pub fn ap_password_for_next_start(&self) -> Secret<63> {
        match &self.provisioning {
            Some(p) => p.ap_psk.clone(),
            None => default_ap_psk(),
        }
    }

    /// The AP password in force since boot: what the radio must be given, so that it and the
    /// `ap_password_default` warning always agree. Unlike
    /// [`ConfigManager::ap_password_for_next_start`] it ignores stores and the reset's erase
    /// until the next `load`. A secret: never log it.
    pub fn ap_password_in_force(&self) -> Secret<63> {
        self.ap_psk_at_boot.clone()
    }

    /// True when the AP was started with [`DEFAULT_AP_PSK`]: fixed at `load` (boot), not
    /// changed by later stores or erases until the next load (the password applies at the
    /// next restart). This drives the `ap_password_default` warning.
    pub fn ap_password_default_in_force(&self) -> bool {
        self.ap_psk_at_boot.expose() == DEFAULT_AP_PSK.as_bytes()
    }

    /// The MQTT settings in force (m2-mqtt-client D7): the stored ones, or the defaults while
    /// the record is absent or unreadable. They change only when a store completes.
    pub fn mqtt(&self) -> &MqttSettings {
        &self.mqtt
    }

    /// The vehicle topics in force (m3-vehicle-data D5): the stored ones, or none while the record
    /// is absent or unreadable. They change only when a store completes.
    pub fn vehicle(&self) -> &VehicleSettings {
        &self.vehicle
    }

    /// The access settings and the badges in force (m4-rfid D5). They change only when a store
    /// completes ([`Completion::RfidStored`]). The numbers never leave the unit.
    pub fn rfid(&self) -> &RfidSettings {
        &self.rfid
    }

    /// What the charger applies. An unreadable record requires a badge (`record_ok` false).
    pub fn rfid_policy(&self) -> RfidPolicy {
        RfidPolicy {
            required_rev: self.rfid_required_rev,
            remote_start_rev: self.rfid_remote_start_rev,
            record_ok: !self.rfid_damaged,
            required: self.rfid.required,
            remote_start: self.rfid.remote_start,
        }
    }

    /// The places whose badge was removed since the last call, one bit each. A new badge may be in
    /// one already: its grant must end before a tap of the new one is read.
    pub fn take_rfid_revoked(&mut self) -> u16 {
        core::mem::take(&mut self.rfid_revoked)
    }

    /// Whether a badge may be added under `name`: what [`ConfigManager::stage_rfid_add`] refuses
    /// before it knows the number. Call it before waiting for the badge.
    pub fn rfid_add_allowed(&self, name: &str) -> Result<(), RfidError> {
        self.rfid_stage_allowed()?;
        if self.rfid_damaged {
            return Err(RfidError::Damaged);
        }
        validate_badge_name(name).map_err(RfidError::Invalid)?;
        self.rfid.place_for(name, None).map(|_| ())
    }

    /// Stage a badge under `name`: stored, then in force on [`Completion::RfidStored`].
    pub fn stage_rfid_add(&mut self, name: &str, number: &[u8]) -> Result<(), RfidError> {
        let badge = Badge::new(number, name).map_err(RfidError::Invalid);
        self.queue_rfid(badge.map(RfidJob::Add))
    }

    /// Stage the removal of the badge called `name`. Its place stays empty, the others keep theirs.
    pub fn stage_rfid_remove(&mut self, name: &str) -> Result<(), RfidError> {
        // A name too long for a badge is the name of none.
        let name = String::try_from(name).map_err(|_| RfidError::UnknownName);
        self.queue_rfid(name.map(RfidJob::Remove))
    }

    /// Stage both options. Free access stores remote start off. Over an unreadable record only
    /// both off is accepted: the explicit reset, which clears the list.
    pub fn stage_rfid_flags(
        &mut self,
        required: bool,
        remote_start: bool,
    ) -> Result<(), RfidError> {
        self.queue_rfid(Ok(RfidJob::Flags {
            required,
            remote_start,
        }))
    }

    fn rfid_stage_allowed(&self) -> Result<(), RfidError> {
        if self.reset.is_some() {
            return Err(RfidError::Resetting);
        }
        if self.pin != PinStatus::Claimed {
            return Err(RfidError::NotClaimed);
        }
        // Also what keeps the map from getting an item that the previous image cannot read.
        if !self.confirmed {
            return Err(RfidError::ImageNotConfirmed);
        }
        if self.rfid_job.is_some() || matches!(self.in_flight, Some(InFlight::Rfid(_))) {
            return Err(RfidError::Busy);
        }
        Ok(())
    }

    fn queue_rfid(&mut self, job: Result<RfidJob, RfidError>) -> Result<(), RfidError> {
        self.rfid_stage_allowed()?;
        let job = job?;
        job.apply(&self.rfid, self.rfid_damaged)?;
        self.rfid_job = Some(job);
        Ok(())
    }

    /// What the token of a report is checked against, in constant time (m3-http-inputs D2). `None`
    /// accepts no report: no token, a revoked one, or a unit that is not claimed. It says nothing of a
    /// factory reset: see [`ConfigManager::is_resetting`].
    pub fn input_verifier(&self) -> Option<&InputVerifier> {
        (self.input_token.verifier.as_ref()).filter(|_| self.pin == PinStatus::Claimed)
    }

    /// Whether a verifier is stored, for the installer. Still true, without
    /// [`ConfigManager::input_verifier`], after a revocation that could not be stored: a restart would
    /// bring the token back.
    pub fn input_token_configured(&self) -> bool {
        self.input_token.configured
    }

    /// What refuses any change of the input token, now: for a check before the PIN one.
    /// Staging checks it again.
    pub fn input_token_stage_allowed(&self) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.pin != PinStatus::Claimed {
            return Err(StageError::NotClaimed);
        }
        // Also what keeps the map from getting an item that the previous image cannot read.
        if !self.confirmed {
            return Err(StageError::ImageNotConfirmed);
        }
        if self.input_token_pending() {
            return Err(StageError::Busy);
        }
        Ok(())
    }

    /// Whether a staged change of the input token waits for its completion.
    pub fn input_token_pending(&self) -> bool {
        self.input_token.job.is_some() || matches!(self.in_flight, Some(InFlight::InputToken(_)))
    }

    /// Stage a new token: stored, then in force on [`Completion::InputTokenStored`]. The one before
    /// works until then, and still does if the store fails.
    pub fn stage_input_token(&mut self, verifier: InputVerifier) -> Result<(), StageError> {
        self.input_token_stage_allowed()?;
        self.input_token.job = Some(InputTokenJob::Issue(verifier));
        Ok(())
    }

    /// Stage the revocation: no report is accepted from now on, whatever becomes of the store. The
    /// completion comes without a flash operation when there is nothing to erase.
    pub fn stage_input_token_revocation(&mut self) -> Result<(), StageError> {
        self.input_token_stage_allowed()?;
        self.input_token.verifier = None;
        self.input_token.job = Some(InputTokenJob::Revoke);
        Ok(())
    }

    pub fn pin_status(&self) -> PinStatus {
        self.pin
    }

    /// An installer record is present, readable or not.
    pub fn is_commissioned(&self) -> bool {
        self.installer.present
    }

    /// The installer maximum accepted and running (stored, or an unsaved decrease). The
    /// applier seeds itself from this at boot.
    pub fn accepted_installer_max_ma(&self) -> u32 {
        self.installer.accepted_ma
    }

    /// The stored phase count, 1 or 3 (D9); 1 when the record is absent or unreadable. An
    /// unsaved decrease runs with it.
    pub fn installer_phases(&self) -> u8 {
        self.installer.phases
    }

    /// The phase count was not chosen by the installer: the record was unreadable at boot, and no
    /// limits were stored since. It reads as 1 meanwhile, and shedding settings are refused.
    pub fn installer_phases_defaulted(&self) -> bool {
        self.warnings.installer_unreadable
    }

    /// The phase count that the installer chose, `None` until then: never the default one.
    pub fn chosen_phases(&self) -> Option<u8> {
        self.limits_set().then_some(self.installer.phases)
    }

    /// An installer maximum is accepted, and its phase count is not a default.
    fn limits_set(&self) -> bool {
        self.installer.accepted_ma >= MIN_LIMIT_MA && !self.installer_phases_defaulted()
    }

    /// The load shedding settings in force (m2-load-shedding D8): the stored ones; disabled when
    /// never set; [`Shedding::UNREADABLE`] after an unreadable installer record, until the
    /// installer stores some. They change only when a store completes
    /// ([`Completion::SheddingStored`], or [`Completion::SolarStored`] for the refresh delay).
    pub fn shedding(&self) -> Shedding {
        self.installer.shedding
    }

    /// The solar settings in force (m2-solar-divert D7): the stored ones; the defaults, option off,
    /// when never set or after an unreadable installer record. They change only when a store
    /// completes ([`Completion::SolarStored`]).
    pub fn solar(&self) -> Solar {
        self.installer.solar
    }

    /// A user-settings write is in flight, a session limit that became reached or a change of the
    /// start is not stored, or a change of mode is due (to one that buys less, always; another once
    /// its rate limit allows). The restart wait of firmware-integration D5 uses it: an Off acknowledged to a
    /// client must reach flash before Nova restarts, or the stored Normal would resume after the
    /// dwell. Any other change (limits, the schedule; inside its 30 s window) is counted only while
    /// [`ConfigManager::restart_allows_user_write`] allows its write. A write that keeps failing
    /// stays due; the caller bounds its wait.
    pub fn user_write_due(&self, now_ms: u64) -> bool {
        if self.user.in_flight.is_some() || self.reset.is_some_and(|r| r.off.is_some()) {
            return true;
        }
        let Some(value) = self.user.pending() else {
            return false;
        };
        let mode = value.settings.mode;
        self.user.restart_until_ms.is_some_and(|t| now_ms <= t)
            || self.user.reaches_limit(value.limit)
            || self.user.changes_start(value.start_given)
            || self.user.mode_changed(mode)
                && (self.user.mode_urgent(mode) || self.user.due_ms().is_some_and(|t| t <= now_ms))
    }

    /// A factory reset was started: the API refuses user commands until the restart.
    pub fn is_resetting(&self) -> bool {
        self.reset.is_some()
    }

    pub fn warnings(&self) -> Warnings {
        Warnings {
            settings_not_saved: self.user.failed || self.user.limit_left_out(),
            installer_not_saved: !self.installer.saved,
            reset_stalled: self
                .reset
                .is_some_and(|r| r.failures >= RESET_STALLED_FAILURES),
            ap_password_default: self.ap_password_default_in_force(),
            energy_meter_unreadable: self.energy.unreadable,
            ..self.warnings
        }
    }

    /// Core 0's meter, for the state and the installer energy routes (total, session,
    /// `importable`). Read under the manager lock; it changes only through this manager.
    pub fn energy_meter(&self) -> &Meter {
        &self.energy.meter
    }

    /// The last sessions, newest first (m4-session-history D1).
    pub fn history(&self) -> &[ClosedSession] {
        self.history.rows()
    }

    /// A user-settings write is in flight or pending, whether due or not (a change of limits
    /// inside its 30 s window counts), or the Off of a factory reset is not stored yet. The
    /// restart flush (m2-phases-energy-meter D5) is skipped while this holds, so a meter store
    /// never runs ahead of a user write the restart is waiting for.
    pub fn user_write_pending(&self) -> bool {
        self.user.in_flight.is_some()
            || self.user.pending().is_some()
            || self.reset.is_some_and(|r| r.off.is_some())
    }

    /// A meter store is in flight, a reset or import is staged, or the values differ from the
    /// last store. Before the image mark this can hold with no attempt ever coming: the
    /// restart's condition (5) is gated on the return value of [`ConfigManager::flush_energy`],
    /// never on this alone.
    pub fn energy_save_pending(&self) -> bool {
        matches!(self.in_flight, Some(InFlight::Energy { .. }))
            || self.energy.job.is_some()
            || self.energy.meter.dirty()
    }

    /// One meter store attempt both started and ended at or after `t_req_ms` (the restart's
    /// condition (5), m2-phases-energy-meter D5). A reset or import store counts.
    pub fn energy_attempt_ended_since(&self, t_req_ms: u64) -> bool {
        // Attempts end in start order (one at a time), so the last one ended is the latest.
        self.energy
            .last_ended_started_ms
            .is_some_and(|start| start >= t_req_ms)
    }

    // ---- inputs ----

    /// The charger's live settings (`state().settings`), session limit (`session_limit()`,
    /// without its count) and start (`start_given()`), of one turn, at any rate: a user write is
    /// staged when they differ in value from the last stored or in-flight record.
    pub fn observe_user(
        &mut self,
        now_ms: u64,
        settings: &UserSettings,
        limit: Option<SessionLimit>,
        start_given: bool,
    ) {
        if self.reset.is_some() {
            return;
        }
        self.user.observed = Some(*settings);
        self.user.limit = limit;
        // No command about the settings: it does not replace the record of a newer image by itself.
        self.user.start_given = start_given && !self.user.newer_kept;
        self.user.refresh_dirty(now_ms);
    }

    /// The user gave a command about the stored settings since the boot, even one that changes nothing
    /// (`Charger::settings_asked`): an Off given over the fail-safe Off must reach the flash. Call it
    /// before the [`ConfigManager::observe_user`] of the same state. Idempotent.
    pub fn user_settings_asked(&mut self) {
        self.user.release_newer();
    }

    /// The user's schedule, whole: in force at once ([`ConfigManager::schedule`]) and stored with
    /// the user record within [`LIMIT_WRITE_DELAY_MS`], or with a change of mode if that is sooner.
    /// Poll again after it. Turning it off is refused in mode Scheduled; that mode is seen a little
    /// late, and what is then accepted in one turn is settled where the record is written.
    pub fn set_schedule(&mut self, now_ms: u64, schedule: &Schedule) -> Result<(), ScheduleError> {
        if self.reset.is_some() {
            return Err(ScheduleError::Resetting);
        }
        validate_schedule(schedule).map_err(ScheduleError::Invalid)?;
        if !schedule.enabled && self.live_mode() == Mode::Scheduled {
            return Err(ScheduleError::ScheduledModeActive);
        }
        self.user.release_newer();
        self.user.schedule = *schedule;
        self.user.refresh_dirty(now_ms);
        Ok(())
    }

    /// Core 1's energy counters of a snapshot read at `read_at_ms` (charger clock), each turn
    /// (m2-phases-energy-meter D1), with the wall clock once it is set. A session close makes the
    /// next save due at once, or [`ENERGY_CLOSE_SAVE_MIN_SPACING_MS`] after the last save attempt if
    /// that is later; the first call of the boot starts the [`ENERGY_SAVE_PERIOD_MS`] spacing. The
    /// session that closes enters [`ConfigManager::history`]. Ignored from
    /// [`ConfigManager::factory_reset`] on (D5): it returns a default observation then. The
    /// caller logs `rebaselined`. Poll again after it.
    pub fn observe_energy(
        &mut self,
        now_ms: u64,
        read_at_ms: u64,
        counters: &EnergyCounters,
        utc_s: Option<u32>,
    ) -> Observation {
        if self.reset.is_some() {
            return Observation::default();
        }
        let e = &mut self.energy;
        let observation = e.meter.observe(read_at_ms, counters, utc_s);
        e.period_from_ms.get_or_insert(now_ms);
        if let Some(closed) = observation.closed {
            e.close_due = true;
            self.history.closed(closed);
        }
        observation
    }

    /// Before a restart Nova initiates (D5), at `now_ms` (the restart's `t_req`): make the
    /// meter save due now, ignoring the spacing; `next_op` order still applies, so an Off goes
    /// first. Poll again after it.
    ///
    /// Contract for `restart.rs` (task 5.2): when this returns true, a store attempt that
    /// starts at or after `now_ms` follows as soon as the meter has something to save, so
    /// condition (5) is `energy_attempt_ended_since(now_ms) || !energy_save_pending()`. A store
    /// already in flight does not serve the flush: it stays due after that store ends, until an
    /// attempt started at or after `now_ms` has ended. When this returns false (before the
    /// image mark, during a factory reset, nothing to save), condition (5) is skipped. The
    /// other conditions of the flush (time left in the bound, no user write pending, a fast
    /// last store, writable storage) are the caller's.
    pub fn flush_energy(&mut self, now_ms: u64) -> bool {
        if self.reset.is_some() || !self.confirmed {
            return false;
        }
        let e = &mut self.energy;
        if e.job.is_none() && !e.meter.dirty() {
            return false;
        }
        e.due_now = true;
        e.flush_from_ms = Some(now_ms);
        true
    }

    /// Once a restart is asked, any pending user write is due at once, without its delay or its rate
    /// limit, if it starts at `until_ms` at the latest (m4-restart-saves-settings D1). The restart
    /// gives this again, or takes it back with `None`, at each of its checks. Poll again after it.
    pub fn restart_allows_user_write(&mut self, until_ms: Option<u64>) {
        self.user.restart_until_ms = until_ms;
    }

    /// Whether a row of the history may be given as soon as no operation is due. The `config` task
    /// then reads a waiting snapshot first, so that an Off goes before the row (m4-session-history
    /// D4). False during a factory reset, which empties the list.
    pub fn history_may_start(&self) -> bool {
        self.history.may_start()
    }

    /// Once a restart is asked, a row of the history starts only with this permission, which the
    /// restart gives again at each of its checks (m4-session-history D4): one step, started at
    /// `until_ms` at the latest, or none. Returns whether a row will use it: the restart then waits
    /// for it. Poll again after a true.
    pub fn restart_allows_history(&mut self, until_ms: Option<u64>) -> bool {
        self.history.restart_allows(until_ms)
    }

    /// Stage an installer meter reset (D7): zeros, importable, whether a session is open
    /// kept. It applies when its store completes, plus the energy counted meanwhile; the
    /// returned ticket comes back in [`Completion::EnergyStored`] or
    /// [`Completion::EnergyRefused`]. Poll again after it.
    pub fn stage_energy_reset(&mut self) -> Result<EnergyTicket, EnergyStageError> {
        self.energy_stage_allowed()?;
        self.energy
            .meter
            .stage_reset()
            .map_err(energy_stage_error)?;
        Ok(self.energy.job_staged(self.history.listed))
    }

    /// Stage an import of the controller's lifetime total (D7): the `$GU` value `read_wh`,
    /// answered at `gu_answered_at_ms` (charger clock), must equal `confirmed_wh`, the value
    /// the installer confirmed. The total becomes `read_wh` × the stored phase count plus the
    /// open session. [`EnergyStageError::AwaitingReading`] until the meter observed a status
    /// reading taken after the `$GU` answer: call again after each `observe_energy`, within
    /// the request's 5000 ms bound. Poll again after a success.
    pub fn stage_energy_import(
        &mut self,
        confirmed_wh: u64,
        read_wh: u64,
        gu_answered_at_ms: u64,
    ) -> Result<EnergyTicket, EnergyStageError> {
        self.energy_stage_allowed()?;
        let meter = &mut self.energy.meter;
        if !meter.importable() {
            return Err(EnergyStageError::NotImportable);
        }
        if read_wh != confirmed_wh {
            return Err(EnergyStageError::ControllerTotalChanged);
        }
        if !meter
            .last_reading_at_ms()
            .is_some_and(|at| at > gu_answered_at_ms)
        {
            return Err(EnergyStageError::AwaitingReading);
        }
        meter
            .stage_import(read_wh, self.installer.phases, gu_answered_at_ms)
            .map_err(energy_stage_error)?;
        Ok(self.energy.job_staged(self.history.listed))
    }

    fn energy_stage_allowed(&self) -> Result<(), EnergyStageError> {
        if self.reset.is_some() {
            return Err(EnergyStageError::Resetting);
        }
        if !self.confirmed {
            return Err(EnergyStageError::ImageNotConfirmed);
        }
        if self.energy.job.is_some() {
            return Err(EnergyStageError::Busy);
        }
        Ok(())
    }

    /// Validate and stage an installer maximum and phase count: persist, then apply (design
    /// D4, D6). The returned ticket comes back in the job's completion. Replaces a queued
    /// retry; refused while another staged installer job is queued or in flight. Whether the
    /// write is a commissioning is decided when it starts.
    ///
    /// Limits over a record that was unreadable at boot are refused before the image mark, with
    /// [`StageError::ImageNotConfirmed`]: the previous image may still read that record, which this
    /// write would replace (evolve-nvs-config D4).
    pub fn stage_installer(
        &mut self,
        now_ms: u64,
        max_ma: u32,
        phases: u8,
    ) -> Result<InstallerTicket, StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.pin != PinStatus::Claimed {
            return Err(StageError::NotClaimed);
        }
        validate_installer(max_ma, phases).map_err(StageError::Invalid)?;
        let status = self.boot_status(RecordKey::Installer);
        if !self.confirmed && matches!(status, RecordStatus::Unreadable(_)) {
            return Err(StageError::ImageNotConfirmed);
        }
        if self.installer_busy() {
            return Err(StageError::Busy);
        }
        let ticket = InstallerTicket(self.installer.next_ticket);
        self.installer.next_ticket = self.installer.next_ticket.wrapping_add(1);
        self.installer.job = Some(InstallerJob {
            ticket: Some(ticket),
            max_ma,
            phases,
            not_before_ms: now_ms,
            user_written: false,
        });
        Ok(ticket)
    }

    /// Stage load shedding settings (m2-load-shedding D8): one write of the installer record, which
    /// keeps the accepted maximum (and so saves an unsaved decrease), the phase count and the solar
    /// settings. They apply on [`Completion::SheddingStored`]. Refused, with nothing queued: during
    /// a factory reset, on an unclaimed unit, when invalid ("enabled with no limit" included),
    /// before the image mark, while no installer maximum is accepted (that write would be a
    /// commissioning), and while another requested write of the record waits or runs.
    pub fn stage_shedding(&mut self, settings: Shedding) -> Result<(), StageError> {
        self.settings_stage_allowed(validate_new_shedding(&settings))?;
        self.queue_settings(SettingsJob::Shedding(settings))
    }

    /// Stage solar settings and the refresh delay that they share with load shedding
    /// (m2-solar-divert D5, D7): one write of the installer record, which keeps everything else.
    /// They apply on [`Completion::SolarStored`]. Refused as [`ConfigManager::stage_shedding`] is,
    /// and with the option off while the mode last observed is Solar. That mode is seen a little
    /// late: a change to Solar at the same moment can still end with the option off, which permits
    /// no current.
    pub fn stage_solar(&mut self, update: SolarUpdate) -> Result<(), StageError> {
        self.settings_stage_allowed(validate_solar_update(&update))?;
        if !update.settings.enabled && self.live_mode() == Mode::Solar {
            return Err(StageError::SolarModeActive);
        }
        self.queue_settings(SettingsJob::Solar(update))
    }

    /// The refusals common to the settings of the installer record, `valid` in its turn.
    fn settings_stage_allowed(&self, valid: Result<(), FieldError>) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.pin != PinStatus::Claimed {
            return Err(StageError::NotClaimed);
        }
        valid.map_err(StageError::Invalid)?;
        if !self.confirmed {
            return Err(StageError::ImageNotConfirmed);
        }
        if !self.limits_set() {
            return Err(StageError::LimitsNotSet);
        }
        Ok(())
    }

    fn queue_settings(&mut self, job: SettingsJob) -> Result<(), StageError> {
        if self.installer_busy() {
            return Err(StageError::Busy);
        }
        self.installer.settings_job = Some(job);
        Ok(())
    }

    /// Stage system settings: persist; they apply at the next restart.
    pub fn stage_system(&mut self, system: SystemConfig) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.system_job.is_some() || matches!(self.in_flight, Some(InFlight::System(_))) {
            return Err(StageError::Busy);
        }
        // The fields are public: validate now, so a refusal is reported at staging time.
        encode(&Record::System(system.clone())).map_err(StageError::Invalid)?;
        self.system_job = Some(system);
        Ok(())
    }

    /// Stage credentials: persist, then the PIN status becomes claimed. Refused while
    /// recovery is required (spec "Lost credentials never reopen the claim") and while
    /// another credentials job is pending (a first claim is never replaced).
    /// Authorisation is the API's job.
    pub fn stage_credentials(&mut self, credentials: Credentials) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.pin == PinStatus::RecoveryRequired {
            return Err(StageError::RecoveryRequired);
        }
        let in_flight = matches!(self.in_flight, Some(InFlight::Credentials(_)));
        if self.credentials_job.is_some() || in_flight {
            return Err(StageError::Busy);
        }
        encode(&Record::Credentials(credentials.clone())).map_err(StageError::Invalid)?;
        self.credentials_job = Some(credentials);
        Ok(())
    }

    /// Stage the provisioning AP password: persist. Refused when invalid, while a job for it
    /// is pending, and during a factory reset. A stored password may be replaced.
    pub fn stage_provisioning(&mut self, ap_psk: Secret<63>) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.provisioning_job.is_some()
            || matches!(self.in_flight, Some(InFlight::Provisioning(_)))
        {
            return Err(StageError::Busy);
        }
        let record = Provisioning { ap_psk };
        encode(&Record::Provisioning(record.clone())).map_err(StageError::Invalid)?;
        self.provisioning_job = Some(record);
        Ok(())
    }

    /// Stage the connection part of the MQTT settings (m2-measurements-page D2): persist, then
    /// apply on [`Completion::MqttStored`]. The measurements are those in force,
    /// `settings.measurements` is ignored; a stored topic the new base topic would cover, a vehicle
    /// one included, refuses `base_topic`. Refused while the running image is not marked valid (the
    /// record would be a format the previous image cannot read; nothing is queued, the API answers
    /// 409 `image_not_confirmed`), while an MQTT job of either part or a vehicle one is staged, and
    /// during a factory reset.
    pub fn stage_mqtt_connection(&mut self, mut settings: MqttSettings) -> Result<(), StageError> {
        settings.measurements.clone_from(&self.mqtt.measurements);
        self.stage_mqtt(settings).map_err(|e| match e {
            // The stored topics passed every other rule when they were stored.
            StageError::Invalid(f)
                if (self.mqtt.measurements.all_topics().iter())
                    .chain(&self.vehicle.topics())
                    .any(|(n, _)| *n == f.field) =>
            {
                StageError::Invalid(FieldError::format(
                    "base_topic",
                    "not above a topic that Nova reads",
                ))
            }
            e => e,
        })
    }

    /// Stage the measurement part; the connection is the one in force. Persisted, applied and
    /// refused as [`ConfigManager::stage_mqtt_connection`] is.
    pub fn stage_mqtt_measurements(
        &mut self,
        measurements: MqttMeasurements,
    ) -> Result<(), StageError> {
        self.stage_mqtt(MqttSettings {
            measurements,
            ..self.mqtt.clone()
        })
    }

    /// The whole record, checked and queued. Private: a PUT that reached it with one part at its
    /// default would erase the other.
    fn stage_mqtt(&mut self, settings: MqttSettings) -> Result<(), StageError> {
        self.mqtt_stage_allowed()?;
        let len = mqtt_record_len(&settings).map_err(StageError::Invalid)?;
        check_mqtt_beside(&settings, &self.vehicle).map_err(StageError::Invalid)?;
        if let Some(over) = len.checked_sub(MAX_RECORD_LEN).filter(|over| *over > 0) {
            // Bounded field lengths keep the excess far under `u16::MAX`.
            let over_bytes = u16::try_from(over).unwrap_or(u16::MAX);
            return Err(StageError::TextsTooLong { over_bytes });
        }
        encode(&Record::Mqtt(settings.clone())).map_err(StageError::Invalid)?;
        self.mqtt_job = Some(MqttJob::Mqtt(settings));
        Ok(())
    }

    /// Stage the vehicle topics (m3-vehicle-data D5): persist, then apply on
    /// [`Completion::VehicleStored`]. A topic that is read for a measurement, or under the base
    /// topic, is refused. Refused too as [`ConfigManager::stage_mqtt_connection`] is, whose job it
    /// shares.
    pub fn stage_vehicle(&mut self, settings: VehicleSettings) -> Result<(), StageError> {
        self.mqtt_stage_allowed()?;
        // The fields are public: validate now, so a refusal is reported at staging time.
        check_vehicle_beside(&settings, &self.mqtt).map_err(StageError::Invalid)?;
        self.mqtt_job = Some(MqttJob::Vehicle(settings));
        Ok(())
    }

    /// The refusals common to the MQTT settings and the vehicle topics, which come before any other.
    pub fn mqtt_stage_allowed(&self) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if !self.confirmed {
            return Err(StageError::ImageNotConfirmed);
        }
        let mqtt = self.mqtt_job.is_some() || matches!(self.in_flight, Some(InFlight::Mqtt(_)));
        if mqtt || self.certificate_busy() {
            return Err(StageError::Busy);
        }
        Ok(())
    }

    /// Start a factory reset (design D8). The caller has applied mode Off (and refuses user
    /// commands while [`ConfigManager::is_resetting`]); the manager stores the user record
    /// with mode Off, then erases the session history, whose sectors are given up after
    /// [`RESET_STALLED_FAILURES`] tries, then the records in [`RESET_ORDER`], or in
    /// [`LOST_CREDENTIALS_RESET_ORDER`] on a unit in "recovery required", each step retried until it succeeds, never skipped. Queued jobs end with a refused completion (a
    /// [`Step::Report`]); later inputs are ignored. The caller restarts Nova once
    /// [`ConfigManager::reset_complete`] holds.
    pub fn factory_reset(&mut self, now_ms: u64) {
        if self.reset.is_some() {
            return;
        }
        let dropped = [
            self.installer.job.take().and_then(|j| {
                let ticket = j.ticket?;
                Some(Completion::InstallerRefused {
                    ticket,
                    max_ma: j.max_ma,
                })
            }),
            self.installer.settings_job.take().map(SettingsJob::refused),
            self.system_job.take().map(|_| Completion::SystemRefused),
            self.credentials_job
                .take()
                .map(|_| Completion::CredentialsRefused),
            self.provisioning_job
                .take()
                .map(|_| Completion::ProvisioningRefused),
            self.mqtt_job.take().map(|job| job.refused()),
            self.certificate_job
                .take()
                .map(|_| Completion::CertificateRefused),
            self.rfid_job.take().map(|_| Completion::RfidRefused),
            self.input_token
                .job
                .take()
                .map(|_| Completion::InputTokenRefused),
            self.energy_job_dropped(),
        ];
        for c in dropped.into_iter().flatten() {
            // Cannot fail: one job per kind (a requested limits job and a settings job never
            // wait together), and staging is refused from now on.
            let pushed = self.reports.push_back(c);
            debug_assert!(pushed.is_ok(), "no room for a refusal");
        }
        let live = self.user.observed.unwrap_or(self.user.boot);
        self.user.observed = None;
        // Everything goes: the Off of a reset carries no session limit, no schedule and no start.
        self.user.limit = None;
        self.user.start_given = false;
        self.user.schedule = Schedule::default();
        self.user.dirty_since_ms = None;
        self.user.retry_at_ms = None;
        self.history.clear();
        self.reset = Some(Reset {
            off: Some(UserSettings {
                mode: Mode::Off,
                ..live
            }),
            sector: match self.history.storage {
                HistoryStorage::Absent => HISTORY_SECTORS,
                HistoryStorage::EraseOnly | HistoryStorage::Usable => 0,
            },
            certificate: self.certificate.is_some(),
            order: match self.pin {
                PinStatus::RecoveryRequired => &LOST_CREDENTIALS_RESET_ORDER,
                PinStatus::Unclaimed | PinStatus::Claimed => &RESET_ORDER,
            },
            next: 0,
            not_before_ms: now_ms,
            failures: 0,
        });
    }

    /// A factory reset drops the queued energy job (D5): a staged reset or import ends
    /// refused; a periodic or close save is dropped with `due_now`. A store in flight completes
    /// but is not rescheduled: `next_op` runs only reset steps from now on.
    fn energy_job_dropped(&mut self) -> Option<Completion> {
        let e = &mut self.energy;
        e.due_now = false;
        e.close_due = false;
        e.flush_from_ms = None;
        if matches!(
            self.in_flight,
            Some(InFlight::Energy {
                ticket: Some(_),
                ..
            })
        ) {
            return None;
        }
        let ticket = e.job.take()?;
        e.meter.abandon_staged();
        Some(Completion::EnergyRefused { ticket })
    }

    pub fn reset_complete(&self) -> bool {
        self.in_flight.is_none()
            && self.reports.is_empty()
            && self.reset.is_some_and(|r| r.finished())
    }

    // ---- flash writer loop ----

    /// The next step, if one is due. Reports first; then, when nothing is in flight, by
    /// priority: reset steps, a change to Off, installer, credentials, system, other user
    /// settings (rate-limited by class), the energy meter (after the image mark), and last the
    /// session history.
    // One caller: out of line for the image size only (change `shared-locks`).
    #[inline(never)]
    pub fn poll_write(&mut self, now_ms: u64) -> Option<Step> {
        if let Some(c) = self.reports.pop_front() {
            return Some(Step::Report(c));
        }
        if self.in_flight.is_some() {
            return None;
        }
        // Here, not where it is read: `next_deadline_ms` must not give a write that is refused.
        self.user.restart_until_ms = self.user.restart_until_ms.filter(|t| now_ms <= *t);
        let (in_flight, step) = match self.next_op(now_ms) {
            Some(Ok((in_flight, op))) => (in_flight, Step::Run(op)),
            Some(Err(c)) => return Some(Step::Report(c)),
            None => self.other_step(now_ms)?,
        };
        self.in_flight = Some(in_flight);
        Some(step)
    }

    /// Called when no operation of a record is due: what is outside the record storage. In a
    /// factory reset, the erase of the history then of the certificate; else the certificate job,
    /// then the oldest row that may be stored.
    fn other_step(&mut self, now_ms: u64) -> Option<(InFlight, Step)> {
        if let Some(r) = self.reset {
            if r.off.is_some() || r.not_before_ms > now_ms {
                return None;
            }
            if r.sector < HISTORY_SECTORS {
                let op = HistoryOp::Erase { sector: r.sector };
                return Some((InFlight::HistoryErase, Step::History(op)));
            }
            let erase = CertificateOp::Erase { then: None };
            return r
                .certificate
                .then_some((InFlight::CertificateErase, Step::Certificate(erase)));
        }
        if let Some(op) = self.certificate_job.take() {
            return Some((InFlight::Certificate, Step::Certificate(op)));
        }
        let (number, row) = self.history.next_row(now_ms)?;
        Some((
            InFlight::HistoryRow(number),
            Step::History(HistoryOp::Store(row)),
        ))
    }

    /// The result of the [`Step::History`] in flight; ignored when there is none. Poll again after it.
    pub fn done_history(&mut self, now_ms: u64, result: HistoryResult) {
        match self.in_flight {
            Some(InFlight::HistoryRow(number)) => self.history.row_done(number, result),
            Some(InFlight::HistoryErase) => {
                if let Some(r) = &mut self.reset {
                    r.sector_done(now_ms, result != HistoryResult::Failed);
                }
            }
            _ => return,
        }
        self.in_flight = None;
    }

    /// When `poll_write` must be called next, absent other input (`None` while an
    /// operation is in flight and nothing is to report: call it after `done`).
    pub fn next_deadline_ms(&self) -> Option<u64> {
        if !self.reports.is_empty() {
            return Some(0);
        }
        if self.in_flight.is_some() {
            return None;
        }
        if let Some(r) = self.reset {
            return (!r.finished()).then_some(r.not_before_ms);
        }
        // A job waiting for the image mark is not due: `image_confirmed` is an input.
        let due = |queued: bool, key| queued && self.may_write(key);
        if due(self.credentials_job.is_some(), RecordKey::Credentials)
            || due(self.system_job.is_some(), RecordKey::System)
            || due(self.provisioning_job.is_some(), RecordKey::Provisioning)
            // Staged only after the image mark.
            || self.mqtt_job.is_some()
            || self.certificate_job.is_some()
            || self.rfid_job.is_some()
            || self.input_token.job.is_some()
            || self.installer.settings_job.is_some()
        {
            return Some(0);
        }
        let installer = self
            .installer
            .job
            .filter(|_| self.may_write(RecordKey::Installer))
            .map(|j| j.not_before_ms);
        let history = self.history.may_start().then_some(0);
        [installer, self.user.due_ms(), self.energy_due_ms(), history]
            .into_iter()
            .flatten()
            .min()
    }

    /// When the energy job is due: a staged reset or import at once, else the save of the
    /// values. Never before the image mark (D4), whether a record exists or not.
    fn energy_due_ms(&self) -> Option<u64> {
        if !self.confirmed {
            return None;
        }
        if self.energy.job.is_some() {
            return Some(0);
        }
        self.energy.save_due_ms()
    }

    /// The result of the operation in flight. `key` is a consistency check: a key that
    /// is not the one in flight is ignored and returns `None`.
    // One caller: out of line for the image size only (change `shared-locks`).
    #[inline(never)]
    pub fn done(&mut self, now_ms: u64, key: RecordKey, result: OpResult) -> Option<Completion> {
        if self.in_flight.as_ref().and_then(InFlight::key) != Some(key) {
            return None;
        }
        let OpResult {
            ok,
            turned_read_only,
        } = result;
        // Whatever the record: the fault may have brought a revoked token back, so a revocation goes
        // to the storage, which refuses it.
        self.input_token.on_flash |= turned_read_only;
        match self.in_flight.take()? {
            InFlight::User {
                commissioning,
                normal_at_ms,
            } => self.user_done(now_ms, commissioning, normal_at_ms, ok),
            InFlight::Installer { job, commissioning } => {
                Some(self.installer_done(now_ms, job, commissioning, ok))
            }
            // As for the MQTT settings, a store that ends after a reset began is not applied.
            InFlight::Settings { job, value } => Some(if ok && self.reset.is_none() {
                let s = &mut self.installer;
                s.shedding = value.shedding();
                s.solar = value.solar();
                // The write carried the accepted maximum: no retry of a decrease is left to do.
                s.saved = true;
                s.job = None;
                job.stored()
            } else {
                job.refused()
            }),
            InFlight::System(s) => Some(if ok {
                self.warnings.system_unreadable = s.voltage_lost;
                self.warnings.extra_host_names_dropped = s.extra_host_names_dropped;
                self.system = s;
                Completion::SystemStored
            } else {
                Completion::SystemRefused
            }),
            InFlight::Credentials(c) => Some(if ok {
                self.credentials = Some(c);
                self.pin = PinStatus::Claimed;
                Completion::CredentialsStored
            } else {
                Completion::CredentialsRefused
            }),
            InFlight::Provisioning(p) => Some(if ok {
                self.provisioning = Some(p);
                Completion::ProvisioningStored
            } else {
                Completion::ProvisioningRefused
            }),
            // A store that ends after a reset began is not applied: the reset erases it next
            // (F7), so `mqtt_rev` never moves for a record about to go.
            InFlight::Mqtt(job) if !ok || self.reset.is_some() => Some(job.refused()),
            InFlight::Mqtt(MqttJob::Mqtt(settings)) => {
                self.mqtt = settings;
                self.warnings.mqtt_config_unreadable = false;
                Some(Completion::MqttStored)
            }
            InFlight::Mqtt(MqttJob::Vehicle(settings)) => {
                self.vehicle = settings;
                Some(Completion::VehicleStored)
            }
            InFlight::Rfid(job) => Some(if ok && self.rfid_stored(&job) {
                Completion::RfidStored
            } else {
                Completion::RfidRefused
            }),
            // As for the MQTT settings, a store that ends after a reset began is not applied.
            InFlight::InputToken(job) => {
                let ok = ok && self.reset.is_none();
                Some(if self.input_token.stored(job, ok, turned_read_only) {
                    Completion::InputTokenStored
                } else {
                    Completion::InputTokenRefused
                })
            }
            InFlight::ResetOff => {
                let r = self.reset.as_mut()?;
                if ok {
                    r.off = None;
                }
                r.step_done(now_ms, ok);
                None
            }
            InFlight::Erase(k) => {
                let r = self.reset.as_mut()?;
                if ok {
                    r.next = r.next.saturating_add(1);
                    if k == RecordKey::Provisioning {
                        self.provisioning = None;
                    }
                }
                r.step_done(now_ms, ok);
                ok.then_some(Completion::Erased(k))
            }
            InFlight::Energy {
                record,
                ticket,
                started_ms,
                listed,
            } => {
                if ok {
                    self.history.meter_stored(listed);
                }
                self.energy_done(started_ms, record, ticket, ok)
            }
            // Unreachable: no key.
            InFlight::HistoryRow(_)
            | InFlight::HistoryErase
            | InFlight::Certificate
            | InFlight::CertificateErase => None,
        }
    }

    /// Put the stored change in force. A store that ends after a reset began is not applied, as
    /// for the MQTT settings.
    fn rfid_stored(&mut self, job: &RfidJob) -> bool {
        if self.reset.is_some() {
            return false;
        }
        // Cannot fail: the list has not changed since the record was built.
        let Ok((next, revoked)) = job.apply(&self.rfid, self.rfid_damaged) else {
            return false;
        };
        if next.required != self.rfid.required {
            self.rfid_required_rev = self.rfid_required_rev.wrapping_add(1);
        }
        if next.remote_start != self.rfid.remote_start {
            self.rfid_remote_start_rev = self.rfid_remote_start_rev.wrapping_add(1);
        }
        self.rfid_revoked |= revoked;
        self.rfid_damaged = false;
        self.rfid = next;
        true
    }

    fn energy_done(
        &mut self,
        started_ms: u64,
        record: Saved,
        ticket: Option<EnergyTicket>,
        ok: bool,
    ) -> Option<Completion> {
        let e = &mut self.energy;
        e.last_ended_started_ms = Some(started_ms);
        if e.flush_from_ms.is_some_and(|t| started_ms >= t) {
            e.flush_from_ms = None;
        }
        e.unreadable &= !ok;
        let completion = match ticket {
            None => {
                if ok {
                    e.meter.mark_saved(record);
                }
                None
            }
            Some(ticket) => {
                e.job = None;
                Some(if ok {
                    e.meter.apply_staged();
                    Completion::EnergyStored { ticket }
                } else {
                    e.meter.abandon_staged();
                    Completion::EnergyRefused { ticket }
                })
            }
        };
        // Nothing left to save: a close or flush asked for is done. Kept while a job is staged,
        // and while a flush waits for an attempt started after it (this one started before:
        // the next snapshot makes the meter dirty again and the flush store follows at once).
        if e.job.is_none() && !e.meter.dirty() && e.flush_from_ms.is_none() {
            e.due_now = false;
            e.close_due = false;
        }
        completion
    }

    /// The next operation, or the completion of a job without one: the revocation of a token that is
    /// not stored, or a job that cannot be encoded (unreachable: every job was validated when
    /// staged).
    // One caller: out of line for the image size only (change `shared-locks`).
    #[inline(never)]
    fn next_op(&mut self, now_ms: u64) -> Option<Result<(InFlight, Op), Completion>> {
        if let Some(r) = self.reset {
            if r.not_before_ms > now_ms {
                return None;
            }
            if let Some(off) = r.off {
                // The live settings always encode; the fail-safe keeps the reset moving if not.
                let op = self
                    .user_write(off.into())
                    .or_else(|| self.user_write(fail_safe_user(Mode::Off).into()))?;
                return Some(Ok((InFlight::ResetOff, op)));
            }
            // The history and the certificate first, see `other_step`.
            if r.sector < HISTORY_SECTORS || r.certificate {
                return None;
            }
            let key = *r.order.get(r.next)?;
            return Some(Ok((InFlight::Erase(key), Op::Erase { key })));
        }
        // A due change to Off goes before every other job, so at most the operation in
        // flight delays it (design D6). Commissioning needs no exception: an Off stored
        // between its halves keeps the commissioning limits, and a cut there leaves fresh.
        if let Some(off) = self.user.pending().filter(|v| v.settings.mode == Mode::Off) {
            let due = self.user.due_ms().is_some_and(|t| t <= now_ms);
            if due && self.user.mode_changed(Mode::Off) {
                let off = off.record();
                return self.user_op(now_ms, off, None).map(Ok);
            }
        }
        // Jobs whose record waits for the image mark (m1-ota D7) stay queued.
        if self.may_write(RecordKey::Installer) {
            if let Some(job) = self.installer.job.filter(|j| j.not_before_ms <= now_ms) {
                return self.installer_op(now_ms, job);
            }
        }
        if let Some(job) = self.installer.settings_job.take() {
            return Some(self.settings_op(job));
        }
        if self.may_write(RecordKey::Credentials) {
            if let Some(c) = self.credentials_job.take() {
                return Some(match write(&Record::Credentials(c.clone())) {
                    Some(op) => Ok((InFlight::Credentials(c), op)),
                    None => Err(Completion::CredentialsRefused),
                });
            }
        }
        if self.may_write(RecordKey::System) {
            if let Some(s) = self.system_job.take() {
                return Some(match write(&Record::System(s.clone())) {
                    Some(op) => Ok((InFlight::System(s), op)),
                    None => Err(Completion::SystemRefused),
                });
            }
        }
        if self.may_write(RecordKey::Provisioning) {
            if let Some(p) = self.provisioning_job.take() {
                return Some(match write(&Record::Provisioning(p.clone())) {
                    Some(op) => Ok((InFlight::Provisioning(p), op)),
                    None => Err(Completion::ProvisioningRefused),
                });
            }
        }
        // Staged only after the image mark.
        if let Some(job) = self.rfid_job.take() {
            return Some(self.rfid_op(job));
        }
        if let Some(job) = self.input_token.job.take() {
            return Some(self.input_token_op(job));
        }
        if let Some(job) = self.mqtt_job.take() {
            return Some(match write(&job.record()) {
                Some(op) => Ok((InFlight::Mqtt(job), op)),
                None => Err(job.refused()),
            });
        }
        if let Some(value) = self.user.pending() {
            if self.user.due_ms().is_some_and(|t| t <= now_ms) {
                let value = value.record();
                return self.user_op(now_ms, value, None).map(Ok);
            }
        }
        // Energy in its own branch, after every other job (D5, A15).
        self.energy_op(now_ms)
    }

    /// The RFID record with the change of `job`. Out of line: the list is copied on the stack.
    #[inline(never)]
    fn rfid_op(&self, job: RfidJob) -> Result<(InFlight, Op), Completion> {
        job.apply(&self.rfid, self.rfid_damaged)
            .ok()
            .and_then(|(next, _)| write(&Record::Rfid(next)))
            .map(|op| (InFlight::Rfid(job), op))
            .ok_or(Completion::RfidRefused)
    }

    fn input_token_op(&self, job: InputTokenJob) -> Result<(InFlight, Op), Completion> {
        let op = match &job {
            InputTokenJob::Issue(verifier) => {
                write(&Record::InputToken(verifier.clone())).ok_or(Completion::InputTokenRefused)?
            }
            InputTokenJob::Revoke if !self.input_token.on_flash => {
                return Err(Completion::InputTokenStored)
            }
            InputTokenJob::Revoke => Op::Erase {
                key: RecordKey::InputToken,
            },
        };
        Ok((InFlight::InputToken(job), op))
    }

    /// The energy store due now, if any: the staged reset or import, else the values.
    fn energy_op(&mut self, now_ms: u64) -> Option<Result<(InFlight, Op), Completion>> {
        if self.energy_due_ms()? > now_ms {
            return None;
        }
        let e = &mut self.energy;
        let (record, ticket, listed) = match e.job {
            Some(ticket) => (e.meter.staged(), Some(ticket), e.job_listed),
            None => (e.meter.save_record(), None, self.history.listed),
        };
        // Unreachable: a job is staged in the meter, and a due save has a record.
        let record = record?;
        // The spacing counts saves of the values only: a periodic save due behind a reset or
        // import stays due after it.
        if ticket.is_none() {
            e.due_now = false;
            e.close_due = false;
            e.period_from_ms = Some(now_ms);
            e.last_save_ms = Some(now_ms);
        }
        let Some(op) = write(&Record::Energy(record_of(record))) else {
            // Unreachable: every meter encodes. Fail like a store, without looping.
            return self.energy_done(now_ms, record, ticket, false).map(Err);
        };
        let in_flight = InFlight::Energy {
            record,
            ticket,
            started_ms: now_ms,
            listed,
        };
        Some(Ok((in_flight, op)))
    }

    /// Commissioning when no readable installer maximum runs (absent or unreadable
    /// record, S4): the user record (current mode, permanent limit = the new maximum)
    /// first, then the installer record. The job stays queued until its user record is
    /// stored. Called only when the installer record may be written, so a commissioning that
    /// waits for the image mark writes neither half.
    fn installer_op(
        &mut self,
        now_ms: u64,
        job: InstallerJob,
    ) -> Option<Result<(InFlight, Op), Completion>> {
        // A retry (no ticket) only exists while a decrease runs unsaved, so never here.
        let commissioning = self.installer.accepted_ma < MIN_LIMIT_MA && job.ticket.is_some();
        let refused = job.ticket.map(|ticket| Completion::InstallerRefused {
            ticket,
            max_ma: job.max_ma,
        });
        if commissioning && !job.user_written {
            let value = self.user.as_written(UserSettings {
                mode: self.live_mode(),
                permanent_ma: job.max_ma,
                temporary: None,
            });
            let value = value.record();
            if let Some(started) = self.user_op(now_ms, value, job.ticket) {
                return Some(Ok(started));
            }
            self.installer.job = None;
            return refused.map(Err);
        }
        self.installer.job = None;
        let record = self.limits_record(job.max_ma, job.phases).ok();
        match record.and_then(|r| write(&Record::Installer(r))) {
            Some(op) => Some(Ok((InFlight::Installer { job, commissioning }, op))),
            None => refused.map(Err),
        }
    }

    /// The installer record with the settings of `job` and the rest in force. Staged only after the
    /// image mark.
    fn settings_op(&self, job: SettingsJob) -> Result<(InFlight, Op), Completion> {
        let s = &self.installer;
        self.limits_record(s.accepted_ma, s.phases)
            .ok()
            .and_then(|limits| {
                let value = job.apply(limits);
                let op = write(&Record::Installer(value))?;
                Some((InFlight::Settings { job, value }, op))
            })
            .ok_or(job.refused())
    }

    fn user_op(
        &mut self,
        now_ms: u64,
        value: UserRecord,
        commissioning: Option<InstallerTicket>,
    ) -> Option<(InFlight, Op)> {
        let Some(op) = self.user_write(value) else {
            // Unreachable with settings from a `Charger`; fail without looping.
            self.user.failed = true;
            self.user.retry_at_ms = Some(now_ms.saturating_add(RETRY_MS));
            return None;
        };
        // Should this write fail, going back to the fail-safe values is still to be stored.
        self.user.release_newer();
        let mode = value.settings.mode;
        let normal_at_ms =
            (self.user.mode_changed(mode) && mode.allows_charging()).then_some(now_ms);
        self.user.in_flight = Some(value);
        self.user.retry_at_ms = None;
        self.user.refresh_dirty(now_ms);
        let in_flight = InFlight::User {
            commissioning,
            normal_at_ms,
        };
        Some((in_flight, op))
    }

    fn user_done(
        &mut self,
        now_ms: u64,
        commissioning: Option<InstallerTicket>,
        normal_at_ms: Option<u64>,
        ok: bool,
    ) -> Option<Completion> {
        let u = &mut self.user;
        let written = u.in_flight.take();
        if ok {
            u.stored = written;
            u.failed = false;
            u.retry_at_ms = None;
            if normal_at_ms.is_some() {
                u.last_normal_ms = normal_at_ms;
            }
        } else {
            u.failed = true;
            u.retry_at_ms = Some(now_ms.saturating_add(RETRY_MS));
        }
        u.dirty_since_ms = None;
        u.refresh_dirty(now_ms);
        let Some(ticket) = commissioning else {
            return Some(if ok {
                Completion::UserStored
            } else {
                Completion::UserFailed
            });
        };
        // Commissioning, first half. A job dropped by a factory reset was already reported.
        let job = self
            .installer
            .job
            .as_mut()
            .filter(|j| j.ticket == Some(ticket))?;
        if ok {
            job.user_written = true;
            job.not_before_ms = now_ms;
            None
        } else {
            let max_ma = job.max_ma;
            self.installer.job = None;
            Some(Completion::InstallerRefused { ticket, max_ma })
        }
    }

    fn installer_done(
        &mut self,
        now_ms: u64,
        job: InstallerJob,
        commissioning: bool,
        ok: bool,
    ) -> Completion {
        let s = &mut self.installer;
        let max_ma = job.max_ma;
        let ticket = job.ticket;
        let completion = if ok {
            s.present = true;
            s.accepted_ma = max_ma;
            s.saved = true;
            s.phases = job.phases;
            self.warnings.installer_unreadable = false;
            Completion::InstallerStored {
                ticket,
                max_ma,
                phases: job.phases,
                commissioning,
            }
        } else {
            // Decrease = below the value accepted now (not the stored one), decided with the
            // write result so an earlier completion cannot turn an increase into one. The
            // phase count stays the stored one (D9).
            let phases = s.phases;
            match ticket {
                None => Completion::InstallerUnsaved {
                    ticket,
                    max_ma,
                    phases,
                },
                Some(_) if !commissioning && max_ma < s.accepted_ma => {
                    s.accepted_ma = max_ma;
                    s.saved = false;
                    Completion::InstallerUnsaved {
                        ticket,
                        max_ma,
                        phases,
                    }
                }
                Some(ticket) => Completion::InstallerRefused { ticket, max_ma },
            }
        };
        // Keep retrying the accepted value unless a newer write is queued.
        if !s.saved && s.job.is_none() {
            s.job = Some(InstallerJob {
                ticket: None,
                max_ma: s.accepted_ma,
                phases: s.phases,
                not_before_ms: now_ms.saturating_add(RETRY_MS),
                user_written: false,
            });
        }
        self.user.hold_limits = s.accepted_ma < MIN_LIMIT_MA;
        self.user.refresh_dirty(now_ms);
        completion
    }
}

fn energy_stage_error(e: energy::StageError) -> EnergyStageError {
    match e {
        energy::StageError::Busy => EnergyStageError::Busy,
        energy::StageError::NotImportable => EnergyStageError::NotImportable,
        energy::StageError::SessionChanging => EnergyStageError::SessionChanging,
    }
}
