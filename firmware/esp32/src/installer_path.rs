//! The installer path on core 0 (change `m1-firmware-integration`, task 5.5, design D5 "Installer
//! PUT limits" and "System PUT", D3): `GET`/`PUT /api/v1/installer/limits` and
//! `GET`/`PUT /api/v1/installer/system`, and the `installer_submit` task.
//!
//! Limits PUT: access control (`InstallerAuth::authorize`: 409, 401) before the body, then the PUT
//! lock, taken with `try_lock`: a PUT that finds it held is 503 `busy` at once, never queued (a
//! handler waiting for the lock does not read its socket, so a stuck write plus client retries
//! would park every connection task; safety review of 5.5). Under it the config lock, then the
//! `APPLIER` lock, for `Applier::stage` (that is the one nesting, in the order config → applier),
//! released at once; `CONFIG_WAKE` so the `config` task writes now; the PUT lock is held until the
//! verdict (the `config` task hands every completion to `Applier::completed`, and the manager ends
//! every staged job with exactly one, so there is no timeout), then released, and the handler
//! polls `Applier::poll_put` until it is done, which `APPLY_TIMEOUT_MS` after the verdict at the
//! latest (504 `stored_apply_pending`). The value never travels to core 1 with the request: the
//! `installer_submit` task rings the depth-1 `DOORBELL` and core 1 applies whatever `APPLIER`
//! accepted last, so a superseded value cannot land late.
//!
//! System PUT: under the same PUT lock (also `try_lock`, 503 `busy` when held), `SYSTEM_RESULT` is
//! reset, `installer::stage_system`, then the next system completion is the answer (the manager
//! refuses a second system job until the first ends, so it cannot be another PUT's). Applied at
//! the next restart.
//!
//! Locks: the PUT lock is the one lock held across `.await`s (design D3), by one handler at most,
//! so a write that never gets its verdict holds one connection task, not all of them. Every
//! blocking lock is a short sans-IO hold, never across an `.await`, never around flash. The
//! `INSTALLER_AUTH` lock is taken alone, before the others.
//!
//! Cancellation: a handler dropped at any point (client gone) releases the PUT lock with its guard;
//! the staged write lives in the manager and the applier, so it still ends, its verdict is still
//! adopted and the charger still gets the accepted value. Reboot: nothing here survives one; the
//! `Charger` and the applier restart from the stored maximum (`control::build`).

use api::auth::Authorized;
use api::error::ApiError;
use api::installer::{
    self, LimitsView, PutPoll, RESUBMIT_MS, render_limits, render_put_limits, render_put_system,
    render_system,
};
use api::render::Reply;
use api::route::Call;
use config::Installer;
use embassy_futures::select::select;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_time::{Duration, Instant, Timer};

use crate::config_task::{CONFIG_WAKE, INSTALLER_AUTH, SYSTEM_RESULT, with_config};
use crate::shared::{APPLIER, CORE1_WAKE, DOORBELL, SLOTS, SUBMIT_WAKE};

/// Serialises installer and system writes from staging to verdict (design D3, D5). Only ever
/// `try_lock`ed: contention is 503 `busy`, so no handler queues on it. A
/// critical-section raw mutex, not `NoopRawMutex`, only because a static needs a `Sync` lock (the
/// task 2.4 deviation of D3); it is taken on core 0 only and its critical section covers the
/// lock's own state, never the wait.
static PUT_LOCK: Mutex<CriticalSectionRawMutex, ()> = Mutex::new(());

/// How often a waiting handler looks at its verdict and its apply. Every completion is delivered
/// in the `config` task and every apply happens on core 1, neither of which knows the handler, so
/// a poll is the simplest bounded wait; 10 ms is well below a flash write or a control turn.
const POLL: Duration = Duration::from_millis(10);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The routes this module answers.
pub fn is_installer_resource(call: &Call<'_>) -> bool {
    matches!(
        call,
        Call::GetInstallerLimits(_)
            | Call::PutInstallerLimits(_)
            | Call::GetInstallerSystem(_)
            | Call::PutInstallerSystem(_)
    )
}

/// A live installer session (`InstallerAuth::authorize`: 409 `pin_not_set` or
/// `recovery_required`, else 401 without a live session); 503 before the manager is installed.
fn authorize(authorization: Option<&[u8]>) -> Result<Authorized, ApiError> {
    let now = now_ms();
    INSTALLER_AUTH
        .lock(|a| {
            a.borrow_mut()
                .as_mut()
                .map(|auth| auth.authorize(authorization, now))
        })
        .unwrap_or(Err(ApiError::Busy))
}

/// Answer one installer resource (`is_installer_resource`). Access control comes before the body
/// (api route precedence: 409, 401, then 400 and 422).
pub async fn answer(
    call: Call<'_>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let authorized = authorize(authorization)?;
    let rendered = match call {
        Call::GetInstallerLimits(gated) => {
            gated.open(&authorized)?;
            render_limits(view()?, buf)
        }
        Call::PutInstallerLimits(gated) => {
            let result = put_limits(gated.open(&authorized)?).await;
            render_put_limits(result, buf)
        }
        Call::GetInstallerSystem(gated) => {
            gated.open(&authorized)?;
            // A copy, so the document is rendered outside the config lock (design D3).
            let system = with_config(|c| c.system().clone()).ok_or(ApiError::Busy)?;
            render_system(&system, buf)
        }
        Call::PutInstallerSystem(gated) => {
            // The lock first: the parsed document (about 500 B) is then never held across an
            // `.await`, so it does not grow the nine connection futures (design D14). Held: 503.
            let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
            let update = gated.open(&authorized)?;
            SYSTEM_RESULT.reset();
            with_config(|c| installer::stage_system(c, &SLOTS, update))
                .unwrap_or(Err(ApiError::Busy))?;
            CONFIG_WAKE.signal(());
            render_put_system(SYSTEM_RESULT.wait().await, buf)
        }
        _ => return Err(ApiError::NotFound),
    };
    // `ERROR_BUF` bytes hold every installer document; only a smaller buffer fails.
    rendered.map_err(|_| ApiError::Busy)
}

/// `GET installer/limits`: the applier's view, `saved` from the manager (lock order config →
/// applier).
fn view() -> Result<LimitsView, ApiError> {
    with_config(|c| APPLIER.lock(|a| a.borrow().view(c))).ok_or(ApiError::Busy)
}

/// `PUT installer/limits` with a validated value (module doc).
pub async fn put_limits(installer: Installer) -> Result<LimitsView, ApiError> {
    let ticket = {
        let _serialised = PUT_LOCK.try_lock().map_err(|_| ApiError::Busy)?;
        let ticket =
            with_config(|c| APPLIER.lock(|a| a.borrow_mut().stage(c, &SLOTS, now_ms(), installer)))
                .unwrap_or(Err(ApiError::Busy))?;
        CONFIG_WAKE.signal(());
        while APPLIER.lock(|a| a.borrow().awaiting_verdict(ticket)) {
            Timer::after(POLL).await;
        }
        ticket
    };
    loop {
        match APPLIER.lock(|a| a.borrow().poll_put(ticket, now_ms())) {
            PutPoll::Done(result) => return result,
            PutPoll::Pending => Timer::after(POLL).await,
        }
    }
}

/// `installer_submit` (core 0, design D5): while the accepted maximum is not applied, ring the
/// doorbell to core 1 (`Applier::poll_submit` decides when, re-ringing after `RESUBMIT_MS` while
/// core 1 has not run), with the applier lock held for `poll_submit` only: core 1 takes the same
/// lock in `Applier::run`. Woken by `SUBMIT_WAKE` (a verdict that leaves an apply pending, from
/// the `config` task; any `Applier::run`, from core 1). Never ends.
#[embassy_executor::task]
pub async fn installer_submit_task() -> ! {
    loop {
        let now = now_ms();
        let (doorbell, pending) = APPLIER.lock(|a| {
            let mut applier = a.borrow_mut();
            (applier.poll_submit(now), applier.apply_pending())
        });
        if let Some(doorbell) = doorbell {
            // Full: a doorbell already waits for core 1 (design D3); a lost one is re-rung.
            let _ = DOORBELL.try_send(doorbell);
            CORE1_WAKE.signal(());
        }
        if pending {
            let _ = select(
                SUBMIT_WAKE.wait(),
                Timer::after(Duration::from_millis(RESUBMIT_MS)),
            )
            .await;
        } else {
            SUBMIT_WAKE.wait().await;
        }
    }
}

/// Test images (`test-hooks`, design D13): `GET`/`PUT /debug/installer-limits` runs this module's
/// limits path without an installer session, for the L2 checks of task 5.5 until the login route
/// (task 5.6) can open one. Behind the API guard and the hooks' bench gate (`hooks::installer_gate`:
/// a live session on esp32 bench images); the value is validated by `config` as on the real route,
/// and the manager still refuses an unclaimed unit (409 `pin_not_set`).
#[cfg(feature = "test-hooks")]
pub const HOOK_PATH: &[u8] = b"/debug/installer-limits";

#[cfg(feature = "test-hooks")]
pub async fn hook(
    method: &[u8],
    authorization: Option<&[u8]>,
    body: &[u8],
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    // The order of the other hook routes (`hooks::serve`): method, body size, then the gate.
    if method != b"GET" && method != b"PUT" {
        return Err(ApiError::MethodNotAllowed);
    }
    if body.len() > api::guard::MAX_BODY {
        return Err(ApiError::BodyTooLarge);
    }
    crate::hooks::installer_gate(authorization)?;
    let rendered = match method {
        b"GET" => render_limits(view()?, buf),
        _ => {
            let range = config::INSTALLER_MAX_MA_RANGE;
            let max_ma =
                crate::hooks::required(body, "max_current_ma", *range.start(), *range.end())?;
            // Cannot refuse: the value is inside the range `config` checks.
            let installer =
                config::validate_installer_max(max_ma).map_err(|_| ApiError::InvalidBody)?;
            log::info!("hooks: installer maximum {} mA (no session)", max_ma);
            render_put_limits(put_limits(installer).await, buf)
        }
    };
    rendered.map_err(|_| ApiError::Busy)
}
