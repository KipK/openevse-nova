//! Factory reset and restart (design D3 "Factory reset", D4; task 4.6), as a sans-IO state
//! machine driven by the network task.
//!
//! The flow, one [`ResetFlow::step`] per poll:
//! 1. the current PIN is checked through the installer lockout, so a reset counts like a login
//!    ([`InstallerAuth::begin_factory_reset`]; 409, 401, 429 and only then the body);
//! 2. on a match the [`ResetLatch`] is taken (a second reset gets 503 `busy`) and `SetMode(Off)`
//!    goes through [`Slots`] like any core command ([`Progress::Send`]);
//! 3. up to [`PAUSE_WAIT_MS`] after the reply, a fresh snapshot must show mode Off and the
//!    controller stopped, or the link down; else 503 `pause_not_confirmed` and nothing is
//!    erased (mode Off stays);
//! 4. [`Progress::Accepted`]: the glue answers 202, then calls `ConfigManager::factory_reset`.
//!
//! **Latch.** From the PIN match to the restart, [`ResetLatch::admit_user_command`] answers 503
//! `busy`, and the glue asks it before queueing any command from HTTP, MQTT, HA, the front
//! button or a scheduler. A handler checks it and queues in one poll without awaiting, and the
//! channel is FIFO, so every command that passed the check precedes the reset's `SetMode(Off)`
//! and has been applied when the snapshot that step 3 accepts is read. The latch is released
//! only if the reset ends without erasing (any error, or the flow dropped because the client
//! left).

use core::cell::Cell;
use core::fmt;

use critical_section::Mutex;
use evse_core::charger::{ChargeStatus, Command, LinkStatus, Mode, PauseCause, PausedBy};

use crate::auth::Authorized;
use crate::error::ApiError;
use crate::installer_auth::{InstallerAuth, PinCheck, PinCheckStep};
use crate::queue::{Pending, QueuedCommand, Slots};
use crate::render::{self, BufferFull, EmptyDoc, Reply};
use crate::route::{FactoryReset, Gated};
use crate::state::{Snapshot, SNAPSHOT_MAX_AGE_MS};

/// How long the controller has, from the reply to `SetMode(Off)`, to stop charging.
pub const PAUSE_WAIT_MS: u64 = 10_000;

/// Set while a factory reset owns the charger, until the restart.
#[derive(Debug)]
pub struct ResetLatch {
    active: Mutex<Cell<bool>>,
}

impl Default for ResetLatch {
    fn default() -> Self {
        Self::new()
    }
}

impl ResetLatch {
    pub const fn new() -> Self {
        Self {
            active: Mutex::new(Cell::new(false)),
        }
    }

    pub fn is_active(&self) -> bool {
        critical_section::with(|cs| self.active.borrow(cs).get())
    }

    /// 503 `busy` while a factory reset runs. Every source of settings or commands asks this
    /// before queueing anything.
    pub fn admit_user_command(&self) -> Result<(), ApiError> {
        if self.is_active() {
            Err(ApiError::Busy)
        } else {
            Ok(())
        }
    }

    fn acquire(&self) -> bool {
        critical_section::with(|cs| !self.active.borrow(cs).replace(true))
    }

    fn release(&self) {
        critical_section::with(|cs| self.active.borrow(cs).set(false));
    }
}

/// Proof that a restart was accepted: the glue answers 202 `{}` (see [`render_accepted`]) and
/// then restarts. Sessions and the lockout are lost with it.
#[derive(Debug)]
#[must_use = "the glue restarts after the response"]
pub struct Restart(());

/// `POST /installer/restart`: 409, 401, then the body (400), and 503 `busy` while a factory
/// reset runs, since a restart would cut the erase short.
pub fn restart(
    auth: &mut InstallerAuth,
    call: Gated<'_, (), Authorized>,
    authorization: Option<&[u8]>,
    now_ms: u64,
    latch: &ResetLatch,
) -> Result<Restart, ApiError> {
    let authorized = auth.authorize(authorization, now_ms)?;
    call.open(&authorized)?;
    latch.admit_user_command()?;
    Ok(Restart(()))
}

/// 202 `{}`: restart and factory reset, sent before the restart or the erase.
pub fn render_accepted(buf: &mut [u8]) -> Result<Reply, BufferFull> {
    render::json(202, &EmptyDoc {}, buf)
}

/// What the glue does next.
#[derive(Debug)]
pub enum Progress {
    /// Poll again after yielding (a PIN step ran, or a wait is not over).
    Yield,
    /// `try_send` this to the charger loop, then poll again. If the channel is full call
    /// [`ResetFlow::queue_full`].
    Send(QueuedCommand),
    /// Charging has stopped (or the link is down): answer 202, then call
    /// `ConfigManager::factory_reset`. The latch stays set until the restart.
    Accepted,
}

// One flow exists per reset and lives in its owner: no allocator to box the hash states into.
#[allow(clippy::large_enum_variant)]
enum Phase<'a> {
    Checking(PinCheck),
    /// `SetMode(Off)` sent; waiting for the reply until the deadline.
    Replying(Pending<'a>, u64),
    /// Off applied by `since_ms`; waiting for the controller to stop.
    Stopping {
        since_ms: u64,
    },
    Finished,
}

/// One factory reset in progress. Dropping it before [`Progress::Accepted`] ends the reset
/// and releases the latch.
#[must_use = "a dropped reset aborts"]
pub struct ResetFlow<'a> {
    slots: &'a Slots,
    latch: &'a ResetLatch,
    phase: Phase<'a>,
    holds_latch: bool,
}

impl fmt::Debug for ResetFlow<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResetFlow")
            .field("holds_latch", &self.holds_latch)
            .finish_non_exhaustive()
    }
}

impl Drop for ResetFlow<'_> {
    fn drop(&mut self) {
        if self.holds_latch {
            self.latch.release();
        }
    }
}

impl<'a> ResetFlow<'a> {
    /// Admission of `POST /installer/factory-reset` up to the PIN check: 409 and 401 (session),
    /// 429 (lockout, a PIN write or check running), then the body (400; nothing is counted).
    pub fn begin(
        auth: &mut InstallerAuth,
        call: Gated<'_, FactoryReset, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
        slots: &'a Slots,
        latch: &'a ResetLatch,
    ) -> Result<Self, ApiError> {
        let check = auth.begin_factory_reset(call, authorization, now_ms)?;
        Ok(Self {
            slots,
            latch,
            phase: Phase::Checking(check),
            holds_latch: false,
        })
    }

    /// The glue could not queue the `SetMode(Off)` ([`Progress::Send`]): nothing was applied.
    pub fn queue_full(self) -> ApiError {
        ApiError::Busy
    }

    /// Advances the reset. `snapshot` is the latest one core 1 published. Any error ends the
    /// reset with nothing erased.
    pub fn step(
        &mut self,
        auth: &mut InstallerAuth,
        snapshot: &Snapshot,
        now_ms: u64,
        max_iterations: u32,
    ) -> Result<Progress, ApiError> {
        match core::mem::replace(&mut self.phase, Phase::Finished) {
            Phase::Checking(check) => self.check(auth, check, now_ms, max_iterations),
            Phase::Replying(pending, deadline_ms) => {
                if !pending.is_done() && now_ms <= deadline_ms {
                    self.phase = Phase::Replying(pending, deadline_ms);
                    return Ok(Progress::Yield);
                }
                pending.finish().into_result()?;
                self.phase = Phase::Stopping { since_ms: now_ms };
                Ok(Progress::Yield)
            }
            Phase::Stopping { since_ms } => {
                if stopped(snapshot, since_ms, now_ms) {
                    // The erase follows: the latch stays set until the restart.
                    self.holds_latch = false;
                    return Ok(Progress::Accepted);
                }
                if now_ms.saturating_sub(since_ms) >= PAUSE_WAIT_MS {
                    return Err(ApiError::PauseNotConfirmed);
                }
                self.phase = Phase::Stopping { since_ms };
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
        max_iterations: u32,
    ) -> Result<Progress, ApiError> {
        match auth.step_pin_check(check, max_iterations, now_ms)? {
            PinCheckStep::Pending(next) => {
                self.phase = Phase::Checking(next);
                Ok(Progress::Yield)
            }
            PinCheckStep::Matched(_) => {
                if !self.latch.acquire() {
                    return Err(ApiError::Busy);
                }
                self.holds_latch = true;
                let (pending, queued) = self
                    .slots
                    .submit(Command::SetMode(Mode::Off), now_ms)
                    .ok_or(ApiError::Busy)?;
                self.phase = Phase::Replying(pending, queued.deadline_ms);
                Ok(Progress::Send(queued))
            }
        }
    }
}

/// The controller is known not to be charging, from a snapshot read after Off was applied.
/// `Connected` and `Resuming` do not count: either can still go on to charge.
fn stopped(snapshot: &Snapshot, since_ms: u64, now_ms: u64) -> bool {
    let fresh = snapshot.read_at_ms >= since_ms
        && now_ms.saturating_sub(snapshot.read_at_ms) <= SNAPSHOT_MAX_AGE_MS;
    let s = &snapshot.state;
    let not_charging = match s.status {
        ChargeStatus::Disconnected | ChargeStatus::Disabled | ChargeStatus::Fault { .. } => true,
        ChargeStatus::Paused { by } => by != PausedBy::Nova(PauseCause::Resuming),
        ChargeStatus::Unknown | ChargeStatus::Connected | ChargeStatus::Charging => false,
    };
    fresh && s.settings.mode == Mode::Off && (s.link == LinkStatus::Down || not_charging)
}
