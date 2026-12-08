//! Sans-IO configuration manager (design D1, D4, D6, D8).
//!
//! Ownership: one task (the flash writer) owns the manager. It hands the stored records to
//! [`ConfigManager::load`] at boot, then loops: [`ConfigManager::poll_write`] → perform the
//! write or erase → [`ConfigManager::done`]. It calls `poll_write` again after every
//! `done`, `observe_settings`, `stage_*` and `factory_reset` (staged writes are due at
//! once), and at [`ConfigManager::next_deadline_ms`]. One operation is in flight at a
//! time, so records reach flash in the order chosen here. There is no cancellation: an
//! operation in flight completes or fails before the next one starts. A reboot drops
//! everything not yet written; the next `load` sees the flash as it is, and D4 makes every
//! prefix safe.
//!
//! The installer applier of `m1-api-v1` owns the generation counter, the commissioning
//! flag and the single submit path to the charger: the manager reports what was stored
//! ([`Completion`]) and the applier applies it. The manager keeps its own copy of the
//! accepted installer maximum to tell a decrease, compared when the write result is
//! known; the applier updates its copy in the same serialised flow, so they agree.
use evse_core::charger::{ChargerConfig, Mode, UserSettings, MIN_LIMIT_MA};

use crate::error::{DecodeError, FieldError};
use crate::record::{
    charger_config, decode_credentials, decode_installer, decode_system, decode_user, encode,
    Credentials, Record, RecordBytes, RecordKey, SystemConfig,
};
use crate::validate::validate_installer_max;

/// An Off is written at once; a Normal at once, but at most once per this period.
pub const NORMAL_WRITE_PERIOD_MS: u64 = 10_000;
/// A change of limits only is written this long after the first unsaved change.
pub const LIMIT_WRITE_DELAY_MS: u64 = 30_000;
/// Failed user writes, unsaved installer decreases and reset erases are retried after this.
pub const RETRY_MS: u64 = 1_000;

/// Factory reset erase order (design D8): every prefix leaves the unit fresh, or
/// commissioned and claimed, never commissioned and unclaimed.
pub const RESET_ORDER: [RecordKey; 4] = [
    RecordKey::Installer,
    RecordKey::User,
    RecordKey::System,
    RecordKey::Credentials,
];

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
    /// "settings not saved": a user write failed and the latest settings are not stored.
    pub settings_not_saved: bool,
    /// "installer configuration not saved": a decrease runs unsaved and is being retried.
    pub installer_not_saved: bool,
}

/// Result of a completed operation, for the applier and the API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    UserStored,
    /// Retried after [`RETRY_MS`] with the latest settings.
    UserFailed,
    /// Apply `max_ma` now. Commissioning: then `SetPermanentLimit { limit_ma: max_ma }` in
    /// the same core message (design D4). `retry`: an unsaved decrease is now saved.
    InstallerStored {
        max_ma: u32,
        commissioning: bool,
        retry: bool,
    },
    /// A decrease (below the accepted value) whose write failed: apply it now anyway; the
    /// latest accepted value is retried every [`RETRY_MS`] (design D6 exception).
    InstallerUnsaved {
        max_ma: u32,
    },
    /// The write failed: nothing applies; report a storage error.
    InstallerRefused {
        max_ma: u32,
    },
    /// Applies at the next restart.
    SystemStored,
    SystemRefused,
    CredentialsStored,
    CredentialsRefused,
    Erased(RecordKey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    Invalid(FieldError),
    /// Credentials cannot be set while recovery is required.
    RecoveryRequired,
    /// A factory reset is running.
    Resetting,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InstallerKind {
    /// No installer record present: the user record first, then the installer record.
    Commissioning {
        user_written: bool,
    },
    Change,
    /// Rewrite the accepted, unsaved decrease.
    Retry,
}

#[derive(Clone, Copy, Debug)]
struct InstallerJob {
    max_ma: u32,
    kind: InstallerKind,
    not_before_ms: u64,
}

#[derive(Clone, Debug)]
enum InFlight {
    User {
        value: UserSettings,
        /// The commissioning maximum this write is the first half of.
        commissioning: Option<u32>,
        /// Write start, when it changes the mode to Normal (rate limit).
        normal_at_ms: Option<u64>,
    },
    Installer(InstallerJob),
    System(SystemConfig),
    Credentials(Credentials),
    Erase(RecordKey),
}

impl InFlight {
    fn key(&self) -> RecordKey {
        match self {
            InFlight::User { .. } => RecordKey::User,
            InFlight::Installer(_) => RecordKey::Installer,
            InFlight::System(_) => RecordKey::System,
            InFlight::Credentials(_) => RecordKey::Credentials,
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
    /// Last value known complete in flash; `None` when absent or unreadable.
    stored: Option<UserSettings>,
    in_flight: Option<UserSettings>,
    /// When the observed value started to differ from the reference.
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

    /// The observed settings, if they differ from the reference.
    fn pending(&self) -> Option<UserSettings> {
        self.observed.filter(|o| self.reference() != Some(*o))
    }

    fn mode_changed(&self, value: &UserSettings) -> bool {
        self.reference().is_none_or(|r| r.mode != value.mode)
    }

    /// Off: at once. Normal: at once, at most once per 10000 ms. Limits only: 30000 ms
    /// after the first unsaved change. After a failure: [`RETRY_MS`] after it.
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

    fn refresh_dirty(&mut self, now_ms: u64) {
        if self.pending().is_none() {
            self.dirty_since_ms = None;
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
    /// the record is absent or unreadable.
    accepted_ma: u32,
    saved: bool,
    job: Option<InstallerJob>,
}

#[derive(Clone, Copy, Debug)]
struct Reset {
    /// Index into [`RESET_ORDER`] of the next erase.
    next: usize,
    not_before_ms: u64,
}

/// See the module documentation. `Debug` shows no secret (`SystemConfig` and `Credentials`
/// redact theirs).
#[derive(Debug)]
pub struct ConfigManager {
    statuses: [RecordStatus; 4],
    installer: InstallerState,
    user: UserWriter,
    system: SystemConfig,
    credentials: Option<Credentials>,
    pin: PinStatus,
    warnings: Warnings,
    system_job: Option<SystemConfig>,
    credentials_job: Option<Credentials>,
    in_flight: Option<InFlight>,
    reset: Option<Reset>,
}

fn status_index(key: RecordKey) -> usize {
    match key {
        RecordKey::User => 0,
        RecordKey::Installer => 1,
        RecordKey::System => 2,
        RecordKey::Credentials => 3,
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

impl ConfigManager {
    /// Boot from the stored records (design D4). "Present" means the key is listed,
    /// readable or not; a key listed twice: the last entry wins. `device_id` is the last
    /// 3 MAC bytes, for the fail-safe hostname.
    pub fn load(stored: &[(RecordKey, &[u8])], device_id: [u8; 3]) -> ConfigManager {
        let find = |key: RecordKey| stored.iter().rev().find(|(k, _)| *k == key).map(|e| e.1);
        let user = find(RecordKey::User).map(decode_user);
        let installer = find(RecordKey::Installer).map(decode_installer);
        let system = find(RecordKey::System).map(decode_system);
        let credentials = find(RecordKey::Credentials).map(decode_credentials);
        let statuses = [
            status_of(&user),
            status_of(&installer),
            status_of(&system),
            status_of(&credentials),
        ];

        let present = installer.is_some();
        let accepted_ma = match &installer {
            Some(Ok(i)) => i.max_current_ma(),
            _ => 0,
        };
        let (boot, stored_user, user_lost) = match (user, present) {
            (Some(Ok(u)), _) => (u, Some(u), false),
            // Fresh: Normal; the limit follows the installer maximum (0, so 6000 mA).
            (None, false) => (fail_safe_user(Mode::Normal), None, false),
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
            ..Warnings::default()
        };
        ConfigManager {
            statuses,
            installer: InstallerState {
                present,
                accepted_ma,
                saved: true,
                job: None,
            },
            user: UserWriter {
                boot,
                observed: None,
                stored: stored_user,
                in_flight: None,
                dirty_since_ms: None,
                last_normal_ms: None,
                retry_at_ms: None,
                failed: false,
            },
            system: match system {
                Some(Ok(s)) => s,
                _ => SystemConfig::fail_safe(device_id),
            },
            credentials: credentials.and_then(Result::ok),
            pin,
            warnings,
            system_job: None,
            credentials_job: None,
            in_flight: None,
            reset: None,
        }
    }

    // ---- boot results and status ----

    /// For `Charger::new`: the accepted installer maximum (0 when the record is absent or
    /// unreadable, which closes the gate "installer configuration invalid") and the
    /// stored voltage; every other link setting at its default.
    pub fn charger_config(&self) -> ChargerConfig {
        let installer = validate_installer_max(self.installer.accepted_ma).ok();
        charger_config(installer.as_ref(), &self.system)
    }

    /// For `Charger::new`: the stored user settings, or the D4 fail-safe.
    pub fn boot_settings(&self) -> UserSettings {
        self.user.boot
    }

    pub fn status(&self, key: RecordKey) -> RecordStatus {
        self.statuses[status_index(key)]
    }

    /// The stored system settings: what applies at the next restart.
    pub fn system(&self) -> &SystemConfig {
        &self.system
    }

    pub fn credentials(&self) -> Option<&Credentials> {
        self.credentials.as_ref()
    }

    pub fn pin_status(&self) -> PinStatus {
        self.pin
    }

    /// An installer record is present, readable or not.
    pub fn is_commissioned(&self) -> bool {
        self.installer.present
    }

    /// The installer maximum accepted and running (stored, or an unsaved decrease).
    pub fn accepted_installer_max_ma(&self) -> u32 {
        self.installer.accepted_ma
    }

    pub fn warnings(&self) -> Warnings {
        Warnings {
            settings_not_saved: self.user.failed && self.user.pending().is_some(),
            installer_not_saved: !self.installer.saved,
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

    /// Validate and stage an installer maximum: persist, then apply (design D4, D6). On a
    /// unit without installer record this is commissioning. Replaces any queued installer
    /// write, a retry included; a write in flight completes first.
    pub fn stage_installer(&mut self, now_ms: u64, max_ma: u32) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        let max_ma = validate_installer_max(max_ma)
            .map_err(StageError::Invalid)?
            .max_current_ma();
        let kind = if self.installer.present {
            InstallerKind::Change
        } else {
            InstallerKind::Commissioning {
                user_written: false,
            }
        };
        self.installer.job = Some(InstallerJob {
            max_ma,
            kind,
            not_before_ms: now_ms,
        });
        Ok(())
    }

    /// Stage system settings: persist; they apply at the next restart.
    pub fn stage_system(&mut self, system: SystemConfig) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        // The fields are public: validate now, so a refusal is reported at staging time.
        encode(&Record::System(system.clone())).map_err(StageError::Invalid)?;
        self.system_job = Some(system);
        Ok(())
    }

    /// Stage credentials: persist, then the PIN status becomes claimed. Refused while
    /// recovery is required (spec "Lost credentials never reopen the claim").
    /// Authorisation is the API's job.
    pub fn stage_credentials(&mut self, credentials: Credentials) -> Result<(), StageError> {
        if self.reset.is_some() {
            return Err(StageError::Resetting);
        }
        if self.pin == PinStatus::RecoveryRequired {
            return Err(StageError::RecoveryRequired);
        }
        encode(&Record::Credentials(credentials.clone())).map_err(StageError::Invalid)?;
        self.credentials_job = Some(credentials);
        Ok(())
    }

    /// Start a factory reset (design D8): queued writes are dropped, later inputs are
    /// ignored, and the records are erased in [`RESET_ORDER`], each erase retried until it
    /// succeeds, never skipped. The caller has paused charging, and restarts Nova once
    /// [`ConfigManager::reset_complete`] holds.
    pub fn factory_reset(&mut self, now_ms: u64) {
        self.installer.job = None;
        self.system_job = None;
        self.credentials_job = None;
        self.user.observed = None;
        self.user.dirty_since_ms = None;
        self.user.retry_at_ms = None;
        self.reset.get_or_insert(Reset {
            next: 0,
            not_before_ms: now_ms,
        });
    }

    pub fn reset_complete(&self) -> bool {
        self.in_flight.is_none() && self.reset.is_some_and(|r| r.next >= RESET_ORDER.len())
    }

    // ---- flash writer loop ----

    /// The next operation, if one is due and none is in flight. Priority: reset erases,
    /// installer, credentials, system, then user settings (rate-limited by class).
    pub fn poll_write(&mut self, now_ms: u64) -> Option<Op> {
        if self.in_flight.is_some() {
            return None;
        }
        let (in_flight, op) = self.next_op(now_ms)?;
        self.in_flight = Some(in_flight);
        Some(op)
    }

    /// When `poll_write` must be called next, absent other input (`None` while an
    /// operation is in flight: call it after `done`).
    pub fn next_deadline_ms(&self) -> Option<u64> {
        if self.in_flight.is_some() {
            return None;
        }
        if let Some(r) = self.reset {
            return (r.next < RESET_ORDER.len()).then_some(r.not_before_ms);
        }
        if self.credentials_job.is_some() || self.system_job.is_some() {
            return Some(0);
        }
        let installer = self.installer.job.map(|j| j.not_before_ms);
        [installer, self.user.due_ms()].into_iter().flatten().min()
    }

    /// The result of the operation in flight. A key that is not in flight is ignored.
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
            InFlight::Installer(job) => Some(self.installer_done(now_ms, job, ok)),
            InFlight::System(s) => Some(if ok {
                self.system = s;
                self.warnings.system_unreadable = false;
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
            InFlight::Erase(k) => {
                let r = self.reset.as_mut()?;
                if ok {
                    r.next = r.next.saturating_add(1);
                    r.not_before_ms = now_ms;
                    Some(Completion::Erased(k))
                } else {
                    r.not_before_ms = now_ms.saturating_add(RETRY_MS);
                    None
                }
            }
        }
    }

    fn next_op(&mut self, now_ms: u64) -> Option<(InFlight, Op)> {
        if let Some(r) = self.reset {
            let key = *RESET_ORDER.get(r.next)?;
            return (r.not_before_ms <= now_ms)
                .then_some((InFlight::Erase(key), Op::Erase { key }));
        }
        if let Some(job) = self.installer.job.filter(|j| j.not_before_ms <= now_ms) {
            if matches!(
                job.kind,
                InstallerKind::Commissioning {
                    user_written: false
                }
            ) {
                // The job stays queued until its user record is stored.
                let value = UserSettings {
                    mode: self.user.observed.unwrap_or(self.user.boot).mode,
                    permanent_ma: job.max_ma,
                    temporary: None,
                };
                return self.user_op(now_ms, value, Some(job.max_ma));
            }
            self.installer.job = None;
            let installer = validate_installer_max(job.max_ma).ok()?;
            let bytes = encode(&Record::Installer(installer)).ok()?;
            let key = RecordKey::Installer;
            return Some((InFlight::Installer(job), Op::Write { key, bytes }));
        }
        if let Some(c) = self.credentials_job.take() {
            let bytes = encode(&Record::Credentials(c.clone())).ok()?;
            let key = RecordKey::Credentials;
            return Some((InFlight::Credentials(c), Op::Write { key, bytes }));
        }
        if let Some(s) = self.system_job.take() {
            let bytes = encode(&Record::System(s.clone())).ok()?;
            let key = RecordKey::System;
            return Some((InFlight::System(s), Op::Write { key, bytes }));
        }
        let value = self.user.pending()?;
        if self.user.due_ms()? > now_ms {
            return None;
        }
        self.user_op(now_ms, value, None)
    }

    fn user_op(
        &mut self,
        now_ms: u64,
        value: UserSettings,
        commissioning: Option<u32>,
    ) -> Option<(InFlight, Op)> {
        let Ok(bytes) = encode(&Record::User(value)) else {
            // Unreachable with settings from a `Charger`; fail without looping.
            self.user.failed = true;
            self.user.retry_at_ms = Some(now_ms.saturating_add(RETRY_MS));
            if commissioning.is_some() {
                self.installer.job = None;
            }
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
        let key = RecordKey::User;
        Some((in_flight, Op::Write { key, bytes }))
    }

    fn user_done(
        &mut self,
        now_ms: u64,
        value: UserSettings,
        commissioning: Option<u32>,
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
        let Some(max_ma) = commissioning else {
            return Some(if ok {
                Completion::UserStored
            } else {
                Completion::UserFailed
            });
        };
        // Commissioning, first half. A newer commissioning job rewrites its own user record.
        let job = self.installer.job.as_mut().filter(|j| {
            j.max_ma == max_ma
                && matches!(
                    j.kind,
                    InstallerKind::Commissioning {
                        user_written: false
                    }
                )
        })?;
        if ok {
            job.kind = InstallerKind::Commissioning { user_written: true };
            job.not_before_ms = now_ms;
            None
        } else {
            self.installer.job = None;
            Some(Completion::InstallerRefused { max_ma })
        }
    }

    fn installer_done(&mut self, now_ms: u64, job: InstallerJob, ok: bool) -> Completion {
        let s = &mut self.installer;
        let max_ma = job.max_ma;
        if ok {
            s.present = true;
            s.accepted_ma = max_ma;
            s.saved = true;
            self.warnings.installer_unreadable = false;
            return Completion::InstallerStored {
                max_ma,
                commissioning: matches!(job.kind, InstallerKind::Commissioning { .. }),
                retry: job.kind == InstallerKind::Retry,
            };
        }
        // Decrease = below the value accepted now (not the stored one), decided with the
        // write result so an earlier completion cannot turn an increase into one.
        let completion = match job.kind {
            InstallerKind::Change if max_ma < s.accepted_ma => {
                s.accepted_ma = max_ma;
                s.saved = false;
                Completion::InstallerUnsaved { max_ma }
            }
            InstallerKind::Retry => Completion::InstallerUnsaved { max_ma },
            _ => Completion::InstallerRefused { max_ma },
        };
        // Keep retrying the accepted value unless a newer write is queued.
        if !s.saved && s.job.is_none() {
            s.job = Some(InstallerJob {
                max_ma: s.accepted_ma,
                kind: InstallerKind::Retry,
                not_before_ms: now_ms.saturating_add(RETRY_MS),
            });
        }
        completion
    }
}
