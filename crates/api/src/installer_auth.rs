//! Installer PIN state, `POST /auth/pin`, login and logout (design D11, D12; task 4.4).
//!
//! Ownership: the firmware's network task (core 0) owns one [`InstallerAuth`]. It holds the
//! lockout, the sessions, a mirror of the PIN state and at most one PIN write (a first claim or
//! a change). The mirror is seeded from the config manager at boot and then changed only by the
//! completion of the write staged here; the only other credentials writer, a factory reset,
//! ends in a restart.
//!
//! **Root of trust.** Every PIN check runs here, against the stored record: login
//! ([`InstallerAuth::begin_login`], [`InstallerAuth::step_login`]), PIN change
//! ([`InstallerAuth::set_pin`]) and the current-PIN check of the factory reset
//! ([`InstallerAuth::begin_factory_reset`], [`InstallerAuth::step_pin_check`]), which reads
//! `current_pin` only from the routed request, behind a session. The lockout, the verification
//! constructor and `Sessions::login` are crate-private, and nothing here hands out the lockout or the sessions,
//! so code outside the crate cannot verify a made-up record nor open a session without the PIN.
//! A login's match and its session are made in one call, so no PIN change can complete between.
//!
//! These compile outside the crate:
//! ```
//! let config = config::ConfigManager::load(&[], [0; 3]);
//! let _auth = api::installer_auth::InstallerAuth::from_config(&config);
//! let _lockout = api::lockout::Lockout::new();
//! let _sessions = api::session::Sessions::new();
//! ```
//! but every step of the forging path does not:
//! ```compile_fail,E0624
//! let mut lockout = api::lockout::Lockout::new();
//! let _attempt = lockout.begin(0); // crate-private
//! ```
//! ```compile_fail,E0624
//! let record: config::PinRecord = todo!();
//! let _ = api::lockout::Verification::new(todo!(), &record, b"000000"); // crate-private
//! ```
//! ```compile_fail,E0624
//! let matched: api::lockout::PinMatched = todo!();
//! let _ = api::session::Sessions::new().login(matched, [0; 16], 0); // crate-private
//! ```
//! ```compile_fail,E0599
//! let config = config::ConfigManager::load(&[], [0; 3]);
//! let mut auth = api::installer_auth::InstallerAuth::from_config(&config);
//! let _ = auth.lockout_mut(); // no such accessor
//! ```
//!
//! **PIN write.** A sans-IO state machine that the firmware drives with
//! [`InstallerAuth::poll_pin`]: check `current_pin` (a change only), hash the new PIN, hand the
//! credentials to the config manager, wait for its completion. Each poll runs at most
//! `max_iterations` PBKDF2 iterations, so the caller yields between steps. The write lives here
//! and not in the HTTP handler, so a client that disconnects cannot leave a claim reserved or a
//! verification uncounted: once accepted, a write runs to its end and its outcome is dropped if
//! nobody waits for it. There is no timeout: the manager ends every staged job with exactly one
//! completion. A restart drops everything in RAM; the manager's boot rules (`m1-config` D4) make
//! every prefix of a credentials write safe.
//!
//! **Firmware obligation.** A [`PinPoll::Stage`] must reach `ConfigManager::stage_credentials`,
//! with its result reported through [`InstallerAuth::staged`] (a full channel is reported as
//! `Err(StageError::Busy)`), and the manager's completions must reach
//! [`InstallerAuth::completed`]. A dropped `Stage` leaves the write waiting forever: every
//! login, PIN change and PIN check then answers 429 until a restart. The handshake is kept,
//! rather than `poll_pin` taking the manager, because the manager is owned by the flash-writer
//! task (`m1-config` D1), whose flash operations must not block the network task.
//!
//! While a write is pending, no other PIN check starts (429), so a login can never open a
//! session with the PIN that a change is replacing. A pending first claim counts as claimed: a
//! second claim gets 409 `pin_already_set` (design D12).

use core::fmt;

use config::{Completion, ConfigManager, Credentials, PinRecord, PinStatus, StageError};

use crate::auth::{Authorized, LoginGate, PinGate};
use crate::dto::{LoginRequest, PinRequest};
use crate::error::ApiError;
use crate::lockout::{Lockout, PinMatched, Step, Verification};
use crate::pin::{HashError, PinError, PinHasher};
use crate::route::{FactoryReset, Gated};
use crate::session::{Sessions, Token};

/// Proof that the unit is unclaimed and no claim is pending. Only this module builds one; it
/// opens a [`PinGate`] for a first PIN.
#[derive(Debug)]
pub struct Unclaimed(());

/// Names one accepted PIN write; its outcome echoes it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinTicket(u32);

/// What [`InstallerAuth::poll_pin`] asks of the firmware.
#[derive(Debug)]
pub enum PinPoll {
    /// No write, or the write waits for the config manager.
    Idle,
    /// A step ran; yield, then poll again.
    Yield,
    /// Hand these to `ConfigManager::stage_credentials`, report its result with
    /// [`InstallerAuth::staged`] and the job's completion with [`InstallerAuth::completed`].
    Stage(Credentials),
    /// The write ended; the slot is free again. `Ok` is 200 `{}`.
    Done(PinTicket, Result<(), ApiError>),
}

/// A login whose PIN is being checked; step it with [`InstallerAuth::step_login`]. Dropping it
/// (the client went away) holds the lockout slot until the lease ends, then counts a failure.
#[must_use = "a dropped login holds the lockout slot until its lease ends"]
pub struct Login(Verification);

/// Result of one [`InstallerAuth::step_login`] that did not refuse the PIN.
#[allow(clippy::large_enum_variant)] // returned by value; no allocator to box into
#[derive(Debug)]
pub enum LoginStep {
    Pending(Login),
    /// The PIN matched: a session was opened. Send the token once, in the 200.
    Session(Token),
}

/// The factory reset's check of the current PIN (task 4.6); step it with
/// [`InstallerAuth::step_pin_check`].
#[must_use = "a dropped check holds the lockout slot until its lease ends"]
pub struct PinCheck(Verification);

/// Result of one [`InstallerAuth::step_pin_check`] that did not refuse the PIN.
#[allow(clippy::large_enum_variant)] // as `LoginStep`
#[derive(Debug)]
pub enum PinCheckStep {
    Pending(PinCheck),
    /// The current PIN matched; the lockout count was reset.
    Matched(PinMatched),
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Login(..)")
    }
}

impl fmt::Debug for PinCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PinCheck(..)")
    }
}

enum Pin {
    Unclaimed,
    Claimed(PinRecord),
    RecoveryRequired,
}

// One write exists at a time and lives in its owner: no allocator to box the hash states into.
#[allow(clippy::large_enum_variant)]
enum Phase {
    /// A change: `current_pin` under check. The hasher holds the new PIN as keyed HMAC states,
    /// not as text.
    Verifying {
        verification: Verification,
        hasher: PinHasher,
    },
    Hashing(PinHasher),
    /// Staged with the manager; waiting for its completion.
    Writing(PinRecord),
    Done(Result<(), ApiError>),
}

impl Phase {
    fn name(&self) -> &'static str {
        match self {
            Self::Verifying { .. } => "verifying",
            Self::Hashing(_) => "hashing",
            Self::Writing(_) => "writing",
            Self::Done(_) => "done",
        }
    }
}

struct PinWrite {
    ticket: PinTicket,
    /// A change revokes every session when stored; a first claim has none to revoke.
    change: bool,
    phase: Phase,
}

/// See the module documentation. `Debug` shows no PIN, hash, salt or token.
pub struct InstallerAuth {
    lockout: Lockout,
    sessions: Sessions,
    pin: Pin,
    write: Option<PinWrite>,
    next_ticket: u32,
}

impl fmt::Debug for InstallerAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InstallerAuth")
            .field("pin_status", &self.pin_status())
            .field("write", &self.write.as_ref().map(|w| w.phase.name()))
            .field("sessions", &self.sessions)
            .finish()
    }
}

/// The 422 of a new PIN: length bounds for a wrong length, none for a character outside
/// printable ASCII. An iteration count the record validator refuses is a firmware fault:
/// nothing can be stored.
fn new_hasher(pin: &str, salt: [u8; 16], iterations: u32) -> Result<PinHasher, ApiError> {
    PinHasher::new(pin.as_bytes(), salt, iterations).map_err(|e| match e {
        HashError::Pin(PinError::Length) => ApiError::InvalidField {
            field: "new_pin",
            min: Some(6),
            max: Some(32),
        },
        HashError::Pin(PinError::Character) => ApiError::InvalidField {
            field: "new_pin",
            min: None,
            max: None,
        },
        HashError::Iterations(_) => ApiError::StorageError,
    })
}

fn stage_error(e: StageError) -> ApiError {
    match e {
        StageError::RecoveryRequired => ApiError::RecoveryRequired,
        StageError::Busy | StageError::Resetting => ApiError::Busy,
        // Unreachable: the hasher builds a record the validator accepts, and credentials need
        // no claim.
        StageError::Invalid(_) | StageError::NotClaimed => ApiError::StorageError,
    }
}

impl InstallerAuth {
    /// At boot, from the loaded configuration.
    pub fn from_config(config: &ConfigManager) -> Self {
        let pin = match (config.pin_status(), config.credentials()) {
            (PinStatus::Claimed, Some(c)) => Pin::Claimed(c.installer_pin.clone()),
            (PinStatus::Unclaimed, _) => Pin::Unclaimed,
            // Claimed without readable credentials cannot come from `load`; fail closed.
            _ => Pin::RecoveryRequired,
        };
        Self {
            lockout: Lockout::new(),
            sessions: Sessions::new(),
            pin,
            write: None,
            next_ticket: 0,
        }
    }

    /// For the state document: a pending first claim already counts as claimed.
    pub fn pin_status(&self) -> PinStatus {
        match self.pin {
            Pin::Unclaimed if self.write.is_some() => PinStatus::Claimed,
            Pin::Unclaimed => PinStatus::Unclaimed,
            Pin::Claimed(_) => PinStatus::Claimed,
            Pin::RecoveryRequired => PinStatus::RecoveryRequired,
        }
    }

    /// Access to an installer resource: 409 `pin_not_set` on an unclaimed unit, 409
    /// `recovery_required` when the credentials are lost, else a live session or 401.
    pub fn authorize(
        &mut self,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<Authorized, ApiError> {
        match self.pin_status() {
            PinStatus::Unclaimed => Err(ApiError::PinNotSet),
            PinStatus::RecoveryRequired => Err(ApiError::RecoveryRequired),
            PinStatus::Claimed => self.sessions.authorize(authorization, now_ms),
        }
    }

    /// `POST /auth/logout`: ends the session the header names (401 if none).
    pub fn logout(&mut self, authorization: Option<&[u8]>, now_ms: u64) -> Result<(), ApiError> {
        self.sessions.logout(authorization, now_ms)
    }

    /// The PIN-state and lockout checks shared by every PIN check (design D4 order):
    /// 409 `recovery_required`, 429 while a PIN write is pending, 409 `pin_not_set`, then the
    /// lockout (429). On success the lockout slot is held.
    fn admit(&mut self, now_ms: u64) -> Result<(LoginGate, &PinRecord), ApiError> {
        if matches!(self.pin, Pin::RecoveryRequired) {
            return Err(ApiError::RecoveryRequired);
        }
        if self.write.is_some() {
            return Err(ApiError::LockedOut { retry_after_s: 1 });
        }
        let Pin::Claimed(record) = &self.pin else {
            return Err(ApiError::PinNotSet);
        };
        Ok((LoginGate::new(self.lockout.begin(now_ms)?), record))
    }

    /// [`Self::admit`], then `open` reads the body (and may refuse the request for another
    /// reason). A refusal there frees the lockout slot and counts nothing; otherwise the PIN
    /// that `pin` names is checked against the stored record.
    fn verify_body<T>(
        &mut self,
        now_ms: u64,
        open: impl FnOnce(&LoginGate) -> Result<T, ApiError>,
        pin: fn(&T) -> &[u8],
    ) -> Result<Verification, ApiError> {
        let (gate, record) = self.admit(now_ms)?;
        match open(&gate) {
            Ok(body) => Ok(Verification::new(gate.into_attempt(), record, pin(&body))),
            Err(e) => {
                self.lockout.release(gate.into_attempt());
                Err(e)
            }
        }
    }

    /// `POST /auth/login` up to the hash: [`Self::admit`], then the body. A body refused here
    /// (400) frees the lockout slot and does not count.
    pub fn begin_login(
        &mut self,
        call: Gated<'_, LoginRequest, LoginGate>,
        now_ms: u64,
    ) -> Result<Login, ApiError> {
        self.verify_body(now_ms, |gate| call.open(gate), |r| r.pin.as_bytes())
            .map(Login)
    }

    /// Runs up to `max_iterations` of a login. A wrong PIN is 401 `wrong_pin` and counted; a
    /// match opens a session at once, drawing its 16 bytes from `random` (the hardware RNG).
    pub fn step_login(
        &mut self,
        login: Login,
        max_iterations: u32,
        now_ms: u64,
        random: impl FnOnce() -> [u8; 16],
    ) -> Result<LoginStep, ApiError> {
        match login.0.step(&mut self.lockout, max_iterations, now_ms) {
            Step::Pending(v) => Ok(LoginStep::Pending(Login(v))),
            Step::Matched(m) => Ok(LoginStep::Session(self.sessions.login(m, random(), now_ms))),
            Step::Wrong => Err(ApiError::WrongPin),
        }
    }

    /// `POST /installer/factory-reset` up to the hash of `current_pin`, with the refusal order
    /// of every installer route: 409 (PIN state), 401, 429 (a PIN write pending, lockout, a
    /// verification running), then the body (400), then 503 `busy` when `reset_running` (a
    /// factory reset already holds the command path). A 400 or 503 frees the lockout slot and
    /// counts nothing, so a second reset neither hashes nor touches the lockout count. The check
    /// counts against the lockout like a login.
    pub fn begin_factory_reset(
        &mut self,
        call: Gated<'_, FactoryReset, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
        reset_running: bool,
    ) -> Result<PinCheck, ApiError> {
        let authorized = self.authorize(authorization, now_ms)?;
        let open = |_: &LoginGate| {
            let request = call.open(&authorized)?;
            if reset_running {
                return Err(ApiError::Busy);
            }
            Ok(request)
        };
        self.verify_body(now_ms, open, |r| r.current_pin.as_bytes())
            .map(PinCheck)
    }

    /// Runs up to `max_iterations` of a PIN check. A wrong PIN is 401 `wrong_pin` and counted.
    pub fn step_pin_check(
        &mut self,
        check: PinCheck,
        max_iterations: u32,
        now_ms: u64,
    ) -> Result<PinCheckStep, ApiError> {
        match check.0.step(&mut self.lockout, max_iterations, now_ms) {
            Step::Pending(v) => Ok(PinCheckStep::Pending(PinCheck(v))),
            Step::Matched(m) => Ok(PinCheckStep::Matched(m)),
            Step::Wrong => Err(ApiError::WrongPin),
        }
    }

    /// `POST /auth/pin` up to its acceptance (design D12). Refusals, in order:
    /// - 409 `recovery_required`, whatever else the request holds;
    /// - unclaimed: 409 `pin_already_set` while a claim is pending, then the body (400, then
    ///   422 for the new PIN);
    /// - claimed: 401 without a live session, 429 while a PIN write or check runs or while
    ///   locked, then the body: 400 (also for a missing `current_pin`), then 422 for the new
    ///   PIN. A refused body frees the lockout slot before `current_pin` is checked: nothing is
    ///   counted and nothing is learnt about the current PIN.
    ///
    /// `salt` is 16 fresh bytes from the hardware RNG and `iterations` the firmware's count for
    /// new records. On acceptance, drive the write with [`InstallerAuth::poll_pin`] until it
    /// yields `Done` with the returned ticket.
    pub fn set_pin(
        &mut self,
        call: Gated<'_, PinRequest, PinGate>,
        authorization: Option<&[u8]>,
        now_ms: u64,
        salt: [u8; 16],
        iterations: u32,
    ) -> Result<PinTicket, ApiError> {
        match &self.pin {
            Pin::RecoveryRequired => Err(ApiError::RecoveryRequired),
            Pin::Unclaimed if self.write.is_some() => Err(ApiError::PinAlreadySet),
            Pin::Unclaimed => {
                let request = call.open(&PinGate::claim(Unclaimed(())))?;
                let hasher = new_hasher(&request.new_pin, salt, iterations)?;
                // From here the unit counts as claimed (the write slot is taken).
                Ok(self.accept(false, Phase::Hashing(hasher)))
            }
            Pin::Claimed(record) => {
                let session = self.sessions.authorize(authorization, now_ms)?;
                if self.write.is_some() {
                    return Err(ApiError::LockedOut { retry_after_s: 1 });
                }
                let attempt = self.lockout.begin(now_ms)?;
                let parsed = call.open(&PinGate::change(session)).and_then(|r| {
                    let current = r.current_pin.ok_or(ApiError::InvalidBody)?;
                    Ok((current, new_hasher(&r.new_pin, salt, iterations)?))
                });
                let (current, hasher) = match parsed {
                    Ok(p) => p,
                    Err(e) => {
                        self.lockout.release(attempt);
                        return Err(e);
                    }
                };
                let verification = Verification::new(attempt, record, current.as_bytes());
                Ok(self.accept(
                    true,
                    Phase::Verifying {
                        verification,
                        hasher,
                    },
                ))
            }
        }
    }

    fn accept(&mut self, change: bool, phase: Phase) -> PinTicket {
        debug_assert!(self.write.is_none(), "a second PIN write was accepted");
        let ticket = PinTicket(self.next_ticket);
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.write = Some(PinWrite {
            ticket,
            change,
            phase,
        });
        ticket
    }

    /// Advances the pending write by at most `max_iterations` PBKDF2 iterations.
    pub fn poll_pin(&mut self, now_ms: u64, max_iterations: u32) -> PinPoll {
        let Some(mut write) = self.write.take() else {
            return PinPoll::Idle;
        };
        let (phase, poll) = match write.phase {
            Phase::Verifying {
                verification,
                hasher,
            } => match verification.step(&mut self.lockout, max_iterations, now_ms) {
                Step::Pending(verification) => (
                    Phase::Verifying {
                        verification,
                        hasher,
                    },
                    PinPoll::Yield,
                ),
                Step::Matched(_) => (Phase::Hashing(hasher), PinPoll::Yield),
                Step::Wrong => return PinPoll::Done(write.ticket, Err(ApiError::WrongPin)),
            },
            Phase::Hashing(mut hasher) => match hasher.step(max_iterations) {
                None => (Phase::Hashing(hasher), PinPoll::Yield),
                Some(record) => {
                    let credentials = Credentials {
                        installer_pin: record.clone(),
                    };
                    (Phase::Writing(record), PinPoll::Stage(credentials))
                }
            },
            Phase::Writing(record) => (Phase::Writing(record), PinPoll::Idle),
            Phase::Done(result) => return PinPoll::Done(write.ticket, result),
        };
        write.phase = phase;
        self.write = Some(write);
        poll
    }

    /// The result of `ConfigManager::stage_credentials` for the last [`PinPoll::Stage`]. A
    /// refusal ends the write: 409 `recovery_required`, 503 `busy` (a factory reset runs, or
    /// another credentials job is queued) or 503 `storage_error`.
    pub fn staged(&mut self, result: Result<(), StageError>) {
        let Err(e) = result else { return };
        let Some(write) = self.write.as_mut() else {
            return;
        };
        if matches!(write.phase, Phase::Writing(_)) {
            if e == StageError::RecoveryRequired {
                self.pin = Pin::RecoveryRequired;
            }
            write.phase = Phase::Done(Err(stage_error(e)));
        }
    }

    /// A completion from the config manager. Only the credentials ones matter here, and only
    /// while a write waits for one: this module is the only one that stages credentials.
    pub fn completed(&mut self, completion: Completion) {
        let stored = match completion {
            Completion::CredentialsStored => true,
            Completion::CredentialsRefused => false,
            _ => return,
        };
        let Some(write) = self.write.as_mut() else {
            return;
        };
        let Phase::Writing(record) = &write.phase else {
            return;
        };
        if stored {
            self.pin = Pin::Claimed(record.clone());
            if write.change {
                self.sessions.revoke_all();
            }
            write.phase = Phase::Done(Ok(()));
        } else {
            // A first claim is released with the slot: the mirror is still unclaimed.
            write.phase = Phase::Done(Err(ApiError::StorageError));
        }
    }
}

#[cfg(test)]
mod tests;
