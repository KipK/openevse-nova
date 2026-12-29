//! The auth and PIN path (change `m1-firmware-integration`, task 5.6, design D5): `POST
//! /api/v1/auth/login`, `/auth/logout`, `/auth/pin` (first claim and change) and `PUT
//! /api/v1/installer/access` (the pages that do not ask for the PIN, `m3-settings-by-subject` D6),
//! over the core-0 `INSTALLER_AUTH` (`config_task.rs`).
//!
//! PBKDF2 runs in steps of `STEP_ITERATIONS` (1000) with a `yield_now` between steps, and **never
//! inside a lock hold**: `INSTALLER_AUTH` is a critical-section mutex, whose hold spins core 1 and
//! keeps core 0's interrupts off (design D3), so a 50 ms step under it would stall the control turn.
//! Each step hashes state this handler owns ([`api::installer_auth::Login::hash`],
//! [`api::installer_auth::PinWork::hash`]); the lock is taken only for the sans-IO calls around it
//! (`begin_login`, `settle_login`, `take_pin_work`, `put_pin_work`, `staged`), which hash nothing
//! (L1, `api` tests `*_hashed_outside_the_lock`). No lock is held across an `.await`, and the locks
//! never nest: `with_config` and `with_auth` are taken one after the other, never one inside the
//! other (design D3).
//!
//! PIN write (design D5, obligation "PIN writes"; a change of the open pages is one, of the same
//! record and in the same slot): the handler that had the write accepted drives it to its end: hash,
//! then every `PinPoll::Stage` to `ConfigManager::stage_credentials` and its result back through
//! `InstallerAuth::staged`; the `config` task delivers the credentials completion to
//! `InstallerAuth::completed` and raises [`PIN_WAKE`]. Nothing returns between the acceptance and
//! `Done`: a write left behind would answer every PIN check 429 until a restart.
//! Cancellation: picoserve 0.21 does not drop a handler whose client went away (`lib.rs`: the
//! handler runs under a select with the read timeout, which then pends for ever, and our `serve`
//! has no shutdown signal), so the write runs to its end with nobody to read the answer. A
//! restart drops everything in RAM; the manager's boot rules make every prefix of a credentials
//! write safe (`m1-config` D4).
//!
//! Random numbers: the session token and the PIN salt come from `rng::fill` only, which refuses
//! before the radio has started (design D13); a refusal is 503 `busy`, before the lockout or the
//! write slot is touched. Secrets: the PIN, the salt and the token are never logged; the token is
//! in one response only, the 200 of its login.
//!
//! Memory (design D14): a login's hash state (`Login`, about 270 B) lives across the yields, so it
//! would sit in each of the nine static HTTP connection futures; it is kept on the heap instead,
//! for the length of the login, and taken before the lockout is touched (no memory: 503 `busy`,
//! nothing counted). The PIN write's state crosses no `.await` here: it is moved out of the lock,
//! hashed and given back between two yields.

use alloc::vec::Vec as HeapVec;
use api::auth::{LoginGate, PinGate};
use api::dto::{LoginRequest, PinRequest};
use api::error::ApiError;
use api::installer_auth::{InstallerAuth, Login, LoginStep, PinPoll, PinTicket};
use api::pin::{NEW_PIN_ITERATIONS, STEP_ITERATIONS};
use api::render::{self, EmptyDoc, LoginResult, Reply};
use api::route::{AccessUpdate, Gated};
use api::session::{ABSOLUTE_TIMEOUT_S, IDLE_TIMEOUT_S};
use config::{PinStatus, StageError};
use embassy_futures::yield_now;
use embassy_sync::signal::Signal;
use embassy_time::Instant;
use log::info;

use crate::config_task::{CONFIG_WAKE, INSTALLER_AUTH, with_config};
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::reader_bus;
use crate::rng::{self, Purpose};

/// Raised by the `config` task after it delivered a completion: the PIN write waiting for its
/// credentials completion polls again. Only the handler driving the write waits on it (one write at
/// a time); a stale raise costs one poll.
pub static PIN_WAKE: Signal<CS, ()> = Signal::new();

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// `f` on the auth state under its lock (a short sans-IO call); 503 `busy` before `install`.
pub(crate) fn with_auth<R>(f: impl FnOnce(&mut InstallerAuth) -> R) -> Result<R, ApiError> {
    let mut f = Some(f);
    let mut result = None;
    change_auth(&mut |a| {
        if let Some(f) = f.take() {
            result = Some(f(a));
        }
    });
    result.ok_or(ApiError::Busy)
}

/// The lock and the check of [`with_auth`], once for all its callers (change `shared-locks`, D2).
#[inline(never)]
fn change_auth(f: &mut dyn FnMut(&mut InstallerAuth)) {
    INSTALLER_AUTH.lock(|a| {
        if let Some(a) = a.borrow_mut().as_deref_mut() {
            f(a);
        }
    });
}

/// The PIN status for the state document: a pending first claim counts as claimed (`None` before
/// `install`).
pub fn pin_status() -> Option<PinStatus> {
    with_auth(|a| a.pin_status()).ok()
}

/// The `{}` of logout and PIN. `render` fails only for a buffer under `ERROR_BUF`, never here.
fn empty_200(buf: &mut [u8]) -> Result<Reply, ApiError> {
    render::json(200, &EmptyDoc {}, buf).map_err(|_| ApiError::Busy)
}

/// One value on the heap, taken fallibly (a `Vec` of capacity 1: `Box::new` would reset the unit
/// on an allocation failure), and only while the free heap stays above the HTTP floor. Also holds
/// the factory reset's flow across its yields (`reset_path.rs`).
pub(crate) struct HeapCell<T>(HeapVec<T>);

impl<T> HeapCell<T> {
    pub(crate) fn reserve() -> Result<Self, ApiError> {
        let size = core::mem::size_of::<T>();
        if crate::heap::free().saturating_sub(size) < crate::http::HEAP_FLOOR_BYTES {
            return Err(ApiError::Busy);
        }
        let mut cell = HeapVec::new();
        cell.try_reserve_exact(1).map_err(|_| ApiError::Busy)?;
        Ok(Self(cell))
    }

    /// Within the reserved capacity: never reallocates.
    pub(crate) fn put(&mut self, value: T) {
        self.0.clear();
        self.0.push(value);
    }

    pub(crate) fn take(&mut self) -> Option<T> {
        self.0.pop()
    }
}

/// `POST /auth/login`: 200 `{token, idle_timeout_s, expires_in_s}`, or 401 `wrong_pin` (counted),
/// 429 with `Retry-After` while locked out or while another PIN check or write runs.
pub async fn login(
    gated: Gated<'_, LoginRequest, LoginGate>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let mut random = [0u8; 16];
    rng::fill(Purpose::Token, &mut random).map_err(|_| ApiError::Busy)?;
    let mut cell = HeapCell::<Login>::reserve()?;
    // The lockout slot is held from here; every path below ends in a verdict, or drops the `Login`
    // and leaves the slot to its lease (counted then, `api::lockout`).
    cell.put(with_auth(|a| a.begin_login(gated, now_ms()))??);
    loop {
        // Everything that touches the `Login` on the stack is in this block, which ends before the
        // `.await`, so the `Login` is never part of the connection future. Each turn settles
        // first, then hashes: an attempt taken over during the yield (its lease ended) gets its
        // 401 before any further step, so it stops hashing at its next step (m1-api-v1 D11). The
        // settle and the step run with no `.await` between, so no takeover can come in between.
        let quiet = reader_bus::quiet().await;
        let answer = {
            let Some(login) = cell.take() else {
                return Err(ApiError::Busy); // not reachable: the cell holds it between steps
            };
            let now = now_ms();
            match with_auth(|a| a.settle_login(login, now, || random))? {
                Ok(LoginStep::Pending(mut login)) => {
                    login.hash(STEP_ITERATIONS); // no lock held
                    cell.put(login);
                    None
                }
                Ok(LoginStep::Session(token)) => {
                    info!("auth: login accepted, session opened");
                    let doc = LoginResult {
                        token: token.as_str(),
                        idle_timeout_s: IDLE_TIMEOUT_S,
                        expires_in_s: ABSOLUTE_TIMEOUT_S,
                    };
                    Some(render::json(200, &doc, buf).map_err(|_| ApiError::Busy))
                }
                Err(e) => {
                    info!("auth: login refused ({})", e.status());
                    Some(Err(e))
                }
            }
        };
        if let Some(answer) = answer {
            return answer;
        }
        drop(quiet);
        yield_now().await;
    }
}

/// `POST /auth/logout`: the session check (409 on an unclaimed unit, 401), then the `{}` body (400),
/// then the session the header names ends.
pub fn logout(
    gated: Gated<'_, (), api::auth::Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let now = now_ms();
    with_auth(|a| {
        a.open(gated, authorization, now)?;
        a.logout(authorization, now)
    })??;
    info!("auth: session closed");
    // The console option ends with the last live session (`m1-debug-console` D4).
    crate::console_path::log_changes();
    empty_200(buf)
}

/// `POST /auth/pin`: a first claim (no session while unclaimed) or a change (session and
/// `current_pin`); 200 `{}` once the credentials record is stored.
pub async fn set_pin(
    gated: Gated<'_, PinRequest, PinGate>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let mut salt = [0u8; 16];
    rng::fill(Purpose::PinSalt, &mut salt).map_err(|_| ApiError::Busy)?;
    let now = now_ms();
    let ticket = with_auth(|a| a.set_pin(gated, authorization, now, salt, NEW_PIN_ITERATIONS))??;
    let result = drive_pin_write(ticket).await;
    match &result {
        Ok(()) => info!("auth: PIN stored"),
        Err(e) => info!("auth: PIN write refused ({})", e.status()),
    }
    result.and_then(|()| empty_200(buf))
}

/// `PUT /installer/access`: a session and `current_pin`; 200 `{}` once the choice is stored. The
/// sessions stay.
pub async fn set_access(
    gated: Gated<'_, AccessUpdate, api::auth::Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let now = now_ms();
    // Accepted: from here the write slot is held until `drive_pin_write` returns (module doc).
    let ticket = with_auth(|a| a.set_access(gated, authorization, now))??;
    let result = drive_pin_write(ticket).await;
    match &result {
        Ok(()) => info!("auth: open pages stored"),
        Err(e) => info!("auth: open pages refused ({})", e.status()),
    }
    result.and_then(|()| empty_200(buf))
}

/// What one turn of [`drive_pin_write`] leads to.
enum Next {
    Yield,
    Wait,
    Done(Result<(), ApiError>),
}

/// Drives the accepted write `ticket` to its `Done` (module doc). Returns only then.
async fn drive_pin_write(ticket: PinTicket) -> Result<(), ApiError> {
    loop {
        let quiet = reader_bus::quiet().await;
        // No `.await` in this block: the work moved out of the lock never crosses one.
        let next = match with_auth(|a| a.take_pin_work(now_ms())) {
            Ok(Ok(mut work)) => {
                work.hash(STEP_ITERATIONS); // no lock held
                // `with_auth` fails only before `install`, which precedes every request.
                let _ = with_auth(|a| a.put_pin_work(work));
                Next::Yield
            }
            Ok(Err(PinPoll::Stage(credentials))) => {
                let staged = with_config(|c| c.stage_credentials(credentials))
                    .unwrap_or(Err(StageError::Busy));
                let _ = with_auth(|a| a.staged(staged));
                // The `config` task takes the job at once rather than at its next snapshot.
                CONFIG_WAKE.signal(());
                Next::Yield
            }
            // Only its own outcome can come here: one write at a time, driven by its own handler.
            Ok(Err(PinPoll::Done(done, result))) => Next::Done(if done == ticket {
                result
            } else {
                Err(ApiError::Busy)
            }),
            // Staged: wait for the credentials completion.
            Ok(Err(PinPoll::Idle | PinPoll::Yield)) => Next::Wait,
            // Not reachable: the auth state is installed before any request is served.
            Err(e) => Next::Done(Err(e)),
        };
        // Before the wait: the store it waits for needs the bus too.
        drop(quiet);
        match next {
            Next::Yield => yield_now().await,
            Next::Wait => PIN_WAKE.wait().await,
            Next::Done(result) => return result,
        }
    }
}
