//! Sans-IO configuration manager (design D1, D4, D6, D8).
//!
//! Ownership: one task (the flash writer) owns the manager. It hands the stored records to
//! [`ConfigManager::load`] at boot, then loops on [`ConfigManager::poll_write`]: a
//! [`Step::Run`] is performed on flash and reported with [`ConfigManager::done`]; a
//! [`Step::Report`] is delivered as is. It polls again after every `done`,
//! `observe_settings`, `stage_*` and `factory_reset` (staged writes are due at once), and
//! at [`ConfigManager::next_deadline_ms`]. One operation is in flight at a time, so records
//! reach flash in the order chosen here. There is no cancellation: an operation in flight
//! completes or fails before the next one starts. A reboot drops everything not yet
//! written; the next `load` sees the flash as it is, and D4 makes every prefix safe.
//!
//! Record formats wait for the image mark (m1-ota D7, [`crate::formats`]): until
//! [`ConfigManager::image_confirmed`], a write that would create a record in a format outside
//! the rollback-safe set stays queued ([`ConfigManager::writes_wait_for_mark`]); it is written
//! once the image is confirmed (poll again after `image_confirmed`), or refused by a factory
//! reset like any queued job. The user record is never deferred: it carries the Off.
//!
//! The manager owns the installer verdict (design D6): the accepted maximum, whether it is
//! saved, and whether a failed write is a decrease. The `m1-api-v1` applier keeps only its
//! generation counter, the commissioning flag and the submit path to the charger, and
//! adopts the [`Completion`] whose [`InstallerTicket`] matches the job its request staged.
//! Every staged installer, system or credentials job ends with exactly one completion,
//! through `done` or a [`Step::Report`]; retries carry no ticket.
use evse_core::charger::{ChargerConfig, Mode, UserSettings, MIN_LIMIT_MA};
use heapless::Deque;

use crate::error::{DecodeError, FieldError};
use crate::formats::{FormatGate, RecordFormat, ROLLBACK_SAFE};
use crate::record::{
    charger_config, current_version, decode_credentials, decode_energy, decode_installer,
    decode_provisioning, decode_system_report, decode_user, encode, encode_version,
    envelope_version, Credentials, EnergyBoot, Provisioning, Record, RecordBytes, RecordKey,
    SystemConfig,
};
use crate::secret::Secret;
use crate::validate::validate_installer;

/// An Off is written at once; a Normal at once, but at most once per this period.
pub const NORMAL_WRITE_PERIOD_MS: u64 = 10_000;
/// A change of limits only is written this long after the first unsaved change.
pub const LIMIT_WRITE_DELAY_MS: u64 = 30_000;
/// Failed user writes, unsaved installer decreases and reset steps are retried after this.
pub const RETRY_MS: u64 = 1_000;
/// Consecutive failures of one reset step after which the reset is reported stalled.
pub const RESET_STALLED_FAILURES: u32 = 3;

/// Factory reset erase order (design D8), after the user record was stored Off: every
/// prefix leaves the unit fresh, or commissioned and claimed, never commissioned and
/// unclaimed.
///
/// The `provisioning` record goes just before the credentials: a reset unit comes back with
/// the default AP password and stays reachable (m1-firmware-integration D8, owner Q1), and
/// credentials stay last so no prefix leaves it unclaimed while commissioned.
pub const RESET_ORDER: [RecordKey; 5] = [
    RecordKey::Installer,
    RecordKey::User,
    RecordKey::System,
    RecordKey::Provisioning,
    RecordKey::Credentials,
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
}

/// Identifies one staged installer job; its completion echoes it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallerTicket(u32);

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
    /// Cleared when a system record is stored.
    pub system_unreadable: bool,
    /// "extra_host_names_dropped": the stored extra host names broke the current rule and
    /// were emptied; cleared when a system record is stored (design D3).
    pub extra_host_names_dropped: bool,
    /// "settings not saved": a user write failed and the latest settings are not stored.
    pub settings_not_saved: bool,
    /// "installer configuration not saved": a decrease runs unsaved and is being retried.
    pub installer_not_saved: bool,
    /// A factory reset step failed [`RESET_STALLED_FAILURES`] times in a row; it is still
    /// retried every [`RETRY_MS`].
    pub reset_stalled: bool,
    /// "ap_password_default": the AP was started with [`DEFAULT_AP_PSK`] (no valid
    /// `provisioning` record at boot). Derived from the boot state, never stored.
    pub ap_password_default: bool,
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
    /// Applies at the next restart.
    SystemStored,
    SystemRefused,
    CredentialsStored,
    CredentialsRefused,
    ProvisioningStored,
    ProvisioningRefused,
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
    /// credentials on an unclaimed unit: a first claim is pending.
    Busy,
    /// A factory reset is running.
    Resetting,
    /// The record this needs (installer v2, three-phase) cannot be written before the image
    /// mark (m2-phases-energy-meter D9). Nothing was queued; the API answers 409
    /// `image_not_confirmed`.
    ImageNotConfirmed,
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

// No allocator in this crate: boxing the system record is not available.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
enum InFlight {
    User {
        value: UserSettings,
        /// Set when this write is the first half of a commissioning.
        commissioning: Option<InstallerTicket>,
        /// Write start, when it changes the mode to Normal (rate limit).
        normal_at_ms: Option<u64>,
    },
    Installer {
        job: InstallerJob,
        commissioning: bool,
        /// The record version written (D9).
        version: u8,
    },
    System(SystemConfig),
    Credentials(Credentials),
    Provisioning(Provisioning),
    ResetOff,
    Erase(RecordKey),
}

impl InFlight {
    fn key(&self) -> RecordKey {
        match self {
            InFlight::User { .. } | InFlight::ResetOff => RecordKey::User,
            InFlight::Installer { .. } => RecordKey::Installer,
            InFlight::System(_) => RecordKey::System,
            InFlight::Credentials(_) => RecordKey::Credentials,
            InFlight::Provisioning(_) => RecordKey::Provisioning,
            InFlight::Erase(k) => *k,
        }
    }
}

/// Value-based user persistence (design D6, review item 3): the reference is a value, so
/// a dropped event or a restarted `settings_rev` cannot hide a change.
#[derive(Clone, Copy, Debug)]
struct UserWriter {
    /// Settings at boot, until the first observation.
    boot: UserSettings,
    observed: Option<UserSettings>,
    /// Last value known complete in flash (on a fresh unit: the boot settings, which an
    /// absent record gives again); `None` when absent or unreadable.
    stored: Option<UserSettings>,
    in_flight: Option<UserSettings>,
    /// The installer maximum is below 6000 mA (absent or unreadable): the charger's clamp
    /// is not the user's choice, so only mode changes are stored, with the stored limits.
    hold_limits: bool,
    /// When the candidate started to differ from the reference.
    dirty_since_ms: Option<u64>,
    /// Start of the last successful write that changed the mode to Normal.
    last_normal_ms: Option<u64>,
    /// After a failure: the next attempt.
    retry_at_ms: Option<u64>,
    failed: bool,
}

impl UserWriter {
    fn reference(&self) -> Option<UserSettings> {
        self.in_flight.or(self.stored)
    }

    /// What would be written now: the observed settings, or with `hold_limits` the
    /// reference limits with the observed mode.
    fn candidate(&self) -> Option<UserSettings> {
        let observed = self.observed?;
        Some(match (self.hold_limits, self.reference()) {
            (true, Some(r)) => UserSettings {
                mode: observed.mode,
                ..r
            },
            _ => observed,
        })
    }

    /// The candidate, if it differs from the reference.
    fn pending(&self) -> Option<UserSettings> {
        self.candidate().filter(|c| self.reference() != Some(*c))
    }

    fn mode_changed(&self, value: &UserSettings) -> bool {
        self.reference().is_none_or(|r| r.mode != value.mode)
    }

    /// Off: at once. Normal: at once, at most once per 10000 ms. Limits only: 30000 ms
    /// after the first unsaved change. After a failure: [`RETRY_MS`] after it, but never
    /// before the Normal floor.
    fn due_ms(&self) -> Option<u64> {
        let value = self.pending()?;
        let since = self.dirty_since_ms.unwrap_or(0);
        let mode_changed = self.mode_changed(&value);
        let base = if mode_changed {
            since
        } else {
            since.saturating_add(LIMIT_WRITE_DELAY_MS)
        };
        let floor = match (mode_changed, value.mode, self.last_normal_ms) {
            (true, Mode::Normal, Some(t)) => t.saturating_add(NORMAL_WRITE_PERIOD_MS),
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
    /// The stored record is version 1, which predates the phase count (D9).
    phases_defaulted: bool,
    job: Option<InstallerJob>,
    next_ticket: u32,
}

#[derive(Clone, Copy, Debug)]
struct Reset {
    /// The user record to store first (mode Off); `None` once stored.
    off: Option<UserSettings>,
    /// Index into [`RESET_ORDER`] of the next erase.
    next: usize,
    not_before_ms: u64,
    /// Consecutive failures of the current step.
    failures: u32,
}

impl Reset {
    fn finished(&self) -> bool {
        self.off.is_none() && self.next >= RESET_ORDER.len()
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
}

/// See the module documentation. `Debug` shows no secret (`SystemConfig` and `Credentials`
/// redact theirs).
#[derive(Debug)]
pub struct ConfigManager {
    statuses: [RecordStatus; 6],
    /// The saved meter at boot (D4); the jobs that save it come with the meter.
    energy: EnergyBoot,
    installer: InstallerState,
    user: UserWriter,
    system: SystemConfig,
    credentials: Option<Credentials>,
    /// The provisioning AP password; erased by a factory reset (before the credentials).
    provisioning: Option<Provisioning>,
    /// The AP password in force since `load`: the stored one, else the default. Fixed at boot, so
    /// the AP and the `ap_password_default` warning (derived from it) cannot disagree.
    ap_psk_at_boot: Secret<63>,
    pin: PinStatus,
    warnings: Warnings,
    system_job: Option<SystemConfig>,
    credentials_job: Option<Credentials>,
    provisioning_job: Option<Provisioning>,
    in_flight: Option<InFlight>,
    reset: Option<Reset>,
    /// Completions of jobs dropped by a factory reset: at most one per record kind.
    reports: Deque<Completion, 4>,
    /// Which version each record may be written in before the image mark (m1-ota D7).
    formats: FormatGate,
}

pub(crate) fn status_index(key: RecordKey) -> usize {
    match key {
        RecordKey::User => 0,
        RecordKey::Installer => 1,
        RecordKey::System => 2,
        RecordKey::Credentials => 3,
        RecordKey::Provisioning => 4,
        RecordKey::Energy => 5,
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

fn write(record: &Record, version: u8) -> Option<Op> {
    let bytes = encode_version(record, version).ok()?;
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
        let user = find(RecordKey::User).map(decode_user);
        let installer = find(RecordKey::Installer).map(decode_installer);
        let system = find(RecordKey::System).map(decode_system_report);
        let credentials = find(RecordKey::Credentials).map(decode_credentials);
        // Unreadable reads as absent; the status tells the firmware to log a warning.
        let provisioning = find(RecordKey::Provisioning).map(decode_provisioning);
        let energy = find(RecordKey::Energy).map(decode_energy);
        let statuses = [
            status_of(&user),
            status_of(&installer),
            status_of(&system),
            status_of(&credentials),
            status_of(&provisioning),
            status_of(&energy),
        ];
        let mut formats = FormatGate::new(ROLLBACK_SAFE);
        for (key, status) in RecordKey::ALL.into_iter().zip(statuses) {
            let version = find(key).and_then(envelope_version);
            if let (RecordStatus::Loaded, Some(v)) = (status, version) {
                formats.found(key, v);
            }
        }

        let present = installer.is_some();
        let (accepted_ma, phases, phases_defaulted) = match &installer {
            Some(Ok(i)) => (i.max_current_ma(), i.phases(), i.phases_defaulted()),
            _ => (0, 1, false),
        };
        let (boot, stored_user, user_lost) = match (user, present) {
            (Some(Ok(u)), _) => (u, Some(u), false),
            // Fresh: Normal; the limit follows the installer maximum (0, so 6000 mA). An
            // absent record gives these settings again, so there is nothing to write.
            (None, false) => {
                let fresh = fail_safe_user(Mode::Normal);
                (fresh, Some(fresh), false)
            }
            // Absent and unreadable are indistinguishable after a fault: Off.
            _ => (fail_safe_user(Mode::Off), None, true),
        };
        let pin = match (&credentials, present) {
            (Some(Ok(_)), _) => PinStatus::Claimed,
            (None, false) => PinStatus::Unclaimed,
            _ => PinStatus::RecoveryRequired,
        };
        let warnings = Warnings {
            installer_unreadable: matches!(installer, Some(Err(_))),
            user_settings_lost: user_lost,
            system_unreadable: matches!(system, Some(Err(_))),
            extra_host_names_dropped: matches!(
                &system,
                Some(Ok(s)) if s.extra_host_names_dropped
            ),
            ..Warnings::default()
        };
        ConfigManager {
            statuses,
            energy: EnergyBoot::from_decoded(energy),
            installer: InstallerState {
                present,
                accepted_ma,
                saved: true,
                phases,
                phases_defaulted,
                job: None,
                next_ticket: 0,
            },
            user: UserWriter {
                boot,
                observed: None,
                stored: stored_user,
                in_flight: None,
                hold_limits: accepted_ma < MIN_LIMIT_MA,
                dirty_since_ms: None,
                last_normal_ms: None,
                retry_at_ms: None,
                failed: false,
            },
            system: match system {
                Some(Ok(s)) => s.config,
                _ => SystemConfig::fail_safe(device_id),
            },
            credentials: credentials.and_then(Result::ok),
            ap_psk_at_boot: match &provisioning {
                Some(Ok(p)) => p.ap_psk.clone(),
                _ => default_ap_psk(),
            },
            provisioning: provisioning.and_then(Result::ok),
            pin,
            warnings,
            system_job: None,
            credentials_job: None,
            provisioning_job: None,
            in_flight: None,
            reset: None,
            reports: Deque::new(),
            formats,
        }
    }

    /// Replace the rollback-safe set (default [`ROLLBACK_SAFE`]); for tests of the m1-ota D7
    /// rule with a fake new kind or version.
    pub fn with_rollback_safe(mut self, rollback_safe: &'static [RecordFormat]) -> ConfigManager {
        self.formats = self.formats.with_rollback_safe(rollback_safe);
        self
    }

    /// The running image is marked valid, or cannot be rolled back (m1-ota D7): records may
    /// be written in this image's formats from now on, and deferred writes become due. Call
    /// `poll_write` after it. Idempotent.
    pub fn image_confirmed(&mut self) {
        self.formats.confirm();
    }

    pub fn is_image_confirmed(&self) -> bool {
        self.formats.is_confirmed()
    }

    /// A staged job waits for the image mark (m1-ota D7): its record would be created in a
    /// format the previous image cannot read. It stays queued (a new one for the same record
    /// is `Busy`) and is written after [`ConfigManager::image_confirmed`].
    pub fn writes_wait_for_mark(&self) -> bool {
        let waits = |queued: bool, key| queued && self.write_version(key).is_none();
        self.installer
            .job
            .is_some_and(|j| self.job_version(&j).is_none())
            || waits(self.credentials_job.is_some(), RecordKey::Credentials)
            || waits(self.system_job.is_some(), RecordKey::System)
            || waits(self.provisioning_job.is_some(), RecordKey::Provisioning)
    }

    /// The version to write `key` in now; `None`: wait for the image mark.
    fn write_version(&self, key: RecordKey) -> Option<u8> {
        self.formats.write_version(key, current_version(key))
    }

    /// The installer record's version depends on the job (D9): v2 when the gate allows it,
    /// otherwise v1 for a single phase (rewritten in the version read, or created in a
    /// rollback-safe format). `None`: wait for the image mark.
    fn installer_version(&self, phases: u8) -> Option<u8> {
        let key = RecordKey::Installer;
        let current = current_version(key);
        if self.formats.may_write(key, current) {
            Some(current)
        } else {
            (phases == 1 && self.formats.may_write(key, 1)).then_some(1)
        }
    }

    /// The version a queued installer job is written in. The retry of an unsaved decrease (no
    /// ticket) carries the stored phase count, so it keeps the stored provenance: over a v1
    /// record it is written in v1 again, and the phase count stays defaulted (D9: only a PUT
    /// writes an explicit one).
    fn job_version(&self, job: &InstallerJob) -> Option<u8> {
        let keep_v1 = job.ticket.is_none() && self.installer.phases_defaulted && job.phases == 1;
        if keep_v1 && self.formats.may_write(RecordKey::Installer, 1) {
            return Some(1);
        }
        self.installer_version(job.phases)
    }

    /// The user record is never deferred: it carries the Off (m1-config D6), and a deferred
    /// Off would let a stored Normal resume after a restart. Before the mark it is written in
    /// the version it was read in when the image can, else in this image's version: one the
    /// previous image cannot read comes back "unreadable" there, which starts Off (m1-config
    /// D4). `ROLLBACK_SAFE` must list it anyway (const assert in `formats`).
    fn user_write(&self, value: UserSettings) -> Option<Op> {
        let record = Record::User(value);
        let version = self
            .write_version(RecordKey::User)
            .unwrap_or(current_version(RecordKey::User));
        write(&record, version).or_else(|| write(&record, current_version(RecordKey::User)))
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

    /// How the record was found by `load`; not updated by later writes.
    /// The meter saved before this boot (D4): zeros when absent or unreadable.
    pub fn boot_energy(&self) -> EnergyBoot {
        self.energy
    }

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

    /// The stored installer record is version 1, which predates the phase count: the phase
    /// count reads as 1 and the installer is asked to confirm it (D9). Stays true after a
    /// single-phase write before the image mark, which is stored in v1 again.
    pub fn installer_phases_defaulted(&self) -> bool {
        self.installer.phases_defaulted
    }

    /// A user-settings write is in flight, or a change of mode is due (an Off always, a
    /// Normal once its rate limit allows). The restart wait of firmware-integration D5
    /// uses it: an Off acknowledged to a client must reach flash before Nova restarts, or
    /// the stored Normal would resume after the dwell. A change of limits only (inside its
    /// 30 s window) is not counted: every cap bounds it, as on a power cut. A write that
    /// keeps failing stays due; the caller bounds its wait.
    pub fn user_write_due(&self, now_ms: u64) -> bool {
        if self.user.in_flight.is_some() || self.reset.is_some_and(|r| r.off.is_some()) {
            return true;
        }
        let Some(value) = self.user.pending() else {
            return false;
        };
        self.user.mode_changed(&value)
            && (value.mode == Mode::Off || self.user.due_ms().is_some_and(|t| t <= now_ms))
    }

    /// A factory reset was started: the API refuses user commands until the restart.
    pub fn is_resetting(&self) -> bool {
        self.reset.is_some()
    }

    pub fn warnings(&self) -> Warnings {
        Warnings {
            settings_not_saved: self.user.failed,
            installer_not_saved: !self.installer.saved,
            reset_stalled: self
                .reset
                .is_some_and(|r| r.failures >= RESET_STALLED_FAILURES),
            ap_password_default: self.ap_password_default_in_force(),
            ..self.warnings
        }
    }

    // ---- inputs ----

    /// The charger's live settings (`state().settings`), at any rate: a user write is
    /// staged when they differ in value from the last stored or in-flight settings.
    pub fn observe_settings(&mut self, now_ms: u64, settings: &UserSettings) {
        if self.reset.is_some() {
            return;
        }
        self.user.observed = Some(*settings);
        self.user.refresh_dirty(now_ms);
    }

    /// Validate and stage an installer maximum and phase count: persist, then apply (design
    /// D4, D6). The returned ticket comes back in the job's completion. Replaces a queued
    /// retry; refused while another staged installer job is queued or in flight. Whether the
    /// write is a commissioning is decided when it starts.
    ///
    /// A phase count that needs installer v2 while v2 cannot be written yet (before the image
    /// mark, over a v1, absent or unreadable record) is refused with
    /// [`StageError::ImageNotConfirmed`] and never queued: a queued job would hold back a
    /// decrease until the mark (D9, safety review B1). The gate only opens later in a boot
    /// (a factory reset's erase drops every job), so a staged job always has a version.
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
        let installer = validate_installer(max_ma, phases).map_err(StageError::Invalid)?;
        if phases != 1 && self.installer_version(phases).is_none() {
            return Err(StageError::ImageNotConfirmed);
        }
        let max_ma = installer.max_current_ma();
        let ticketed_in_flight = match &self.in_flight {
            Some(InFlight::Installer { job, .. }) => job.ticket.is_some(),
            Some(InFlight::User { commissioning, .. }) => commissioning.is_some(),
            _ => false,
        };
        if ticketed_in_flight || self.installer.job.is_some_and(|j| j.ticket.is_some()) {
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

    /// Start a factory reset (design D8). The caller has applied mode Off (and refuses user
    /// commands while [`ConfigManager::is_resetting`]); the manager stores the user record
    /// with mode Off, then erases the records in [`RESET_ORDER`], each step retried until it
    /// succeeds, never skipped. Queued jobs end with a refused completion (a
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
            self.system_job.take().map(|_| Completion::SystemRefused),
            self.credentials_job
                .take()
                .map(|_| Completion::CredentialsRefused),
            self.provisioning_job
                .take()
                .map(|_| Completion::ProvisioningRefused),
        ];
        for c in dropped.into_iter().flatten() {
            // Cannot fail: one job per kind, and staging is refused from now on.
            let _ = self.reports.push_back(c);
        }
        let live = self.user.observed.unwrap_or(self.user.boot);
        self.user.observed = None;
        self.user.dirty_since_ms = None;
        self.user.retry_at_ms = None;
        self.reset = Some(Reset {
            off: Some(UserSettings {
                mode: Mode::Off,
                ..live
            }),
            next: 0,
            not_before_ms: now_ms,
            failures: 0,
        });
    }

    pub fn reset_complete(&self) -> bool {
        self.in_flight.is_none()
            && self.reports.is_empty()
            && self.reset.is_some_and(|r| r.finished())
    }

    // ---- flash writer loop ----

    /// The next step, if one is due. Reports first; then, when nothing is in flight, by
    /// priority: reset steps, a change to Off, installer, credentials, system, other user
    /// settings (rate-limited by class).
    pub fn poll_write(&mut self, now_ms: u64) -> Option<Step> {
        if let Some(c) = self.reports.pop_front() {
            return Some(Step::Report(c));
        }
        if self.in_flight.is_some() {
            return None;
        }
        match self.next_op(now_ms)? {
            Ok((in_flight, op)) => {
                self.in_flight = Some(in_flight);
                Some(Step::Run(op))
            }
            Err(c) => Some(Step::Report(c)),
        }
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
        let due = |queued: bool, key| queued && self.write_version(key).is_some();
        if due(self.credentials_job.is_some(), RecordKey::Credentials)
            || due(self.system_job.is_some(), RecordKey::System)
            || due(self.provisioning_job.is_some(), RecordKey::Provisioning)
        {
            return Some(0);
        }
        let installer = self
            .installer
            .job
            .filter(|j| self.job_version(j).is_some())
            .map(|j| j.not_before_ms);
        [installer, self.user.due_ms()].into_iter().flatten().min()
    }

    /// The result of the operation in flight. `key` is a consistency check: a key that
    /// is not the one in flight is ignored and returns `None`.
    pub fn done(&mut self, now_ms: u64, key: RecordKey, ok: bool) -> Option<Completion> {
        if self.in_flight.as_ref().map(InFlight::key) != Some(key) {
            return None;
        }
        match self.in_flight.take()? {
            InFlight::User {
                value,
                commissioning,
                normal_at_ms,
            } => self.user_done(now_ms, value, commissioning, normal_at_ms, ok),
            InFlight::Installer {
                job,
                commissioning,
                version,
            } => Some(self.installer_done(now_ms, job, commissioning, version, ok)),
            InFlight::System(s) => Some(if ok {
                self.system = s;
                self.warnings.system_unreadable = false;
                self.warnings.extra_host_names_dropped = false;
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
                    self.formats.erased(k);
                }
                r.step_done(now_ms, ok);
                ok.then_some(Completion::Erased(k))
            }
        }
    }

    /// The next operation, or the completion of a job that cannot be encoded (unreachable:
    /// every job was validated when staged).
    fn next_op(&mut self, now_ms: u64) -> Option<Result<(InFlight, Op), Completion>> {
        if let Some(r) = self.reset {
            if r.not_before_ms > now_ms {
                return None;
            }
            if let Some(off) = r.off {
                // The live settings always encode; the fail-safe keeps the reset moving if not.
                let op = self
                    .user_write(off)
                    .or_else(|| self.user_write(fail_safe_user(Mode::Off)))?;
                return Some(Ok((InFlight::ResetOff, op)));
            }
            let key = *RESET_ORDER.get(r.next)?;
            return Some(Ok((InFlight::Erase(key), Op::Erase { key })));
        }
        // A due change to Off goes before every other job, so at most the operation in
        // flight delays it (design D6). Commissioning needs no exception: an Off stored
        // between its halves keeps the commissioning limits, and a cut there leaves fresh.
        if let Some(off) = self.user.pending().filter(|v| v.mode == Mode::Off) {
            let due = self.user.due_ms().is_some_and(|t| t <= now_ms);
            if due && self.user.mode_changed(&off) {
                return self.user_op(now_ms, off, None).map(Ok);
            }
        }
        // Jobs whose record waits for the image mark (m1-ota D7) stay queued. The installer
        // version depends on the job's phase count (D9).
        if let Some(job) = self.installer.job.filter(|j| j.not_before_ms <= now_ms) {
            if let Some(version) = self.job_version(&job) {
                return self.installer_op(now_ms, job, version);
            }
        }
        if let Some(version) = self.write_version(RecordKey::Credentials) {
            if let Some(c) = self.credentials_job.take() {
                return Some(match write(&Record::Credentials(c.clone()), version) {
                    Some(op) => Ok((InFlight::Credentials(c), op)),
                    None => Err(Completion::CredentialsRefused),
                });
            }
        }
        if let Some(version) = self.write_version(RecordKey::System) {
            if let Some(s) = self.system_job.take() {
                return Some(match write(&Record::System(s.clone()), version) {
                    Some(op) => Ok((InFlight::System(s), op)),
                    None => Err(Completion::SystemRefused),
                });
            }
        }
        if let Some(version) = self.write_version(RecordKey::Provisioning) {
            if let Some(p) = self.provisioning_job.take() {
                return Some(match write(&Record::Provisioning(p.clone()), version) {
                    Some(op) => Ok((InFlight::Provisioning(p), op)),
                    None => Err(Completion::ProvisioningRefused),
                });
            }
        }
        let value = self.user.pending()?;
        if self.user.due_ms()? > now_ms {
            return None;
        }
        self.user_op(now_ms, value, None).map(Ok)
    }

    /// Commissioning when no readable installer maximum runs (absent or unreadable
    /// record, S4): the user record (current mode, permanent limit = the new maximum)
    /// first, then the installer record. The job stays queued until its user record is
    /// stored. Called only when the installer record may be written (`version`), so a
    /// commissioning that waits for the image mark writes neither half.
    fn installer_op(
        &mut self,
        now_ms: u64,
        job: InstallerJob,
        version: u8,
    ) -> Option<Result<(InFlight, Op), Completion>> {
        // A retry (no ticket) only exists while a decrease runs unsaved, so never here.
        let commissioning = self.installer.accepted_ma < MIN_LIMIT_MA && job.ticket.is_some();
        let refused = job.ticket.map(|ticket| Completion::InstallerRefused {
            ticket,
            max_ma: job.max_ma,
        });
        if commissioning && !job.user_written {
            let value = UserSettings {
                mode: self.user.observed.unwrap_or(self.user.boot).mode,
                permanent_ma: job.max_ma,
                temporary: None,
            };
            if let Some(started) = self.user_op(now_ms, value, job.ticket) {
                return Some(Ok(started));
            }
            self.installer.job = None;
            return refused.map(Err);
        }
        self.installer.job = None;
        let op = validate_installer(job.max_ma, job.phases)
            .ok()
            .and_then(|i| write(&Record::Installer(i), version));
        match op {
            Some(op) => Some(Ok((
                InFlight::Installer {
                    job,
                    commissioning,
                    version,
                },
                op,
            ))),
            None => refused.map(Err),
        }
    }

    fn user_op(
        &mut self,
        now_ms: u64,
        value: UserSettings,
        commissioning: Option<InstallerTicket>,
    ) -> Option<(InFlight, Op)> {
        let Some(op) = self.user_write(value) else {
            // Unreachable with settings from a `Charger`; fail without looping.
            self.user.failed = true;
            self.user.retry_at_ms = Some(now_ms.saturating_add(RETRY_MS));
            return None;
        };
        let normal_at_ms =
            (self.user.mode_changed(&value) && value.mode == Mode::Normal).then_some(now_ms);
        self.user.in_flight = Some(value);
        self.user.retry_at_ms = None;
        self.user.refresh_dirty(now_ms);
        let in_flight = InFlight::User {
            value,
            commissioning,
            normal_at_ms,
        };
        Some((in_flight, op))
    }

    fn user_done(
        &mut self,
        now_ms: u64,
        value: UserSettings,
        commissioning: Option<InstallerTicket>,
        normal_at_ms: Option<u64>,
        ok: bool,
    ) -> Option<Completion> {
        let u = &mut self.user;
        u.in_flight = None;
        if ok {
            u.stored = Some(value);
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
        version: u8,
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
            s.phases_defaulted = version == 1;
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
