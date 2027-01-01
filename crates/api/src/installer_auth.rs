//! Installer PIN state, `POST /auth/pin`, login and logout (design D11, D12; task 4.4), and the
//! pages that do not ask for the PIN (`m3-settings-by-subject` D2, D6).
//!
//! Ownership: the firmware's network task (core 0) owns one [`InstallerAuth`]. It holds the
//! lockout, the sessions, a mirror of the credentials record (the PIN and the open pages) and at
//! most one PIN write (a first claim, a change of the PIN or a change of the open pages: one record,
//! so one slot). The mirror is seeded from the config manager at boot and then changed only by the
//! completion of the write staged here; the only other credentials writer, a factory reset,
//! ends in a restart.
//!
//! **Root of trust.** Every PIN check runs here, against the stored record: login
//! ([`InstallerAuth::begin_login`], [`InstallerAuth::step_login`]), PIN change
//! ([`InstallerAuth::set_pin`]) and the current-PIN check of the factory reset
//! ([`InstallerAuth::begin_factory_reset`], [`InstallerAuth::step_pin_check`]) and of a change of the
//! input token ([`InstallerAuth::begin_token_change`]), which read `current_pin` only from the routed
//! request, behind a session. The lockout, the verification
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
//! [`InstallerAuth::poll_pin`]: check `current_pin` (a change only), hash the new PIN if there is
//! one, hand the credentials to the config manager, wait for its completion. Each poll runs at most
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
//! **Hashing outside a lock.** The firmware keeps this type behind a lock that a hash step must
//! not hold (firmware design D3: a hold spins the other core). So every PBKDF2 step can also run
//! on state the caller owns, with no `InstallerAuth` at hand: [`Login::hash`] then
//! [`InstallerAuth::settle_login`], [`PinCheck::hash`] then [`InstallerAuth::settle_pin_check`],
//! [`TokenCheck::hash`] then [`InstallerAuth::settle_token_change`],
//! and for the PIN write [`InstallerAuth::take_pin_work`], [`PinWork::hash`],
//! [`InstallerAuth::put_pin_work`]. The `settle_*` and `take_*` calls hash nothing; the verdicts
//! and the lockout stay in here. `step_login`, `step_pin_check` and `poll_pin` are the same
//! machinery run in one call, for a caller without such a lock (the host tests).
//!
//! While a write is pending, no other PIN check starts (429), so a login can never open a
//! session with the PIN that a change is replacing. A pending first claim counts as claimed: a
//! second claim gets 409 `pin_already_set` (design D12).

use core::fmt;

use config::{Completion, ConfigManager, Credentials, Pages, PinRecord, PinStatus, StageError};
use rapi::{ConsoleCommand, InstallerCommand};

use crate::auth::{Access, Authorized, GrantedCommand, LoginGate, PinGate};
use crate::console::{ConsoleCause, RapiConsole};
use crate::dto::{
    ConsoleRapiRequest, ConsoleToggle, InputTokenRequest, LoginRequest, PinRequest, TokenAction,
};
use crate::error::ApiError;
use crate::firmware_update::{self, decode_pin, UploadCheck};
use crate::guard;
use crate::input_token::{ApprovedChange, TokenChange, TOKEN_BYTES};
use crate::lockout::{Lockout, PinMatched, Step, Verification};
use crate::pin::{HashError, PinError, PinHasher};
use crate::route::{AccessUpdate, FactoryReset, Gated};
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

/// The check of the current PIN before a change of the input token; step it with
/// [`InstallerAuth::settle_token_change`].
#[must_use = "a dropped check holds the lockout slot until its lease ends"]
pub struct TokenCheck {
    check: PinCheck,
    change: TokenChange,
}

/// Result of one [`InstallerAuth::settle_token_change`] that did not refuse the change.
#[allow(clippy::large_enum_variant)] // as `LoginStep`
#[derive(Debug)]
pub enum TokenCheckStep {
    Pending(TokenCheck),
    /// The PIN matched and the session is still live: stage it before anything else runs.
    Approved(ApprovedChange),
}

impl Login {
    /// Up to `max_iterations` of the PIN hash, with no lock held; true once it is done. Then
    /// (and between steps) [`InstallerAuth::settle_login`] takes the verdict.
    pub fn hash(&mut self, max_iterations: u32) -> bool {
        self.0.hash(max_iterations)
    }
}

impl PinCheck {
    /// As [`Login::hash`], for [`InstallerAuth::settle_pin_check`].
    pub fn hash(&mut self, max_iterations: u32) -> bool {
        self.0.hash(max_iterations)
    }
}

impl TokenCheck {
    /// As [`Login::hash`], for [`InstallerAuth::settle_token_change`].
    pub fn hash(&mut self, max_iterations: u32) -> bool {
        self.check.hash(max_iterations)
    }
}

/// The hashing left in the pending PIN write, moved out by [`InstallerAuth::take_pin_work`] so
/// it runs with no lock held. Give it back with [`InstallerAuth::put_pin_work`]: until then the
/// write stays pending (the unit counts as claimed, PIN checks get 429), and a work that is
/// never given back keeps it so until a restart, like a dropped [`PinPoll::Stage`].
#[must_use = "the PIN write waits for this work to be given back"]
pub struct PinWork(Work);

#[allow(clippy::large_enum_variant)] // as `Phase`
enum Work {
    Verifying {
        verification: Verification,
        then: Change,
    },
    Hashing(PinHasher),
}

impl PinWork {
    /// Up to `max_iterations` PBKDF2 iterations of the current check or hash; true once this part
    /// is done (a change of the PIN then still hashes the new one: take the work again).
    pub fn hash(&mut self, max_iterations: u32) -> bool {
        match &mut self.0 {
            Work::Verifying { verification, .. } => verification.hash(max_iterations),
            Work::Hashing(hasher) => hasher.step(max_iterations).is_some(),
        }
    }
}

impl fmt::Debug for PinWork {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PinWork(..)")
    }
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

impl fmt::Debug for TokenCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenCheck(..)")
    }
}

enum Pin {
    Unclaimed,
    /// The stored record.
    Claimed(Credentials),
    RecoveryRequired,
}

/// What a change does once `current_pin` matched.
#[allow(clippy::large_enum_variant)] // as `Phase`
enum Change {
    /// The new PIN, held as keyed HMAC states, not as text.
    Pin(PinHasher),
    OpenPages(Pages),
}

// One write exists at a time and lives in its owner: no allocator to box the hash states into.
#[allow(clippy::large_enum_variant)]
enum Phase {
    /// A change: `current_pin` under check.
    Verifying {
        verification: Verification,
        then: Change,
    },
    Hashing(PinHasher),
    /// Staged with the manager; waiting for its completion.
    Writing(Credentials),
    Done(Result<(), ApiError>),
    /// The hashing is out, in a [`PinWork`].
    Out,
}

impl Phase {
    fn name(&self) -> &'static str {
        match self {
            Self::Verifying { .. } => "verifying",
            Self::Hashing(_) => "hashing",
            Self::Writing(_) => "writing",
            Self::Done(_) => "done",
            Self::Out => "hashing outside",
        }
    }
}

/// A console command refused before the firmware sees it ([`InstallerAuth::begin_console_command_shown`]).
#[derive(Debug, PartialEq, Eq)]
pub struct ConsoleBeginRefused {
    pub error: ApiError,
    /// What the open log may show of the typed text (design D7); `None`: not logged (access or
    /// body refusals, as on every installer route).
    pub shown: Option<heapless::String<65>>,
}

struct PinWrite {
    ticket: PinTicket,
    /// A new PIN ends every session when stored. A first claim has none to end, and a change of the
    /// open pages keeps them.
    ends_sessions: bool,
    phase: Phase,
}

/// See the module documentation. `Debug` shows no PIN, hash, salt or token.
pub struct InstallerAuth {
    lockout: Lockout,
    sessions: Sessions,
    pin: Pin,
    write: Option<PinWrite>,
    next_ticket: u32,
    /// The runtime-only `rapi_console` option (`m1-debug-console` D4). It lives here because it
    /// ends with the installer's access: logout, expiry, revocation, a PIN change.
    console: RapiConsole,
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
        // Unreachable: the hasher builds a record the validator accepts, credentials need no
        // claim, and only installer and MQTT writes wait for the image mark or for the limits.
        StageError::Invalid(_)
        | StageError::NotClaimed
        | StageError::ImageNotConfirmed
        | StageError::LimitsNotSet
        | StageError::SolarModeActive
        | StageError::NoStorage
        | StageError::NoMemory
        | StageError::TextsTooLong { .. } => ApiError::StorageError,
    }
}

impl InstallerAuth {
    /// At boot, from the loaded configuration.
    pub fn from_config(config: &ConfigManager) -> Self {
        let pin = match (config.pin_status(), config.credentials()) {
            (PinStatus::Claimed, Some(c)) => Pin::Claimed(c.clone()),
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
            console: RapiConsole::new(),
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

    /// The pages that ask for no password now (`m3-settings-by-subject` D2): the stored choice;
    /// Schedule alone until a PIN is stored; none when the choice is lost with the PIN.
    pub fn open_pages(&self) -> Pages {
        match &self.pin {
            Pin::Unclaimed => Pages::DEFAULT,
            Pin::Claimed(credentials) => credentials.open_pages,
            Pin::RecoveryRequired => Pages::NONE,
        }
    }

    /// The part of the access check that no session decides: `Some` when a page of `access` is open,
    /// and then `authorization` is not looked at; `None` when it needs a live session. 401 for a
    /// header over the bound, 409 `pin_not_set` on an unclaimed unit, 409 `recovery_required` when
    /// the credentials are lost.
    fn by_open_page(
        &self,
        access: Access,
        authorization: Option<&[u8]>,
    ) -> Result<Option<Authorized>, ApiError> {
        if let Some(page) = access.by_page(self.open_pages()) {
            return Ok(Some(Authorized::from_page(page)));
        }
        guard::check_authorization_len(authorization)?;
        match self.pin_status() {
            PinStatus::Unclaimed => Err(ApiError::PinNotSet),
            PinStatus::RecoveryRequired => Err(ApiError::RecoveryRequired),
            PinStatus::Claimed => Ok(None),
        }
    }

    /// Access to an installer resource, `access` being what came with its call: an open page, 409
    /// on a unit without a PIN or with lost credentials, else a live session or 401.
    pub fn authorize(
        &mut self,
        access: Access,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<Authorized, ApiError> {
        match self.by_open_page(access, authorization)? {
            Some(authorized) => Ok(authorized),
            None => self.sessions.authorize(authorization, now_ms),
        }
    }

    /// [`Self::authorize`] for the access that `call` came with, then its body.
    pub fn open<T>(
        &mut self,
        call: Gated<'_, T, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<T, ApiError> {
        let authorized = self.authorize(call.access(), authorization, now_ms)?;
        call.open(&authorized)
    }

    /// `command` with its grant, refused in the same cases as [`Self::authorize`] for the pages of
    /// this command (`m3-settings-by-subject` D8). The idle timer is not refreshed.
    pub fn grant(
        &mut self,
        command: InstallerCommand,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<GrantedCommand, ApiError> {
        GrantedCommand::new(command, now_ms, |access| {
            match self.by_open_page(access, authorization)? {
                Some(authorized) => Ok(authorized),
                None => self.sessions.check(authorization, now_ms),
            }
        })
    }

    /// `POST /auth/logout`: ends the session the header names (401 if none).
    pub fn logout(&mut self, authorization: Option<&[u8]>, now_ms: u64) -> Result<(), ApiError> {
        self.sessions.logout(authorization, now_ms)?;
        self.console_supervise(now_ms);
        Ok(())
    }

    /// The `rapi_console` option as of now. Expiry is not applied here: the supervisor tick
    /// ([`Self::console_supervise`]) and every console request do that.
    pub fn rapi_console(&self) -> bool {
        self.console.is_on()
    }

    /// Clears `rapi_console` when no installer session is live any more (idle 600 s, absolute
    /// 3600 s, judged by the expiry clock, not by presence in the session table, which may
    /// still hold an expired entry). Called by the 1 s supervisor tick, and inside login,
    /// logout and every console request, so a new session never finds the option left on by an
    /// ended one.
    pub fn console_supervise(&mut self, now_ms: u64) {
        if self.console.is_on() && !self.sessions.has_live(now_ms) {
            self.console.set(false, ConsoleCause::LastSessionEnded);
        }
    }

    /// A factory reset was accepted: the option goes off at once (the reset ends in a restart).
    pub fn factory_reset_accepted(&mut self) {
        self.console.set(false, ConsoleCause::FactoryReset);
    }

    /// The next change of `rapi_console` not logged yet, oldest first; the firmware writes
    /// `console: rapi_console on|off (<cause>)` for each.
    pub fn take_console_change(&mut self) -> Option<crate::console::ConsoleChange> {
        self.console.take_change()
    }

    /// `PUT installer/console`: 409/401 for access (as every installer route), then the body
    /// (400), then the option is set. Returns its new value.
    pub fn put_console(
        &mut self,
        call: Gated<'_, ConsoleToggle, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<bool, ApiError> {
        self.console_supervise(now_ms);
        let request = self.open(call, authorization, now_ms)?;
        self.console
            .set(request.rapi_console, ConsoleCause::Installer);
        Ok(self.console.is_on())
    }

    /// `POST installer/console/rapi` up to the typed command, in the order of design D4: access
    /// (409, 401), the body (400), the option (409 `console_disabled`), then the parse (422
    /// `command_refused`). The returned command is what the firmware hands to the control task;
    /// the route never produces bytes.
    pub fn begin_console_command(
        &mut self,
        call: Gated<'_, ConsoleRapiRequest, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<ConsoleCommand, ApiError> {
        self.begin_console_command_shown(call, authorization, now_ms)
            .map_err(|refused| refused.error)
    }

    /// [`Self::begin_console_command`], with what the open log may show of a refused command
    /// (design D7): `shown` is `Some` once the session is checked (the firmware logs those
    /// refusals as `console: #<id> installer refused <reason> <shown>`), holding
    /// [`crate::console::shown`] of the typed text for a parse refusal and nothing before it.
    pub fn begin_console_command_shown(
        &mut self,
        call: Gated<'_, ConsoleRapiRequest, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<ConsoleCommand, ConsoleBeginRefused> {
        let unlogged = |error| ConsoleBeginRefused { error, shown: None };
        // First: an option left on by a session that has just ended is off before it is read.
        self.console_supervise(now_ms);
        let request = self.open(call, authorization, now_ms).map_err(unlogged)?;
        if !self.console.is_on() {
            return Err(ConsoleBeginRefused {
                error: ApiError::ConsoleDisabled,
                shown: Some(heapless::String::new()),
            });
        }
        let input = request.command.as_bytes();
        ConsoleCommand::parse(input).map_err(|r| ConsoleBeginRefused {
            error: r.into(),
            shown: Some(crate::console::shown(input)),
        })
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
        let Pin::Claimed(credentials) = &self.pin else {
            return Err(ApiError::PinNotSet);
        };
        let gate = LoginGate::new(self.lockout.begin(now_ms)?);
        Ok((gate, &credentials.installer_pin))
    }

    /// [`Self::admit`], then `open` reads the body (and may refuse the request for another
    /// reason). A refusal there frees the lockout slot and counts nothing; otherwise the PIN
    /// that `pin` names is checked against the stored record. The body comes back with the check.
    fn verify_body<T>(
        &mut self,
        now_ms: u64,
        open: impl FnOnce(&LoginGate) -> Result<T, ApiError>,
        pin: fn(&T) -> &[u8],
    ) -> Result<(Verification, T), ApiError> {
        let (gate, record) = self.admit(now_ms)?;
        match open(&gate) {
            Ok(body) => {
                let verification = Verification::new(gate.into_attempt(), record, pin(&body));
                Ok((verification, body))
            }
            Err(e) => {
                self.lockout.release(gate.into_attempt());
                Err(e)
            }
        }
    }

    /// `POST /auth/login` up to the hash: `admit`, then the body. A body refused here
    /// (400) frees the lockout slot and does not count.
    pub fn begin_login(
        &mut self,
        call: Gated<'_, LoginRequest, LoginGate>,
        now_ms: u64,
    ) -> Result<Login, ApiError> {
        self.verify_body(now_ms, |gate| call.open(gate), |r| r.pin.as_bytes())
            .map(|(verification, _)| Login(verification))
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
            Step::Matched(m) => Ok(LoginStep::Session(self.open_session(m, random(), now_ms))),
            Step::Wrong => Err(ApiError::WrongPin),
        }
    }

    /// Opens a session, after the option of an ended one is cleared.
    fn open_session(&mut self, matched: PinMatched, random: [u8; 16], now_ms: u64) -> Token {
        self.console_supervise(now_ms);
        self.sessions.login(matched, random, now_ms)
    }

    /// [`Self::step_login`] for a hash run by [`Login::hash`]: hashes nothing. The verdict once
    /// the hash is done (a wrong PIN is 401 `wrong_pin` and counted, a match opens a session from
    /// `random`); before that `Pending`, or 401 if the attempt was taken over (its lease ended).
    pub fn settle_login(
        &mut self,
        login: Login,
        now_ms: u64,
        random: impl FnOnce() -> [u8; 16],
    ) -> Result<LoginStep, ApiError> {
        match login.0.settle(&mut self.lockout, now_ms) {
            Step::Pending(v) => Ok(LoginStep::Pending(Login(v))),
            Step::Matched(m) => Ok(LoginStep::Session(self.open_session(m, random(), now_ms))),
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
        let authorized = self.authorize(call.access(), authorization, now_ms)?;
        let open = |_: &LoginGate| {
            let request = call.open(&authorized)?;
            if reset_running {
                return Err(ApiError::Busy);
            }
            Ok(request)
        };
        self.verify_body(now_ms, open, |r| r.current_pin.as_bytes())
            .map(|(verification, _)| PinCheck(verification))
    }

    /// `POST /installer/input-token` up to the hash of `current_pin` (`m3-http-inputs` D2), refused as
    /// [`Self::begin_factory_reset`] is; after the body, by `allowed`
    /// ([`crate::input_token::change_allowed`]), or 503 `busy` for a new token without `random`, its
    /// fresh bytes from the hardware RNG. None of the refusals counts toward the lockout.
    pub fn begin_token_change(
        &mut self,
        call: Gated<'_, InputTokenRequest, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
        random: Option<[u8; TOKEN_BYTES]>,
        allowed: Result<(), ApiError>,
    ) -> Result<TokenCheck, ApiError> {
        let authorized = self.authorize(call.access(), authorization, now_ms)?;
        let open = |_: &LoginGate| {
            let request = call.open(&authorized)?;
            allowed?;
            let change = match request.action {
                TokenAction::Issue => TokenChange::issue(random.ok_or(ApiError::Busy)?),
                TokenAction::Revoke => TokenChange::revoke(),
            };
            Ok((change, request.current_pin))
        };
        let (verification, (change, _)) =
            self.verify_body(now_ms, open, |(_, pin)| pin.as_bytes())?;
        Ok(TokenCheck {
            check: PinCheck(verification),
            change,
        })
    }

    /// The verdict of a hash run by [`TokenCheck::hash`], as [`Self::settle_pin_check`]. On a match the
    /// session is checked again: it may have ended while the PIN was hashed (401, nothing changes).
    pub fn settle_token_change(
        &mut self,
        TokenCheck { check, change }: TokenCheck,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<TokenCheckStep, ApiError> {
        match self.settle_pin_check(check, now_ms)? {
            PinCheckStep::Pending(check) => {
                Ok(TokenCheckStep::Pending(TokenCheck { check, change }))
            }
            PinCheckStep::Matched(matched) => {
                self.authorize(Access::SESSION, authorization, now_ms)?;
                Ok(TokenCheckStep::Approved(change.approve(matched)))
            }
        }
    }

    /// `POST /installer/firmware` up to the hash of the step-up PIN (`m1-ota` D2): 409 (PIN
    /// state), 401 (session), 429 (a PIN write pending, lockout, a verification running), then
    /// `admission` (the cheap checks of step 7; its refusal frees the lockout slot and counts
    /// nothing), then the `Nova-Installer-Pin` header: missing or malformed is 401
    /// `pin_required` and counts nothing. Only then is the PIN hashed, one verification like a
    /// login's; a wrong PIN is 401 `wrong_pin` and counted by [`Self::step_pin_check`].
    ///
    /// While the Firmware page is open, `admission` alone decides: no session, no lockout, and the
    /// header is not read (`m3-settings-by-subject` D7).
    pub fn begin_firmware_update<T>(
        &mut self,
        authorization: Option<&[u8]>,
        pin_header: Option<&[u8]>,
        now_ms: u64,
        admission: impl FnOnce() -> Result<T, ApiError>,
    ) -> Result<(UploadCheck, T), ApiError> {
        if let Some(page) = firmware_update::ACCESS.by_page(self.open_pages()) {
            return Ok((UploadCheck::Open(page.into()), admission()?));
        }
        let _session = self.authorize(Access::SESSION, authorization, now_ms)?;
        let (gate, record) = self.admit(now_ms)?;
        let admitted = match admission() {
            Ok(admitted) => admitted,
            Err(e) => {
                self.lockout.release(gate.into_attempt());
                return Err(e);
            }
        };
        let Some(pin) = pin_header.and_then(decode_pin) else {
            self.lockout.release(gate.into_attempt());
            return Err(ApiError::PinRequired);
        };
        let verification = Verification::new(gate.into_attempt(), record, &pin);
        Ok((UploadCheck::Pin(PinCheck(verification)), admitted))
    }

    /// Failed PIN attempts counted toward the lockout (tests).
    #[cfg(test)]
    pub(crate) fn lockout_failures(&self) -> u32 {
        self.lockout.failures()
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

    /// [`Self::step_pin_check`] for a hash run by [`PinCheck::hash`]: hashes nothing (as
    /// [`Self::settle_login`]).
    pub fn settle_pin_check(
        &mut self,
        check: PinCheck,
        now_ms: u64,
    ) -> Result<PinCheckStep, ApiError> {
        match check.0.settle(&mut self.lockout, now_ms) {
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
            Pin::Claimed(credentials) => {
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
                let record = &credentials.installer_pin;
                let verification = Verification::new(attempt, record, current.as_bytes());
                let then = Change::Pin(hasher);
                Ok(self.accept(true, Phase::Verifying { verification, then }))
            }
        }
    }

    /// `PUT /installer/access` up to its acceptance (`m3-settings-by-subject` D6): 409 (PIN state),
    /// 401 without a live session, 429 while a PIN write or check runs or while locked, then the
    /// body: 400, then 422 for a name that is no page. A refused body frees the lockout slot and
    /// counts nothing. On acceptance, drive the write as [`Self::set_pin`] says.
    pub fn set_access(
        &mut self,
        call: Gated<'_, AccessUpdate, Authorized>,
        authorization: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<PinTicket, ApiError> {
        let authorized = self.authorize(call.access(), authorization, now_ms)?;
        let (verification, update) = self.verify_body(
            now_ms,
            |_| call.open(&authorized),
            |update| update.current_pin.as_bytes(),
        )?;
        let then = Change::OpenPages(update.open_pages);
        Ok(self.accept(false, Phase::Verifying { verification, then }))
    }

    fn accept(&mut self, ends_sessions: bool, phase: Phase) -> PinTicket {
        debug_assert!(self.write.is_none(), "a second PIN write was accepted");
        let ticket = PinTicket(self.next_ticket);
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.write = Some(PinWrite {
            ticket,
            ends_sessions,
            phase,
        });
        ticket
    }

    /// Advances the pending write by at most `max_iterations` PBKDF2 iterations: the in-lock form
    /// of [`Self::take_pin_work`], [`PinWork::hash`], [`Self::put_pin_work`].
    pub fn poll_pin(&mut self, now_ms: u64, max_iterations: u32) -> PinPoll {
        let mut work = match self.take_pin_work(now_ms) {
            Ok(work) => work,
            Err(poll) => return poll,
        };
        let done = work.hash(max_iterations);
        self.put_pin_work(work);
        if !done {
            return PinPoll::Yield;
        }
        // The verdict of a finished check (a wrong PIN ends the write at once) or the `Stage` of a
        // finished hash; a change whose check matched hashes the new PIN from the next poll.
        match self.take_pin_work(now_ms) {
            Ok(work) => {
                self.put_pin_work(work);
                PinPoll::Yield
            }
            Err(poll) => poll,
        }
    }

    /// Moves the hashing still to do out of the pending write, so that the caller runs it with no
    /// lock held ([`PinWork::hash`]) and gives it back with [`Self::put_pin_work`]. Hashes nothing.
    /// With no hashing to do, takes the step a finished hash leads to and returns what
    /// [`Self::poll_pin`] would (never `Yield`): the verdict of a finished `current_pin` check (a
    /// wrong PIN, or an attempt taken over, ends the write with 401 `wrong_pin`), the `Stage` of a
    /// matched check that stores no new PIN or of a finished hash, `Done`, or `Idle` (no write,
    /// waiting for the manager, or the work is out).
    pub fn take_pin_work(&mut self, now_ms: u64) -> Result<PinWork, PinPoll> {
        let Some(mut write) = self.write.take() else {
            return Err(PinPoll::Idle);
        };
        let phase = match write.phase {
            Phase::Verifying { verification, then } => match verification
                .settle(&mut self.lockout, now_ms)
            {
                Step::Pending(verification) => {
                    write.phase = Phase::Out;
                    self.write = Some(write);
                    return Ok(PinWork(Work::Verifying { verification, then }));
                }
                Step::Matched(_) => match then {
                    Change::Pin(hasher) => Phase::Hashing(hasher),
                    Change::OpenPages(open_pages) => {
                        // Always so: only a claimed unit takes a change, and the PIN is written by
                        // nothing else while this one is pending.
                        let Pin::Claimed(current) = &self.pin else {
                            let lost = Err(ApiError::RecoveryRequired);
                            return Err(PinPoll::Done(write.ticket, lost));
                        };
                        let credentials = Credentials {
                            open_pages,
                            ..current.clone()
                        };
                        write.phase = Phase::Writing(credentials.clone());
                        self.write = Some(write);
                        return Err(PinPoll::Stage(credentials));
                    }
                },
                Step::Wrong => return Err(PinPoll::Done(write.ticket, Err(ApiError::WrongPin))),
            },
            phase => phase,
        };
        let (phase, result) = match phase {
            // A finished hasher runs no iteration: `step` only builds the record.
            Phase::Hashing(mut hasher) if hasher.is_done() => match hasher.step(0) {
                Some(installer_pin) => {
                    // A new PIN keeps the choice of open pages.
                    let credentials = Credentials {
                        installer_pin,
                        open_pages: self.open_pages(),
                    };
                    let stage = Err(PinPoll::Stage(credentials.clone()));
                    (Phase::Writing(credentials), stage)
                }
                None => (Phase::Hashing(hasher), Err(PinPoll::Idle)),
            },
            Phase::Hashing(hasher) => (Phase::Out, Ok(PinWork(Work::Hashing(hasher)))),
            Phase::Done(result) => return Err(PinPoll::Done(write.ticket, result)),
            phase => (phase, Err(PinPoll::Idle)),
        };
        write.phase = phase;
        self.write = Some(write);
        result
    }

    /// Gives back a work that [`Self::take_pin_work`] moved out; its outcome is taken by the next
    /// `take_pin_work` (or `poll_pin`).
    pub fn put_pin_work(&mut self, work: PinWork) {
        let Some(write) = self.write.as_mut() else {
            debug_assert!(false, "a PIN work came back with no write pending");
            return;
        };
        debug_assert!(
            matches!(write.phase, Phase::Out),
            "a PIN work came back twice"
        );
        if matches!(write.phase, Phase::Out) {
            write.phase = match work.0 {
                Work::Verifying { verification, then } => Phase::Verifying { verification, then },
                Work::Hashing(hasher) => Phase::Hashing(hasher),
            };
        }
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
        let Phase::Writing(credentials) = &write.phase else {
            return;
        };
        if stored {
            self.pin = Pin::Claimed(credentials.clone());
            if write.ends_sessions {
                self.sessions.revoke_all();
                self.console.set(false, ConsoleCause::PinChange);
            }
            write.phase = Phase::Done(Ok(()));
        } else {
            // A first claim is released with the slot: the mirror is still unclaimed.
            write.phase = Phase::Done(Err(ApiError::StorageError));
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
