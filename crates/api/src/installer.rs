//! The installer resources: `installer/limits` through the [`Applier`] (design D3, "Installer
//! applier"), and `installer/system`. Sans-IO: callers pass `now_ms` and the config manager.
//!
//! **Goal.** The charger, the stored record and the retry writer converge on one value, the
//! latest accepted maximum, and a superseded value never reaches the charger. The `config`
//! manager owns the verdict (accepted maximum, `saved`, what a decrease is; `m1-config` D6). The
//! applier holds only the generation of the accepted value, its maximum, the commissioning flag
//! and the submit path to the charger loop.
//!
//! **Ownership and lock.** One [`Applier`] sits behind one plain blocking lock shared by:
//! - the flash-writer task, which owns the [`ConfigManager`]: it runs [`Applier::stage`] for a
//!   PUT and hands every completion to [`Applier::completed`]. Staging and adopting happen in
//!   the task that owns the manager, so a completion can never overtake the ticket of its job;
//! - the PUT handler, which polls [`Applier::poll_put`] until it is done;
//! - the submit task, which loops on [`Applier::poll_submit`] and sends each [`Submission`] to
//!   the charger loop with an awaiting send (never `try_send`: a dropped submission would leave
//!   the path waiting for a reply that never comes);
//! - the charger loop (core 1), which applies a submission only through [`Applier::run`]: the
//!   check that it is still the latest accepted value and the apply are one critical section,
//!   so no PUT is adopted between them and a superseded value (a PUT that got 504, then a newer
//!   one) is dropped instead of landing late. `apply` is [`apply_to_charger`], a short pure call;
//!   nothing may be awaited inside it.
//!
//! **Cancellation.** The staged write lives here, not in the handler: a handler that goes away
//! leaves the write to finish, and its verdict is still adopted, so the charger never misses an
//! accepted value. The next PUT is refused 503 `busy` until that verdict arrives (the glue's PUT
//! lock normally makes this unreachable). The manager ends every staged job with exactly one
//! completion, so there is no timeout on the write; the apply is awaited at most
//! [`APPLY_TIMEOUT_MS`] before 504 `stored_apply_pending`, after which the applier keeps going.
//!
//! **Reboot.** Everything here is RAM. At boot `Charger::new` runs the stored maximum and the
//! applier is seeded from [`ConfigManager::accepted_installer_max_ma`]; an unsaved decrease is
//! lost with the restart and the stored, larger value runs again (`m1-config` D6 exception).

use config::{
    Completion, ConfigManager, Installer, InstallerTicket, StageError, SystemConfig,
    EXTRA_HOST_NAMES_MAX, INSTALLER_MAX_MA_RANGE,
};
use evse_core::charger::{Charger, Command};
use heapless::Vec;

use crate::error::ApiError;
use crate::guard::HostPolicy;
use crate::render::{self, BufferFull, InstallerLimitsDoc, InstallerSystemDoc, Reply};
use crate::route::{invalid_field, SystemUpdate};

/// How long a PUT waits for the charger to confirm its accepted value (design D3).
pub const APPLY_TIMEOUT_MS: u64 = 1000;

/// One accepted maximum on its way to the charger loop. Only [`Applier::poll_submit`] builds
/// one, so every value it carries was validated and accepted by the config manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Submission {
    gen: u32,
    max_ma: u32,
    commissioning: bool,
}

impl Submission {
    pub const fn max_ma(&self) -> u32 {
        self.max_ma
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
    Accepted {
        gen: u32,
        max_ma: u32,
        saved: bool,
        deadline_ms: u64,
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
    /// Set by a commissioning verdict, cleared only when an apply carrying it ran.
    commission_pending: bool,
    /// The generation the charger runs.
    applied_gen: u32,
    /// Generation of the submission on its way to the charger loop.
    in_flight: Option<u32>,
    /// The latest PUT; its outcome is kept until the next one is staged.
    put: Option<Put>,
}

impl Applier {
    /// At boot, from [`ConfigManager::accepted_installer_max_ma`]: `Charger::new` already runs
    /// that value, so nothing is pending.
    pub const fn new(accepted_max_ma: u32) -> Self {
        Self {
            gen: 0,
            max_ma: accepted_max_ma,
            commission_pending: false,
            applied_gen: 0,
            in_flight: None,
            put: None,
        }
    }

    /// The accepted maximum (stored, or an unsaved decrease); 0 before commissioning.
    pub const fn accepted_max_ma(&self) -> u32 {
        self.max_ma
    }

    /// The charger has not run the accepted value yet.
    pub const fn apply_pending(&self) -> bool {
        self.applied_gen != self.gen
    }

    /// `GET installer/limits`. `saved` is the manager's.
    pub fn view(&self, config: &ConfigManager) -> LimitsView {
        LimitsView {
            max_current_ma: max_or_null(self.max_ma),
            saved: !config.warnings().installer_not_saved,
            apply_pending: self.apply_pending(),
        }
    }

    /// `PUT installer/limits`, run by the task that owns `config`: stage the validated value.
    /// Poll the outcome with [`Self::poll_put`] and the returned ticket. Refused with 503
    /// `busy` while the previous PUT's write has no verdict yet or a factory reset runs.
    pub fn stage(
        &mut self,
        config: &mut ConfigManager,
        now_ms: u64,
        installer: Installer,
    ) -> Result<InstallerTicket, ApiError> {
        if matches!(self.put, Some(p) if p.state == PutState::Writing) {
            return Err(ApiError::Busy);
        }
        let ticket = config
            .stage_installer(now_ms, installer.max_current_ma())
            .map_err(stage_error)?;
        self.put = Some(Put {
            ticket,
            state: PutState::Writing,
        });
        Ok(ticket)
    }

    /// Every completion of the config manager, in order. Only the verdict whose ticket matches
    /// the staged PUT is adopted; a ticket-less one is a retry of the value already accepted
    /// and changes nothing here (design D3, "One verdict").
    pub fn completed(&mut self, now_ms: u64, completion: &Completion) {
        let Some(put) = self.put.as_mut() else {
            return;
        };
        if put.state != PutState::Writing {
            return;
        }
        let (ticket, accepted) = match *completion {
            Completion::InstallerStored {
                ticket: Some(t),
                max_ma,
                commissioning,
            } => (t, Some((max_ma, true, commissioning))),
            Completion::InstallerUnsaved {
                ticket: Some(t),
                max_ma,
            } => (t, Some((max_ma, false, false))),
            Completion::InstallerRefused { ticket, .. } => (ticket, None),
            _ => return,
        };
        if ticket != put.ticket {
            return;
        }
        put.state = match accepted {
            None => PutState::Refused(ApiError::StorageError),
            Some((max_ma, saved, commissioning)) => {
                self.gen = self.gen.wrapping_add(1);
                self.max_ma = max_ma;
                self.commission_pending |= commissioning;
                PutState::Accepted {
                    gen: self.gen,
                    max_ma,
                    saved,
                    deadline_ms: now_ms.saturating_add(APPLY_TIMEOUT_MS),
                }
            }
        };
    }

    /// The PUT handler's view of its write: 200 once the charger runs its value, 504
    /// `stored_apply_pending` if that takes more than [`APPLY_TIMEOUT_MS`] after the verdict,
    /// 503 `storage_error` when the write failed and the value is not a decrease.
    pub fn poll_put(&self, ticket: InstallerTicket, now_ms: u64) -> PutPoll {
        let Some(put) = self.put.filter(|p| p.ticket == ticket) else {
            // Superseded by a later PUT, which the PUT lock makes unreachable: the client
            // re-reads before retrying.
            return PutPoll::Done(Err(ApiError::StoredApplyPending));
        };
        match put.state {
            PutState::Writing => PutPoll::Pending,
            PutState::Refused(e) => PutPoll::Done(Err(e)),
            PutState::Accepted {
                gen,
                max_ma,
                saved,
                deadline_ms,
            } => {
                if self.applied_gen == gen {
                    PutPoll::Done(Ok(LimitsView {
                        max_current_ma: max_or_null(max_ma),
                        saved,
                        apply_pending: false,
                    }))
                } else if now_ms > deadline_ms {
                    PutPoll::Done(Err(ApiError::StoredApplyPending))
                } else {
                    PutPoll::Pending
                }
            }
        }
    }

    /// The submit task: the latest accepted value, when the charger does not run it and
    /// nothing is in flight. An unsaved decrease takes the same path, so nothing overtakes an
    /// older value in flight; that one is dropped by [`Self::run`] and this resubmits.
    pub fn poll_submit(&mut self) -> Option<Submission> {
        if self.in_flight.is_some() || !self.apply_pending() {
            return None;
        }
        self.in_flight = Some(self.gen);
        Some(Submission {
            gen: self.gen,
            max_ma: self.max_ma,
            commissioning: self.commission_pending,
        })
    }

    /// The charger loop: apply `submission` with `apply` (normally [`apply_to_charger`]) if it
    /// is still the latest accepted value, else drop it. Returns whether it was applied. Call
    /// with the applier's lock held for the whole call: the check and the apply are one
    /// critical section.
    pub fn run(&mut self, submission: &Submission, apply: impl FnOnce(&Submission)) -> bool {
        if self.in_flight != Some(submission.gen) {
            return false;
        }
        self.in_flight = None;
        if submission.gen != self.gen {
            return false;
        }
        apply(submission);
        self.applied_gen = submission.gen;
        if submission.commissioning {
            self.commission_pending = false;
        }
        true
    }
}

/// What the charger loop does with a submission, in one call: the maximum in place
/// (charge-control D12), then on commissioning the permanent user limit, so the running limit
/// is the new maximum and not the 6000 mA of a fresh unit.
pub fn apply_to_charger(charger: &mut Charger, now_ms: u64, submission: &Submission) {
    charger.set_installer_max(now_ms, submission.max_ma);
    if submission.commissioning {
        // Cannot be refused: the limit equals the maximum just set, which `config` validated
        // into 6000..=80000 mA.
        let _ = charger.command(
            now_ms,
            Command::SetPermanentLimit {
                limit_ma: submission.max_ma,
            },
        );
    }
}

fn max_or_null(max_ma: u32) -> Option<u32> {
    INSTALLER_MAX_MA_RANGE.contains(&max_ma).then_some(max_ma)
}

fn stage_error(e: StageError) -> ApiError {
    match e {
        StageError::Invalid(e) => invalid_field(e),
        StageError::NotClaimed => ApiError::PinNotSet,
        StageError::RecoveryRequired => ApiError::RecoveryRequired,
        StageError::Busy | StageError::Resetting => ApiError::Busy,
    }
}

/// `PUT installer/system`, run by the task that owns `config`: one record, the stored
/// password and extra host names kept when their field was absent. The verdict is the next
/// system completion ([`system_result`]): the manager refuses a second system job until the
/// first one ends, so it cannot be another PUT's.
pub fn stage_system(config: &mut ConfigManager, update: SystemUpdate) -> Result<(), ApiError> {
    let stored = config.system();
    let mut system = update.system;
    if update.keep_psk {
        system.wifi_psk = stored.wifi_psk.clone();
    }
    if update.keep_extra_host_names {
        system.extra_host_names = stored.extra_host_names.clone();
    }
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

pub fn render_limits(view: LimitsView, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    let doc = InstallerLimitsDoc {
        max_current_ma: view.max_current_ma,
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

/// `GET installer/system`: the stored settings, the password only as set or not, and the
/// live DHCP domain of `policy`.
pub fn render_system(
    system: &SystemConfig,
    policy: &HostPolicy<'_>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    let mut names: Vec<&str, EXTRA_HOST_NAMES_MAX> = Vec::new();
    for name in &system.extra_host_names {
        // Cannot fail: both hold at most `EXTRA_HOST_NAMES_MAX`.
        let _ = names.push(name.as_str());
    }
    let doc = InstallerSystemDoc {
        nominal_voltage_mv: system.nominal_voltage_mv,
        hostname: &system.hostname,
        extra_host_names: &names,
        dhcp_domain: policy.dhcp_domain.map(|d| d.as_str()),
        wifi_ssid: &system.wifi_ssid,
        wifi_psk_set: system.wifi_psk.is_set(),
        sntp_server: &system.sntp_server,
    };
    render::json(200, &doc, buf)
}

pub fn render_put_system(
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
