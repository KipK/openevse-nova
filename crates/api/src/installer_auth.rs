//! Installer PIN state, `POST /auth/pin` and the login admission (design D11, D12; task 4.4).
//!
//! Ownership: the firmware's network task (core 0) owns one [`InstallerAuth`]. It holds the
//! lockout, the sessions, a mirror of the PIN state and at most one PIN write (a first claim or
//! a change). The mirror is seeded from the config manager at boot and then changed only by the
//! completion of the write staged here; the only other credentials writer, a factory reset,
//! ends in a restart.
//!
//! A PIN write is a sans-IO state machine that the firmware drives with
//! [`InstallerAuth::poll_pin`]: check `current_pin` (a change only), hash the new PIN, hand the
//! credentials to the config manager, wait for its completion. Each poll runs at most
//! `max_iterations` PBKDF2 iterations, so the caller yields between steps. The write lives here
//! and not in the HTTP handler, so a client that disconnects cannot leave a claim reserved or a
//! verification uncounted: once accepted, a write runs to its end and its outcome is dropped if
//! nobody waits for it. There is no timeout: the manager ends every staged job with exactly one
//! completion. A restart drops everything in RAM; the manager's boot rules (`m1-config` D4) make
//! every prefix of a credentials write safe.
//!
//! While a write is pending, no other PIN check starts (login and change get 429), so a login
//! can never open a session with the PIN that a change is replacing. A pending first claim
//! counts as claimed: a second claim gets 409 `pin_already_set` (design D12).

use core::fmt;

use config::{Completion, ConfigManager, Credentials, PinRecord, PinStatus, StageError};

use crate::auth::{Authorized, LoginGate, PinGate};
use crate::dto::{LoginRequest, PinRequest};
use crate::error::ApiError;
use crate::lockout::{Lockout, Step, Verification};
use crate::pin::{HashError, PinHasher};
use crate::route::Gated;
use crate::session::Sessions;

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

fn new_hasher(pin: &str, salt: [u8; 16], iterations: u32) -> Result<PinHasher, ApiError> {
    PinHasher::new(pin.as_bytes(), salt, iterations).map_err(|e| match e {
        // The router already refused such a PIN with the same rule.
        HashError::Pin(_) => ApiError::InvalidField {
            field: "new_pin",
            min: Some(6),
            max: Some(32),
        },
        // A firmware iteration count the record validator refuses: nothing can be stored.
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

    pub fn lockout_mut(&mut self) -> &mut Lockout {
        &mut self.lockout
    }

    pub fn sessions_mut(&mut self) -> &mut Sessions {
        &mut self.sessions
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

    /// `POST /auth/login` up to the hash: the PIN-state checks, then the lockout, then the body.
    /// The caller steps the returned verification and opens a session with its `PinMatched`.
    /// A body refused here (400) frees the lockout slot and does not count.
    pub fn begin_login(
        &mut self,
        call: Gated<'_, LoginRequest, LoginGate>,
        now_ms: u64,
    ) -> Result<Verification, ApiError> {
        if matches!(self.pin, Pin::RecoveryRequired) {
            return Err(ApiError::RecoveryRequired);
        }
        if self.write.is_some() {
            return Err(ApiError::LockedOut { retry_after_s: 1 });
        }
        let Pin::Claimed(record) = &self.pin else {
            return Err(ApiError::PinNotSet);
        };
        let gate = LoginGate::new(self.lockout.begin(now_ms)?);
        match call.open(&gate) {
            Ok(request) => Ok(Verification::new(
                gate.into_attempt(),
                record,
                request.pin.as_bytes(),
            )),
            Err(e) => {
                self.lockout.release(gate.into_attempt());
                Err(e)
            }
        }
    }

    /// `POST /auth/pin` up to its acceptance (design D12). Refusals, in order:
    /// - 409 `recovery_required`, whatever else the request holds;
    /// - unclaimed: 409 `pin_already_set` while a claim is pending, then the body (400, 422);
    /// - claimed: 401 without a live session, 429 while a PIN write or check runs or while
    ///   locked, then the body (400, also for a missing `current_pin`; 422).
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

    /// The result of `ConfigManager::stage_credentials` for the last [`PinPoll::Stage`].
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

    /// A completion from the config manager. Only the credentials ones matter here: this
    /// module is the only one that stages credentials.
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
