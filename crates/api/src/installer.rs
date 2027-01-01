//! The installer resources: `installer/limits` through the [`Applier`] (design D3, "Installer
//! applier"), the system record (including `installer/wake`),
//! `installer/shedding`, `installer/solar` and `installer/ap-password`. Sans-IO: callers pass `now_ms` and
//! the config manager.
//!
//! **Goal.** The charger, the stored record and the retry writer converge on one value, the
//! latest accepted maximum, and a superseded value never reaches the charger. The `config`
//! manager owns the verdict (accepted maximum, `saved`, what a decrease is; `m1-config` D6). The
//! applier holds only the generation of the accepted value, its maximum, the commissioning flag,
//! the outcomes of the last PUTs and the doorbell to the charger loop.
//!
//! **Ownership and lock.** One [`Applier`] sits behind one plain blocking lock (a
//! `critical_section` mutex, as `queue::Slots`) shared by:
//! - the flash-writer task, which owns the [`ConfigManager`]: it runs [`Applier::stage`] for a
//!   PUT and hands every completion to [`Applier::completed`]. Staging and adopting happen in
//!   the task that owns the manager, so a completion can never overtake the ticket of its job;
//! - the HTTP handlers. A PUT handler sends its validated value to the flash-writer task and
//!   polls [`Applier::poll_put`] until it is done. That poll and the GET handlers need the
//!   manager too ([`Applier::view`], `ConfigManager::system`; the phase-count provenance is the
//!   manager's alone): they are answered in the flash-writer task, or the manager sits behind
//!   its own lock, always taken before the applier's (order config → applier, never the
//!   reverse);
//! - the submit task, which loops on [`Applier::poll_submit`] and sends each [`Doorbell`] to the
//!   charger loop. It takes the lock for `poll_submit` only and releases it before the send:
//!   core 1 takes the same lock in `run`, so a send awaited under it would stop the control
//!   loop and the heartbeat. It is woken after every [`Applier::completed`] that leaves
//!   [`Applier::apply_pending`] true, and [`RESUBMIT_MS`] after each doorbell while an apply is
//!   pending;
//! - the charger loop (core 1), which on any doorbell calls [`Applier::run`]: it applies the
//!   applier's current value, if not applied yet, in one critical section. That critical
//!   section also reads the factory-reset latch of [`Slots`] (both are `critical_section`
//!   mutexes, so no latch is taken between the check and the apply). A doorbell carries no
//!   value, so a superseded value cannot land late, and a lost or duplicated doorbell is
//!   harmless: the next one, rung again after [`RESUBMIT_MS`], applies the latest value. `apply`
//!   is [`apply_to_charger`], a short pure call; nothing may be awaited inside it. Never call
//!   `run` from inside a `Slots::run` apply closure: `run` reads the latch, and the nested
//!   borrow of the `Slots` table panics.
//!
//! **Cancellation.** The staged write lives here, not in the handler: a handler that goes away
//! leaves the write to finish, and its verdict is still adopted, so the charger never misses an
//! accepted value. The PUT lock of the glue ends at the verdict, so a later PUT may be staged
//! while an earlier handler waits for its apply; each keeps its own answer. Until a verdict
//! arrives the manager refuses the next PUT (503 `busy`). The manager ends every staged job with
//! exactly one completion, so there is no timeout on the write; the apply is awaited at most
//! [`APPLY_TIMEOUT_MS`] before 504 `stored_apply_pending`, after which the applier keeps going.
//!
//! **Factory reset** (design D3). From the latch ([`Slots::is_latched`]) or
//! `ConfigManager::is_resetting()` until the restart, installer and system PUTs are refused with
//! 503 `busy`. While latched, [`Applier::run`] still applies a decrease of the running maximum
//! (the protective direction never waits for a gate) but neither an increase nor a
//! commissioning (its `SetPermanentLimit` is a command): those stay pending, and after the
//! restart only what the erase left stored runs. If the reset ends without erasing (latch
//! released), the next doorbell applies them.
//!
//! **System PUT.** Its completions carry no ticket: the manager refuses a second system job
//! until the first one ends, so the next system completion after staging is that PUT's. The
//! glue clears any system result it still holds when it stages, so an abandoned PUT's result is
//! never read as the next one's.
//!
//! **Shedding PUT.** As the system PUT: no ticket, one job at a time, the next shedding
//! completion is the answer ([`shedding_result`]).
//!
//! **Solar PUT.** The same, with [`solar_result`]. Its write also holds the refresh delay shared
//! with load shedding.
//!
//! **Reboot.** Everything here is RAM. At boot `Charger::new` runs the stored maximum and the
//! applier is seeded from [`ConfigManager::accepted_installer_max_ma`]; an unsaved decrease is
//! lost with the restart and the stored, larger value runs again (`m1-config` D6 exception).

use config::{
    Completion, ConfigManager, Installer, InstallerTicket, Secret, SolarUpdate, StageError,
    SystemConfig, INSTALLER_MAX_MA_RANGE,
};
use evse_core::charger::{Charger, Command};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Battery, Reference, Settings as Solar};
use heapless::Deque;

use crate::error::ApiError;
use crate::queue::Slots;
use crate::render::{
    self, BufferFull, InstallerDisplayTextDoc, InstallerHostNamesDoc, InstallerLedDoc,
    InstallerLimitsDoc, InstallerSheddingDoc, InstallerSolarDoc, InstallerSystemDoc,
    InstallerVoltageDoc, InstallerWakeDoc, Reply,
};
use crate::route::{invalid_field, SystemUpdate};
use crate::state::fallback_name;

/// How long a PUT waits for the charger to confirm its accepted value (design D3).
pub const APPLY_TIMEOUT_MS: u64 = 1000;

/// A doorbell not answered within this is rung again: it may have been lost.
pub const RESUBMIT_MS: u64 = 1000;

/// Outcomes kept for waiting PUT handlers: one per HTTP connection (design D8); no PUT comes over
/// MQTT. A handler whose PUT is older than that many later PUTs gets 504 and re-reads.
pub const KEPT_PUTS: usize = 4;

/// "Apply the accepted installer maximum": the message to the charger loop. It carries no
/// value; [`Applier::run`] applies whatever is accepted when it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Doorbell(());

/// The value [`Applier::run`] hands to `apply`, taken from the applier under its lock. Only the
/// applier builds one, so every value it carries was validated and accepted by the manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Submission {
    max_ma: u32,
    /// The stored phase count (m2-phases-energy-meter D9): persisted before it applies.
    phases: u8,
    commissioning: bool,
}

impl Submission {
    pub const fn max_ma(&self) -> u32 {
        self.max_ma
    }

    /// 1 or 3.
    pub const fn phases(&self) -> u8 {
        self.phases
    }

    /// Also set the permanent user limit to [`Self::max_ma`] (commissioning, `m1-config` D4).
    pub const fn commissioning(&self) -> bool {
        self.commissioning
    }
}

/// The `installer/limits` document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitsView {
    /// `None` before commissioning or when the record is unreadable.
    pub max_current_ma: Option<u32>,
    /// 1 or 3: the stored count (an unsaved decrease never changes it).
    pub phases: u8,
    /// The record was unreadable and no limits were stored since: the installer is asked for the
    /// count. Always [`ConfigManager::installer_phases_defaulted`].
    pub phases_defaulted: bool,
    pub saved: bool,
    pub apply_pending: bool,
}

/// What a PUT handler sees of its write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutPoll {
    /// Writing, or waiting for the charger within [`APPLY_TIMEOUT_MS`]: poll again after the
    /// next completion or apply, and [`APPLY_TIMEOUT_MS`] after the verdict (then 504).
    Pending,
    /// 200 with the document, or the error to render.
    Done(Result<LimitsView, ApiError>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PutState {
    /// Staged with the manager; the completion carrying the ticket has not come.
    Writing,
    Refused(ApiError),
    /// Accepted as generation `gen`, not applied yet.
    Accepted {
        gen: u32,
        max_ma: u32,
        phases: u8,
        saved: bool,
        deadline_ms: u64,
    },
    /// The charger ran this PUT's generation.
    Applied {
        max_ma: u32,
        phases: u8,
        saved: bool,
    },
}

#[derive(Debug, Clone, Copy)]
struct Put {
    ticket: InstallerTicket,
    state: PutState,
}

/// See the module documentation.
#[derive(Debug)]
pub struct Applier {
    /// Generation of the accepted value; bumped only when a PUT's verdict accepts a value.
    gen: u32,
    /// The accepted maximum of `gen` (0: not commissioned, or the record is unreadable).
    max_ma: u32,
    /// The phase count of `gen`: always the stored one (an unsaved decrease keeps it). Whether
    /// it is defaulted is the manager's alone: a PUT stored before the mark stays defaulted.
    phases: u8,
    /// Set by a commissioning verdict, cleared only by the apply that carries it.
    commission_pending: bool,
    /// The generation the charger runs.
    applied_gen: u32,
    /// The maximum the charger runs: the boot value, then the last one applied.
    running_max_ma: u32,
    /// When the last doorbell was rung, until the charger loop runs.
    rung_at_ms: Option<u64>,
    /// The last [`KEPT_PUTS`] PUTs, oldest first.
    puts: Deque<Put, KEPT_PUTS>,
}

impl Applier {
    /// At boot, from [`ConfigManager::accepted_installer_max_ma`] and
    /// [`ConfigManager::installer_phases`]: `Charger::new` already runs those values, so
    /// nothing is pending.
    pub const fn new(accepted_max_ma: u32, phases: u8) -> Self {
        Self {
            gen: 0,
            max_ma: accepted_max_ma,
            phases,
            commission_pending: false,
            applied_gen: 0,
            running_max_ma: accepted_max_ma,
            rung_at_ms: None,
            puts: Deque::new(),
        }
    }

    /// The accepted maximum (stored, or an unsaved decrease); 0 before commissioning.
    pub const fn accepted_max_ma(&self) -> u32 {
        self.max_ma
    }

    /// The phase count of the accepted value: the stored one.
    pub const fn accepted_phases(&self) -> u8 {
        self.phases
    }

    /// The charger has not run the accepted value yet.
    pub const fn apply_pending(&self) -> bool {
        self.applied_gen != self.gen
    }

    /// `GET installer/limits`. `saved` and `phases_defaulted` are the manager's.
    pub fn view(&self, config: &ConfigManager) -> LimitsView {
        LimitsView {
            max_current_ma: max_or_null(self.max_ma),
            phases: self.phases,
            phases_defaulted: config.installer_phases_defaulted(),
            saved: !config.warnings().installer_not_saved,
            apply_pending: self.apply_pending(),
        }
    }

    /// `PUT installer/limits`, run by the task that owns `config`: stage the validated value.
    /// Poll the outcome with [`Self::poll_put`] and the returned ticket. Refused with 503
    /// `busy` while a factory reset holds the latch or runs, and (by the manager) while the
    /// previous PUT's write has no verdict yet.
    pub fn stage(
        &mut self,
        config: &mut ConfigManager,
        slots: &Slots,
        now_ms: u64,
        installer: Installer,
    ) -> Result<InstallerTicket, ApiError> {
        if resetting(config, slots) {
            return Err(ApiError::Busy);
        }
        let ticket = config
            .stage_installer(now_ms, installer.max_current_ma(), installer.phases())
            .map_err(stage_error)?;
        if self.puts.is_full() {
            self.puts.pop_front();
        }
        // Cannot fail: room was made above.
        let _ = self.puts.push_back(Put {
            ticket,
            state: PutState::Writing,
        });
        Ok(ticket)
    }

    /// Every completion of the config manager, in order. Only a verdict whose ticket matches a
    /// staged PUT is adopted; a ticket-less one is a retry of the value already accepted and
    /// changes nothing here (design D3, "One verdict").
    pub fn completed(&mut self, now_ms: u64, completion: &Completion) {
        let (ticket, accepted) = match *completion {
            Completion::InstallerStored {
                ticket,
                max_ma,
                phases,
                commissioning,
            } => (ticket, Some((max_ma, phases, true, commissioning))),
            Completion::InstallerUnsaved {
                ticket,
                max_ma,
                phases,
            } => (ticket, Some((max_ma, phases, false, false))),
            Completion::InstallerRefused { ticket, .. } => (Some(ticket), None),
            _ => return,
        };
        let Some(put) = self
            .puts
            .iter_mut()
            .find(|p| Some(p.ticket) == ticket && p.state == PutState::Writing)
        else {
            return;
        };
        put.state = match accepted {
            None => PutState::Refused(ApiError::StorageError),
            Some((max_ma, phases, saved, commissioning)) => {
                self.gen = self.gen.wrapping_add(1);
                self.max_ma = max_ma;
                self.phases = phases;
                self.commission_pending |= commissioning;
                PutState::Accepted {
                    gen: self.gen,
                    max_ma,
                    phases,
                    saved,
                    deadline_ms: now_ms.saturating_add(APPLY_TIMEOUT_MS),
                }
            }
        };
    }

    /// The PUT handler's view of its write: 200 once the charger ran its value (even if a
    /// later PUT was accepted since), 504 `stored_apply_pending` if that does not happen within
    /// [`APPLY_TIMEOUT_MS`] after the verdict or a later value supersedes it first, 503
    /// `storage_error` when the write failed and the value is not a decrease. The manager gives
    /// `phases_defaulted` (lock order config → applier).
    pub fn poll_put(
        &self,
        config: &ConfigManager,
        ticket: InstallerTicket,
        now_ms: u64,
    ) -> PutPoll {
        let Some(put) = self.puts.iter().find(|p| p.ticket == ticket) else {
            // More than `KEPT_PUTS` later PUTs: the client re-reads before retrying.
            return PutPoll::Done(Err(ApiError::StoredApplyPending));
        };
        match put.state {
            PutState::Writing => PutPoll::Pending,
            PutState::Refused(e) => PutPoll::Done(Err(e)),
            PutState::Applied {
                max_ma,
                phases,
                saved,
            } => PutPoll::Done(Ok(LimitsView {
                max_current_ma: max_or_null(max_ma),
                phases,
                phases_defaulted: config.installer_phases_defaulted(),
                saved,
                apply_pending: false,
            })),
            // Superseded before it ran: it never will.
            PutState::Accepted { gen, .. } if gen != self.gen => {
                PutPoll::Done(Err(ApiError::StoredApplyPending))
            }
            PutState::Accepted { deadline_ms, .. } if now_ms > deadline_ms => {
                PutPoll::Done(Err(ApiError::StoredApplyPending))
            }
            PutState::Accepted { .. } => PutPoll::Pending,
        }
    }

    /// The PUT's write has no verdict yet: the glue holds its PUT lock until this is false
    /// (design D5). False for a ticket no longer kept, whose [`Self::poll_put`] is done.
    pub fn awaiting_verdict(&self, ticket: InstallerTicket) -> bool {
        self.puts
            .iter()
            .any(|p| p.ticket == ticket && p.state == PutState::Writing)
    }

    /// The submit task: a doorbell when the accepted value is not applied, unless one was rung
    /// less than [`RESUBMIT_MS`] ago and the charger loop has not run since.
    pub fn poll_submit(&mut self, now_ms: u64) -> Option<Doorbell> {
        if !self.apply_pending() {
            return None;
        }
        if self
            .rung_at_ms
            .is_some_and(|t| now_ms < t.saturating_add(RESUBMIT_MS))
        {
            return None;
        }
        self.rung_at_ms = Some(now_ms);
        Some(Doorbell(()))
    }

    /// The charger loop, on any doorbell: apply the current accepted value with `apply`
    /// (normally [`apply_to_charger`]) unless it already runs. While a factory reset holds the
    /// latch only a decrease of the running maximum applies; an increase or a commissioning
    /// stays pending and its doorbell is rung again after [`RESUBMIT_MS`].
    /// Returns whether it applied. Call with the applier's lock held for the whole call:
    /// reading the value and applying it are one critical section, so no verdict is adopted
    /// between them.
    pub fn run(
        &mut self,
        _doorbell: Doorbell,
        slots: &Slots,
        apply: impl FnOnce(&Submission),
    ) -> bool {
        // A commissioning starts from 0 mA, so it is an increase too; named for its
        // `SetPermanentLimit`, a command the latch must hold back.
        let raises = self.commission_pending || self.max_ma > self.running_max_ma;
        if self.apply_pending() && raises && slots.is_latched() {
            return false;
        }
        self.rung_at_ms = None;
        if !self.apply_pending() {
            return false;
        }
        apply(&Submission {
            max_ma: self.max_ma,
            phases: self.phases,
            commissioning: self.commission_pending,
        });
        self.running_max_ma = self.max_ma;
        self.applied_gen = self.gen;
        self.commission_pending = false;
        let gen = self.gen;
        for put in self.puts.iter_mut() {
            if let PutState::Accepted {
                gen: g,
                max_ma,
                phases,
                saved,
                ..
            } = put.state
            {
                if g == gen {
                    put.state = PutState::Applied {
                        max_ma,
                        phases,
                        saved,
                    };
                }
            }
        }
        true
    }
}

/// What the charger loop does with a submission, in one call: the maximum and the stored phase
/// count in place (charge-control D12, m2-phases-energy-meter D9), then on commissioning the
/// permanent user limit, so the running limit is the new maximum and not the 6000 mA of a fresh
/// unit.
pub fn apply_to_charger(charger: &mut Charger, now_ms: u64, submission: &Submission) {
    charger.set_installer(now_ms, submission.max_ma, submission.phases);
    if submission.commissioning {
        // Cannot be refused: the limit equals the maximum just set, which `config` validated
        // into 6000..=80000 mA.
        let r = charger.command(
            now_ms,
            Command::SetPermanentLimit {
                limit_ma: submission.max_ma,
            },
        );
        debug_assert!(r.is_ok(), "commissioning limit refused: {r:?}");
    }
}

/// A factory reset holds the command path or erases: settings sources refuse with `busy`.
pub(crate) fn resetting(config: &ConfigManager, slots: &Slots) -> bool {
    slots.is_latched() || config.is_resetting()
}

fn max_or_null(max_ma: u32) -> Option<u32> {
    INSTALLER_MAX_MA_RANGE.contains(&max_ma).then_some(max_ma)
}

pub(crate) fn stage_error(e: StageError) -> ApiError {
    match e {
        StageError::Invalid(e) => invalid_field(e),
        StageError::NotClaimed => ApiError::PinNotSet,
        StageError::RecoveryRequired => ApiError::RecoveryRequired,
        StageError::Busy | StageError::Resetting | StageError::NoMemory => ApiError::Busy,
        StageError::NoStorage => ApiError::StorageError,
        // Before the image mark: nothing queued.
        StageError::ImageNotConfirmed => ApiError::ImageNotConfirmed,
        StageError::LimitsNotSet => ApiError::LimitsNotSet,
        StageError::SolarModeActive => ApiError::SolarModeActive,
        StageError::TextsTooLong { over_bytes } => ApiError::TextsTooLong { over_bytes },
    }
}

/// A live system setting returns the same document after a successful PUT as on GET.
pub type SystemDocument = fn(&SystemConfig, &mut [u8]) -> Result<Reply, BufferFull>;

/// A system PUT, run by the task that owns `config`: one record, where only what
/// `update` holds changes. The merge is made here, at staging time, against the stored record (a
/// join or another PUT may have replaced a part since the request was parsed, I15), and a warning
/// about a lost value goes only with a write of that value. The verdict is the next system completion ([`system_result`]): the
/// manager refuses a second system job until the first one ends, so it cannot be another PUT's. 503
/// `busy` during a factory reset. Returns the renderer for the successful response, or
/// `None` if the change requires a restart. Read the stored record only after the verdict.
pub fn stage_system(
    config: &mut ConfigManager,
    slots: &Slots,
    update: SystemUpdate,
) -> Result<Option<SystemDocument>, ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let mut system = config.system().clone();
    let document: Option<SystemDocument> = match update {
        SystemUpdate::Names {
            hostname,
            sntp_server,
        } => {
            system.hostname = hostname;
            system.sntp_server = sntp_server;
            None
        }
        SystemUpdate::Voltage { nominal_voltage_mv } => {
            system.nominal_voltage_mv = nominal_voltage_mv;
            system.voltage_lost = false;
            None
        }
        SystemUpdate::ExtraHostNames(names) => {
            system.extra_host_names = names;
            system.extra_host_names_dropped = false;
            None
        }
        SystemUpdate::Led(led) => {
            system.led = led;
            Some(render_led)
        }
        SystemUpdate::Wake(wake) => {
            system.wake = wake;
            Some(render_wake)
        }
        SystemUpdate::DisplayText { text, off_at_rest } => {
            system.display_text = text;
            system.display_off_at_rest = off_at_rest;
            Some(render_display_text)
        }
    };
    config.stage_system(system).map_err(stage_error)?;
    Ok(document)
}

/// The store of a Wi-Fi join (`m1-setup-network` D5 step 5), run by the task that owns `config`:
/// the new network replaces the stored one and every other field stays as stored, so a join never
/// undoes a PUT (I15). Same completion as a PUT ([`system_result`]), same refusals.
///
/// The password is moved in and on into the record, and the old network's password is never
/// copied. The copies that remain (the body's `Text`, the mailbox slot, the manager's staged
/// record and its encoding) are wiped when `Secret`'s `Drop` lands (`m1-setup-network` 2.x).
pub fn stage_wifi_join(
    config: &mut ConfigManager,
    slots: &Slots,
    ssid: heapless::String<32>,
    psk: Secret<63>,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    let stored = config.system();
    let system = SystemConfig {
        nominal_voltage_mv: stored.nominal_voltage_mv,
        hostname: stored.hostname.clone(),
        wifi_ssid: ssid,
        wifi_psk: psk,
        sntp_server: stored.sntp_server.clone(),
        extra_host_names: stored.extra_host_names.clone(),
        voltage_lost: stored.voltage_lost,
        extra_host_names_dropped: stored.extra_host_names_dropped,
        led: stored.led,
        display_text: stored.display_text,
        display_off_at_rest: stored.display_off_at_rest,
        wake: stored.wake,
    };
    config.stage_system(system).map_err(stage_error)
}

/// The outcome of a staged system PUT, from the manager's completions; `None` for others.
pub fn system_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::SystemStored => Some(Ok(())),
        Completion::SystemRefused => Some(Err(ApiError::StorageError)),
        _ => None,
    }
}

/// `PUT installer/shedding`, run by the task that owns `config`: one write of the installer
/// record, which applies on its completion. The verdict is the next shedding completion
/// ([`shedding_result`]). 503 `busy` during a factory reset or while another write of the record
/// waits or runs; 409 `image_not_confirmed` before the image mark, then `limits_not_set` with no
/// installer maximum or a defaulted phase count (nothing queued).
pub fn stage_shedding(
    config: &mut ConfigManager,
    slots: &Slots,
    settings: Shedding,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config.stage_shedding(settings).map_err(stage_error)
}

/// The outcome of a staged shedding PUT, from the manager's completions; `None` for others.
pub fn shedding_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::SheddingStored => Some(Ok(())),
        Completion::SheddingRefused => Some(Err(ApiError::StorageError)),
        _ => None,
    }
}

/// `PUT installer/solar`, run by the task that owns `config`, as [`stage_shedding`]: one write of
/// the installer record with the shared refresh delay. The verdict is the next solar completion
/// ([`solar_result`]). Also 409 `solar_mode_active` for the option off in mode Solar.
pub fn stage_solar(
    config: &mut ConfigManager,
    slots: &Slots,
    update: SolarUpdate,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config.stage_solar(update).map_err(stage_error)
}

/// The outcome of a staged solar PUT, from the manager's completions; `None` for others.
pub fn solar_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::SolarStored => Some(Ok(())),
        Completion::SolarRefused => Some(Err(ApiError::StorageError)),
        _ => None,
    }
}

/// `PUT installer/ap-password`, run by the task that owns `config`: stage the `provisioning`
/// record (`m1-firmware-integration` D8); it applies at the next restart. The verdict is the
/// next provisioning completion ([`ap_password_result`]): the manager refuses a second
/// provisioning job until the first one ends. 503 `busy` during a factory reset.
pub fn stage_ap_password(
    config: &mut ConfigManager,
    slots: &Slots,
    ap_psk: Secret<63>,
) -> Result<(), ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config.stage_provisioning(ap_psk).map_err(stage_error)
}

/// The outcome of a staged AP password PUT, from the manager's completions; `None` for others.
pub fn ap_password_result(completion: &Completion) -> Option<Result<(), ApiError>> {
    match completion {
        Completion::ProvisioningStored => Some(Ok(())),
        Completion::ProvisioningRefused => Some(Err(ApiError::StorageError)),
        _ => None,
    }
}

pub fn render_limits(view: LimitsView, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerLimitsDoc {
        max_current_ma: view.max_current_ma,
        phases: view.phases,
        phases_defaulted: view.phases_defaulted,
        saved: view.saved,
        apply_pending: view.apply_pending,
    };
    render::json(200, &doc, buf)
}

pub fn render_put_limits(
    result: Result<LimitsView, ApiError>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(view) => render_limits(view, buf),
        Err(e) => render::error(e, buf),
    }
}

/// `GET installer/shedding`, and the 200 of a stored PUT: the settings in force
/// (`ConfigManager::shedding`).
pub fn render_shedding(settings: &Shedding, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    // 0 is the record's "none".
    let limit = |v: u32| (v != 0).then_some(v);
    let doc = InstallerSheddingDoc {
        enabled: settings.enabled,
        power_limit_w: limit(settings.power_limit_w),
        current_limit_ma: limit(settings.current_limit_ma),
        refresh_delay_s: settings.refresh_delay_s,
        fallback: fallback_name(settings.fallback),
        rise_filter_s: settings.rise_filter_s,
    };
    render::json(200, &doc, buf)
}

/// The answer of a shedding PUT: the stored document once the write is done, or the error.
/// `settings` is read after the verdict.
pub fn render_put_shedding(
    result: Result<(), ApiError>,
    settings: &Shedding,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render_shedding(settings, buf),
        Err(e) => render::error(e, buf),
    }
}

/// `GET installer/solar`, and the 200 of a stored PUT: the settings in force
/// (`ConfigManager::solar`) and the refresh delay of `ConfigManager::shedding`.
pub fn render_solar(
    settings: &Solar,
    refresh_delay_s: u16,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    let doc = InstallerSolarDoc {
        enabled: settings.enabled,
        reference: match settings.reference {
            Reference::Grid => "grid",
            Reference::SolarPower => "solar_power",
        },
        accepted_grid_power_w: settings.accepted_w,
        hold_s: settings.hold_s,
        battery: match settings.battery {
            Battery::None => "none",
            Battery::BatteryFirst => "battery_first",
            Battery::CarFirst => "car_first",
        },
        refresh_delay_s,
    };
    render::json(200, &doc, buf)
}

/// The answer of a solar PUT, as [`render_put_shedding`].
pub fn render_put_solar(
    result: Result<(), ApiError>,
    settings: &Solar,
    refresh_delay_s: u16,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render_solar(settings, refresh_delay_s, buf),
        Err(e) => render::error(e, buf),
    }
}

/// `GET installer/system`: the stored settings, the password only as set or not.
pub fn render_system(system: &SystemConfig, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerSystemDoc {
        hostname: &system.hostname,
        wifi_ssid: &system.wifi_ssid,
        wifi_psk_set: system.wifi_psk.is_set(),
        sntp_server: &system.sntp_server,
    };
    render::json(200, &doc, buf)
}

/// `GET installer/voltage`: the stored value.
pub fn render_voltage(system: &SystemConfig, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerVoltageDoc {
        nominal_voltage_mv: system.nominal_voltage_mv,
    };
    render::json(200, &doc, buf)
}

/// `GET installer/host-names`: the stored names.
pub fn render_host_names(system: &SystemConfig, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerHostNamesDoc {
        extra_host_names: &system.extra_host_names,
    };
    render::json(200, &doc, buf)
}

/// `GET installer/led`: the stored settings, which are the ones in force.
pub fn render_led(system: &SystemConfig, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerLedDoc {
        brightness_pct: system.led.brightness_pct,
        rest_brightness_pct: system.led.rest_brightness_pct,
        rest_delay_s: system.led.rest_delay_s,
    };
    render::json(200, &doc, buf)
}

/// `GET installer/wake` reads the last successful store.
pub fn render_wake(system: &SystemConfig, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerWakeDoc {
        wake_vehicle: system.wake.wake_vehicle,
        short_charge: system.wake.short_charge,
        manual_start: system.wake.manual_start,
    };
    render::json(200, &doc, buf)
}

/// `GET installer/display-text`: the stored choice, which is the one in force.
pub fn render_display_text(system: &SystemConfig, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerDisplayTextDoc {
        display_text: system.display_text.name(),
        off_at_rest: system.display_off_at_rest,
    };
    render::json(200, &doc, buf)
}

/// The answer of a write that applies at the next restart (`installer/system`, `installer/voltage`,
/// `installer/host-names`, `installer/ap-password`): `{"restart_required":true}` or the error.
pub fn render_restart_required(
    result: Result<(), ApiError>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    match result {
        Ok(()) => render::json(
            200,
            &render::RestartRequired {
                restart_required: true,
            },
            buf,
        ),
        Err(e) => render::error(e, buf),
    }
}
