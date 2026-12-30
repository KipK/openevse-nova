//! Factory reset and restart (design D3 "Factory reset", D4; task 4.6), as a sans-IO state
//! machine driven by the network task.
//!
//! The flow, one [`ResetFlow::step`] per poll:
//! 1. the current PIN is checked through the installer lockout, so a reset counts like a login
//!    ([`InstallerAuth::begin_factory_reset`]: 409, 401, 429, the body, then 503 `busy` if a
//!    reset already holds the command path);
//! 2. on a match, [`Slots::submit_exclusive`] takes the factory-reset latch and queues
//!    `SetMode(Off)` in one critical section ([`Progress::Send`]). From then on no other
//!    command is queued or applied (see [`crate::queue`]);
//! 3. up to [`PAUSE_WAIT_MS`] after the reply, a snapshot must prove the pause (`stopped`),
//!    or show the link down; else 503 `pause_not_confirmed` and nothing is erased (mode Off
//!    stays);
//! 4. [`Progress::Accepted`] carries the [`EraseOrder`].
//!
//! Any error, and dropping the flow (the client went away), ends the reset with nothing erased
//! and releases the latch: the latch is an [`Exclusive`] owned by the flow's phase.
//!
//! **Glue obligations** (firmware integration):
//! - poll `step` until it returns `Accepted` or an error: after `Yield`, poll again after
//!   yielding, at least at every new snapshot. A flow kept but no longer polled holds the
//!   latch: drop it instead. A glue that keeps the [`InstallerAuth`] behind a lock that must
//!   not be held while hashing polls `settle` under it and `hash` outside it instead;
//! - on `Send`, `try_send` the command; if the channel is full call [`ResetFlow::queue_full`];
//! - on `Accepted(order)`, write the 202 ([`render_accepted`]) while holding `order`, then
//!   drop it. Dropping it, also by cancellation during the write, orders the erase;
//! - the task that owns the `ConfigManager` calls `factory_reset(now)` (idempotent) as soon as
//!   [`Slots::erase_ordered`] holds, and restarts once `reset_complete()`. It calls
//!   `factory_reset` on no other path, so `is_resetting()` implies the latch;
//! - every command source that does not queue through [`Slots`] (front button, scheduler, MQTT,
//!   HA) refuses with 503 `busy` (or its transport's equivalent) while
//!   [`Slots::is_latched`] or `ConfigManager::is_resetting()`. The installer PUTs check this
//!   themselves ([`crate::installer::Applier::stage`], [`crate::installer::stage_system`]),
//!   and the installer applier's doorbell path on core 1 applies only decreases while latched
//!   ([`crate::installer::Applier::run`]): the glue passes it the same [`Slots`].

use core::fmt;

pub mod board;

use config::ConfigManager;
use evse_core::charger::{
    ChargeStatus, Command, LinkStatus, Mode, PauseCause, SessionLimitView, UserSettings,
};

use crate::auth::Authorized;
use crate::error::ApiError;
use crate::installer_auth::{InstallerAuth, PinCheck, PinCheckStep};
use crate::queue::{EraseOrder, Exclusive, Latch, Pending, QueuedCommand, Slots};
use crate::render::{self, BufferFull, EmptyDoc, Reply};
use crate::route::{FactoryReset, Gated};
use crate::state::{Snapshot, SNAPSHOT_MAX_AGE_MS};

/// How long the controller has, from the reply to `SetMode(Off)`, to stop charging.
pub const PAUSE_WAIT_MS: u64 = 10_000;

/// Proof that a restart was accepted: the glue answers 202 `{}` (see [`render_accepted`]) and
/// then restarts. Sessions and the lockout are lost with it.
#[derive(Debug)]
#[must_use = "the glue restarts after the response"]
pub struct Restart(());

impl Restart {
    /// The only constructor besides [`restart`]: a firmware switch (`m1-ota` D2, architecture
    /// re-pass A5), called by `firmware_update` alone.
    pub(crate) fn for_switch() -> Self {
        Restart(())
    }
}

/// `POST /installer/restart`: 409, 401, then the body (400), and 503 `busy` while a factory
/// reset pauses the charger (at most the PIN check plus 11 s; a restart would abandon it
/// half-way), or while the controller restarts (at most 23 s). Once the erase is accepted a restart
/// is allowed: every prefix of the erase is safe (`m1-config` D8), and it is the way out of a
/// stalled erase (`reset_stalled`). The glue holds an accepted restart while the erase runs and has
/// not stalled, so it never cuts a progressing erase (firmware `restart.rs`, task 5.7).
pub fn restart(
    auth: &mut InstallerAuth,
    call: Gated<'_, (), Authorized>,
    authorization: Option<&[u8]>,
    now_ms: u64,
    slots: &Slots,
) -> Result<Restart, ApiError> {
    auth.open(call, authorization, now_ms)?;
    slots.accept_restart()?;
    Ok(Restart(()))
}

/// Whether an accepted restart must wait for a factory reset before it may reset the unit
/// (firmware `restart.rs`, task 5.7; the task 6.2 carry-over of the 2.4 safety review), from
/// the latch, `ConfigManager::reset_complete()` and the `reset_stalled` warning:
/// - `Open`: no reset holds the command path, nothing to wait for;
/// - `Pausing`: a reset pauses the charger (bounded by the PIN check plus 11 s); a restart
///   accepted before its latch (no 503 then) waits for its verdict instead of cutting it;
/// - `EraseAccepted`, `Erasing`: the 202 is being written or the erase runs; wait until it is
///   complete, unless it stalled: then the restart is the way out (`m1-api-v1` D3; every
///   prefix of the erase is safe, `m1-config` D8).
pub fn restart_waits_for_reset(latch: Latch, complete: bool, stalled: bool) -> bool {
    match latch {
        Latch::Open => false,
        Latch::Pausing => true,
        Latch::EraseAccepted | Latch::Erasing => !complete && !stalled,
    }
}

/// Whether a user-settings write still holds an accepted restart at `now_ms` (firmware
/// `restart.rs`, `m1-firmware-integration` D5), given the settings, the session limit and the start
/// of the latest publish (`None` before the first one): one argument, so the settings cannot be
/// given without the other two, which would read as "removed". They are observed here first: a
/// command that core 1 ran after the snapshot the `config` task last observed may already be
/// answered 200 (core 1 publishes before it wakes the handler), and its change must reach flash
/// before the reset. The `config` task observes the same snapshot again, which changes nothing.
/// Then `ConfigManager::user_write_due`: a write in flight, a change of mode due, a session limit
/// that became reached, a change of the start, or any change while [`restart_allows_user_write`]
/// allows its write.
pub fn restart_waits_for_user_write(
    config: &mut ConfigManager,
    latest: Option<(&UserSettings, Option<SessionLimitView>, bool)>,
    now_ms: u64,
) -> bool {
    if let Some((settings, limit, start_given)) = latest {
        let limit = limit.map(|view| view.limit);
        config.observe_user(now_ms, settings, limit, start_given);
    }
    config.user_write_due(now_ms)
}

/// Whether a change of the input token that was staged has not ended yet: it is in the manager until its
/// completion. Its client waits for the answer, and a revocation cut here would leave the token stored
/// (`m3-http-inputs` D2).
pub fn restart_waits_for_input_token(config: &ConfigManager) -> bool {
    config.input_token_pending()
}

/// At each check of a restart, before [`restart_waits_for_user_write`]: a user write that waits for
/// its delay (limits, session limit, schedule) or its rate limit (mode) is due at once, if it starts
/// while [`RESTART_WRITE_MIN_LEFT_MS`] are left (`m4-restart-saves-settings` D1, D2). `remaining_ms`
/// is [`SettleWait::remaining_ms`] at `now_ms`. `ready`: the storage can be written, and the
/// configuration has seen the state as of the request and every command applied since, so that no
/// older setting is stored.
pub fn restart_allows_user_write(
    config: &mut ConfigManager,
    now_ms: u64,
    remaining_ms: u64,
    ready: bool,
) {
    config.restart_allows_user_write(last_start_ms(now_ms, remaining_ms).filter(|_| ready));
}

/// The last moment at which a write may start before a restart; `None` once it has passed.
fn last_start_ms(now_ms: u64, remaining_ms: u64) -> Option<u64> {
    let spare_ms = remaining_ms.checked_sub(RESTART_WRITE_MIN_LEFT_MS)?;
    Some(now_ms.saturating_add(spare_ms))
}

/// The wait of a restart a user asked for (installer restart, a firmware switch): long enough for
/// a slow store in flight (3.3 s measured with a low heap), then an Off within its degraded bound
/// of 5000 ms. A store still not done is cut, as a power cut would: with failed storage the restart
/// is what the user tries (`m4-restart-waits` D1).
pub const RESTART_WAIT_MS: u64 = 10_000;
/// The wait of a restart made without a user (`m1-setup-network` D6, safety review 0.9 S1: the
/// timed restart after a setup join, and the restart of a join whose store verdict was lost):
/// far above the 5000 ms bound of a degraded Off store (`m1-config` D6), so a user's Off sent just
/// before it reaches flash first (I18).
pub const UNATTENDED_RESTART_WAIT_MS: u64 = 60_000;
/// How often the unattended restart checks its conditions again.
pub const UNATTENDED_RESTART_CHECK_MS: u64 = 1_000;
/// How often a requested restart checks its conditions again.
pub const RESTART_CHECK_MS: u64 = 10;

/// Who asked for a restart, which sets how long it waits for the configuration to settle
/// (firmware `restart.rs`). The conditions waited for are the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartKind {
    /// A user asked: [`RESTART_WAIT_MS`], checked every [`RESTART_CHECK_MS`].
    Requested,
    /// Nobody asked: [`UNATTENDED_RESTART_WAIT_MS`], checked every
    /// [`UNATTENDED_RESTART_CHECK_MS`].
    Unattended,
}

impl RestartKind {
    /// The longest wait, from the request or from the end of the last hold.
    pub const fn wait_ms(self) -> u64 {
        match self {
            RestartKind::Requested => RESTART_WAIT_MS,
            RestartKind::Unattended => UNATTENDED_RESTART_WAIT_MS,
        }
    }

    /// The period of the checks.
    pub const fn check_every_ms(self) -> u64 {
        match self {
            RestartKind::Requested => RESTART_CHECK_MS,
            RestartKind::Unattended => UNATTENDED_RESTART_CHECK_MS,
        }
    }

    /// When a wait that starts at `from_ms` gives up and restarts anyway.
    pub const fn give_up_at(self, from_ms: u64) -> u64 {
        from_ms.saturating_add(self.wait_ms())
    }
}

/// The kind a restart waits as at its wake: nobody asked for an unattended one, or the update
/// has switched (design D7, A30), which makes every restart after it patient, the installer's
/// included. Used by the firmware's restart task at its wake.
pub const fn restart_kind(unattended_requested: bool, switched: bool) -> RestartKind {
    if unattended_requested || switched {
        RestartKind::Unattended
    } else {
        RestartKind::Requested
    }
}

/// One check of the restart's wait before its log flush ([`SettleWait::check`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleCheck {
    /// The configuration settled: go on to the log flush.
    Settled,
    /// The bound passed with the configuration not settled: restart anyway, as a power cut would.
    GaveUp,
    /// Check again after this many ms.
    CheckAgainIn(u64),
}

/// The restart's wait before its log flush (firmware `restart.rs`), sans-IO: the firmware owns the
/// clock, the timer and the checks; this owns the bound. The bound runs from the request, or from
/// the end of the last hold, and is kept across the log flush.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettleWait {
    kind: RestartKind,
    /// Where the bound runs from: the request, or the end of the last hold.
    from_ms: u64,
    give_up_at_ms: u64,
}

impl SettleWait {
    /// A wait for a restart of `kind` requested at `t_req_ms`.
    pub const fn new(kind: RestartKind, t_req_ms: u64) -> Self {
        Self {
            kind,
            from_ms: t_req_ms,
            give_up_at_ms: kind.give_up_at(t_req_ms),
        }
    }

    /// Once the update's switch is done the wait is the patient one (change
    /// `m2-ota-not-while-charging`, design D7, I12): called at the task's wake and at each check
    /// with the live `Slots::is_switched()`. Never goes back to the short wait, and keeps the
    /// bound's start (the request, or the end of the last hold).
    pub fn patient_once_switched(&mut self, switched: bool) {
        if switched && self.kind == RestartKind::Requested {
            self.kind = RestartKind::Unattended;
            self.give_up_at_ms = self.kind.give_up_at(self.from_ms);
        }
    }

    /// The kind of restart waited for.
    pub const fn kind(&self) -> RestartKind {
        self.kind
    }

    /// Time left at `now_ms` before the wait gives up (0 once it has passed). A hold moves it
    /// forward ([`SettleWait::check`]).
    pub const fn remaining_ms(&self, now_ms: u64) -> u64 {
        self.give_up_at_ms.saturating_sub(now_ms)
    }

    /// One check at `now_ms`. `held`: a factory reset or the image mark holds the restart (the bound
    /// then starts again from `now_ms`). `settled` is called only when nothing holds; a settled
    /// configuration wins over a bound reached at the same moment.
    pub fn check(
        &mut self,
        now_ms: u64,
        held: bool,
        settled: impl FnOnce() -> bool,
    ) -> SettleCheck {
        if held {
            self.from_ms = now_ms;
            self.give_up_at_ms = self.kind.give_up_at(now_ms);
        } else if settled() {
            return SettleCheck::Settled;
        } else if now_ms >= self.give_up_at_ms {
            return SettleCheck::GaveUp;
        }
        SettleCheck::CheckAgainIn(self.kind.check_every_ms())
    }
}

/// Least time left in the restart's bound to ask for the meter flush, or to start a step of the
/// session history or a user write that is not urgent. An Off commanded during it is stored in that
/// time, even behind a slow meter store (`m4-restart-waits` D2).
pub const RESTART_WRITE_MIN_LEFT_MS: u64 = 5_000;

/// What the restart knows, at one check, of the time and the storage (firmware `restart.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlushInputs {
    /// [`SettleWait::remaining_ms`] now.
    pub remaining_ms: u64,
    /// The storage is read-only (at boot or latched since).
    pub read_only: bool,
    /// The restart's other conditions are clear at this check: every command applied is
    /// published and no configuration operation is in flight. The flush is decided only then,
    /// so a write a not yet published snapshot holds (an Off answered at its handler's
    /// deadline) is seen first and goes ahead of the meter store.
    pub others_clear: bool,
}

/// The restart's condition (5), the meter flush (`m2-phases-energy-meter` D5), sans-IO: one per
/// restart, kept across the log flush.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum EnergyFlush {
    /// Not asked yet: a user write is pending or the other conditions were not clear, and the
    /// gates held so far.
    #[default]
    Undecided,
    /// No flush for this restart: read-only storage, too little of the bound left, or
    /// `ConfigManager::flush_energy` refused (before the image mark, during a factory reset,
    /// nothing to save).
    Skipped,
    /// `flush_energy(t_req)` accepted: the restart waits for one meter store attempt.
    Asked,
}

impl EnergyFlush {
    /// One check at `now_ms` of the restart requested at `t_req_ms`, under the manager lock and
    /// after the latest settings were observed (`restart_waits_for_user_write`): whether condition
    /// (5) holds the restart now. The flush is asked for at most once, only when no user write is
    /// pending (a due one included), the other conditions are clear and the gates of
    /// [`FlushInputs`] pass; a gate that fails before then skips (5) for this restart. Once
    /// asked, (5) holds until one attempt started at or after `t_req_ms` has ended (stored or
    /// not) or nothing is left to save, and never during a factory reset (which drops the
    /// flush); the restart's bound still cuts it.
    pub fn holds(
        &mut self,
        config: &mut ConfigManager,
        t_req_ms: u64,
        inputs: FlushInputs,
    ) -> bool {
        if *self == EnergyFlush::Undecided {
            if inputs.read_only || inputs.remaining_ms < RESTART_WRITE_MIN_LEFT_MS {
                *self = EnergyFlush::Skipped;
            } else if inputs.others_clear && !config.user_write_pending() {
                *self = if config.flush_energy(t_req_ms) {
                    EnergyFlush::Asked
                } else {
                    EnergyFlush::Skipped
                };
            }
        }
        self.waits(config, t_req_ms)
    }

    /// The flush was asked and its attempt has not ended.
    fn waits(self, config: &ConfigManager, t_req_ms: u64) -> bool {
        self == EnergyFlush::Asked
            && !config.is_resetting()
            && !config.energy_attempt_ended_since(t_req_ms)
            && config.energy_save_pending()
    }

    /// Condition (6), the sessions that wait to be stored (`m4-session-history` D4): whether they
    /// hold the restart now. Call it at every check, right after [`EnergyFlush::holds`] and under the
    /// same lock: from the first one on, the manager starts a row only with the permission given here.
    /// It is given once the flush is skipped or over, for one step that starts while
    /// [`RESTART_WRITE_MIN_LEFT_MS`] are left: the step, then an Off that arrives during it.
    pub fn history_holds(
        self,
        config: &mut ConfigManager,
        t_req_ms: u64,
        now_ms: u64,
        remaining_ms: u64,
    ) -> bool {
        let over = self != EnergyFlush::Undecided && !self.waits(config, t_req_ms);
        config.restart_allows_history(last_start_ms(now_ms, remaining_ms).filter(|_| over))
    }
}

/// What the restart does after its log flush (firmware `restart.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFlush {
    Reset,
    /// A factory reset or the image mark holds the restart: wait again.
    Held,
    /// The configuration is no longer settled (a command answered during the flush): wait
    /// again, within the same bound.
    Unsettled,
}

/// The restart's last decision, made with no `.await` before the reset: the holds first, then,
/// unless the wait before the flush gave up at its bound (a reset then, as on a power cut,
/// without a check), the settle conditions again (`settled_now`, called only then).
pub fn after_log_flush(
    held: bool,
    gave_up: bool,
    settled_now: impl FnOnce() -> bool,
) -> AfterFlush {
    if held {
        AfterFlush::Held
    } else if gave_up || settled_now() {
        AfterFlush::Reset
    } else {
        AfterFlush::Unsettled
    }
}

/// Longest a factory reset may hold an accepted restart, from the first moment it held it
/// (safety review of tasks 6.1 and 6.2: a `config` task wedged in an `.await` keeps both cores
/// running, so the watchdog never ends such a hold). Cutting the reset then is safe: every prefix
/// of the erase is (`m1-config` D8), and the reset's Off keeps the charger paused until then.
pub const RESTART_HOLD_MAX_MS: u64 = 60_000;

/// Whether a hold that began at `held_since_ms` has lasted [`RESTART_HOLD_MAX_MS`]: the restart
/// then stops waiting for the reset (firmware `restart.rs`).
pub fn restart_hold_expired(held_since_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(held_since_ms) >= RESTART_HOLD_MAX_MS
}

/// 202 `{}`: restart and factory reset, sent before the restart or the erase.
pub fn render_accepted(buf: &mut [u8]) -> Result<Reply, BufferFull> {
    render::json(202, &EmptyDoc {}, buf)
}

/// What the glue does next.
#[derive(Debug)]
pub enum Progress<'a> {
    /// Poll again after yielding (a PIN step ran, or a wait is not over).
    Yield,
    /// `try_send` this to the charger loop, then poll again. If the channel is full call
    /// [`ResetFlow::queue_full`].
    Send(QueuedCommand),
    /// The pause is proven (or the link is down): answer 202 while holding the order, then
    /// drop it, which orders the erase. The latch stays set until the restart.
    Accepted(EraseOrder<'a>),
}

// One flow exists per reset and lives in its owner: no allocator to box the hash states into.
#[allow(clippy::large_enum_variant)]
enum Phase<'a> {
    Checking(PinCheck),
    /// `SetMode(Off)` queued under the latch; waiting for the reply until the deadline.
    Replying {
        hold: Exclusive<'a>,
        pending: Pending<'a>,
        deadline_ms: u64,
    },
    /// Off applied by `since_ms`; waiting for the proof of the pause.
    Stopping {
        hold: Exclusive<'a>,
        since_ms: u64,
    },
    Finished,
}

/// One factory reset in progress. Dropping it before [`Progress::Accepted`] ends the reset
/// and releases the latch.
#[must_use = "a dropped reset aborts"]
pub struct ResetFlow<'a> {
    slots: &'a Slots,
    phase: Phase<'a>,
}

impl fmt::Debug for ResetFlow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let phase = match self.phase {
            Phase::Checking(_) => "checking",
            Phase::Replying { .. } => "replying",
            Phase::Stopping { .. } => "stopping",
            Phase::Finished => "finished",
        };
        f.debug_struct("ResetFlow").field("phase", &phase).finish()
    }
}

impl<'a> ResetFlow<'a> {
    /// Admission of `POST /installer/factory-reset` up to the PIN check: 409 and 401 (session),
    /// 429 (lockout, a PIN write or check running), the body (400), then 503 `busy` while
    /// another reset holds the latch or the controller restarts. Nothing is counted for a 400 or a
    /// 503.
    pub fn begin(
        auth: &mut InstallerAuth,
        call: Gated<'_, FactoryReset, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
        slots: &'a Slots,
    ) -> Result<Self, ApiError> {
        let running = slots.is_latched() || slots.is_switched() || slots.controller_restarting();
        let check = auth.begin_factory_reset(call, authorization, now_ms, running)?;
        Ok(Self {
            slots,
            phase: Phase::Checking(check),
        })
    }

    /// The glue could not queue the `SetMode(Off)` ([`Progress::Send`]): nothing was applied.
    pub fn queue_full(self) -> ApiError {
        ApiError::Busy
    }

    /// Advances the reset. `snapshot` is the latest one core 1 published. Any error ends the
    /// reset with nothing erased and releases the latch.
    pub fn step(
        &mut self,
        auth: &mut InstallerAuth,
        snapshot: &Snapshot,
        now_ms: u64,
        max_iterations: u32,
    ) -> Result<Progress<'a>, ApiError> {
        self.advance(auth, snapshot, now_ms, Some(max_iterations))
    }

    /// [`ResetFlow::step`] without hashing, for a caller that keeps `auth` behind a lock and
    /// must not hash under it (firmware design D3, as [`InstallerAuth::settle_pin_check`]):
    /// each turn settles under the lock, then hashes with [`ResetFlow::hash`] outside it, with
    /// nothing in between, so a check taken over during a yield stops before its next step.
    pub fn settle(
        &mut self,
        auth: &mut InstallerAuth,
        snapshot: &Snapshot,
        now_ms: u64,
    ) -> Result<Progress<'a>, ApiError> {
        self.advance(auth, snapshot, now_ms, None)
    }

    /// Up to `max_iterations` of the PIN check's hash, with no lock held; then
    /// [`ResetFlow::settle`] takes the verdict. True while the flow checks the PIN (the caller
    /// then yields and settles again); false in every later phase, which waits for the
    /// charger and is settled at least on every new snapshot.
    pub fn hash(&mut self, max_iterations: u32) -> bool {
        match &mut self.phase {
            Phase::Checking(check) => {
                check.hash(max_iterations);
                true
            }
            _ => false,
        }
    }

    fn advance(
        &mut self,
        auth: &mut InstallerAuth,
        snapshot: &Snapshot,
        now_ms: u64,
        max_iterations: Option<u32>,
    ) -> Result<Progress<'a>, ApiError> {
        // Every arm either puts a phase back or ends the flow; on an error the latch is
        // released by the `Exclusive` dropped with the phase taken here.
        match core::mem::replace(&mut self.phase, Phase::Finished) {
            Phase::Checking(check) => self.check(auth, check, now_ms, max_iterations),
            Phase::Replying {
                hold,
                pending,
                deadline_ms,
            } => {
                if !pending.is_done() && now_ms <= deadline_ms {
                    self.phase = Phase::Replying {
                        hold,
                        pending,
                        deadline_ms,
                    };
                    return Ok(Progress::Yield);
                }
                pending.finish().into_result()?;
                self.phase = Phase::Stopping {
                    hold,
                    since_ms: now_ms,
                };
                Ok(Progress::Yield)
            }
            Phase::Stopping { hold, since_ms } => {
                if stopped(snapshot, since_ms, now_ms) {
                    return Ok(Progress::Accepted(hold.accept_erase()));
                }
                if now_ms.saturating_sub(since_ms) >= PAUSE_WAIT_MS {
                    return Err(ApiError::PauseNotConfirmed);
                }
                self.phase = Phase::Stopping { hold, since_ms };
                Ok(Progress::Yield)
            }
            Phase::Finished => Err(ApiError::Busy),
        }
    }

    fn check(
        &mut self,
        auth: &mut InstallerAuth,
        check: PinCheck,
        now_ms: u64,
        max_iterations: Option<u32>,
    ) -> Result<Progress<'a>, ApiError> {
        let step = match max_iterations {
            Some(n) => auth.step_pin_check(check, n, now_ms),
            None => auth.settle_pin_check(check, now_ms),
        };
        match step? {
            PinCheckStep::Pending(next) => {
                self.phase = Phase::Checking(next);
                Ok(Progress::Yield)
            }
            PinCheckStep::Matched(_) => {
                // Another reset latched during the check, or every slot is taken.
                let (hold, pending, queued) = self
                    .slots
                    .submit_exclusive(Command::SetMode(Mode::Off), now_ms)
                    .ok_or(ApiError::Busy)?;
                self.phase = Phase::Replying {
                    hold,
                    pending,
                    deadline_ms: queued.deadline_ms,
                };
                Ok(Progress::Send(queued))
            }
        }
    }
}

/// The pause is proven from a snapshot read after Off was applied (`since_ms`) and still fresh:
/// mode Off, and either the link down (nothing can be sent; Nova restarts with a closed gate),
/// or the controller asleep in a reading received after it accepted Nova's latest run command,
/// a `$FS`, and at or after `since_ms` (safety review of 4.6, S1). A reading from before that
/// answer proves nothing: a `$FE` in flight may be closing the relay, and a 0x01 or a fault
/// reading may predate the `$FS`. A disabled or faulted controller gets no `$FS` from Nova, so
/// its reset waits for the fault to clear (or ends in 503 `pause_not_confirmed`).
fn stopped(snapshot: &Snapshot, since_ms: u64, now_ms: u64) -> bool {
    let fresh = snapshot.read_at_ms >= since_ms
        && now_ms.saturating_sub(snapshot.read_at_ms) <= SNAPSHOT_MAX_AGE_MS;
    let s = &snapshot.state;
    if !fresh || s.settings.mode != Mode::Off {
        return false;
    }
    if s.link == LinkStatus::Down {
        return true;
    }
    let asleep = matches!(
        s.status,
        ChargeStatus::Paused { cause } if cause != PauseCause::Resuming
    );
    asleep && s.pause_confirmed_at_ms.is_some_and(|t| t >= since_ms)
}
