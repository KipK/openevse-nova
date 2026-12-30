//! `POST /api/v1/installer/input-token` (change `m3-http-inputs`, D2): issue, replace or revoke the
//! token of the HTTP reports. Its status is a `GET` answered by `installer_path.rs`.
//!
//! The order: the random bytes, then the session, the lockout, the body and what refuses any change
//! (`begin`), all before the PIN is hashed as a login hashes its own (`auth.rs`): in steps, with no
//! lock held, its state on the heap and never in the connection future. The last [`turn`] does all of
//! the following with no `.await`: the verdict on the PIN, the session again, the answer rendered into
//! the reply buffer, the PUT lock, the claim, the reset and the image mark again, the job. So nothing
//! that was checked can change before the job is staged, and nothing but the store can fail after.
//!
//! The 200 waits for the verdict of the manager ([`RESULT`]), which ends every job with exactly one
//! completion, by a flash operation or by a report; `config_task.rs` delivers both here. A client that
//! goes away stops nothing: the job is the manager's. A restart that Nova makes waits for it
//! (`restart.rs`); after a power cut the token stored is the old one or the new one, whole.
//!
//! The token is in the reply buffer of its own 200 and never logged.

use api::auth::Authorized;
use api::dto::InputTokenRequest;
use api::error::ApiError;
use api::input_token::{TOKEN_BYTES, change_allowed};
use api::installer_auth::{TokenCheck, TokenCheckStep};
use api::pin::STEP_ITERATIONS;
use api::render::Reply;
use api::route::Gated;
use embassy_futures::yield_now;
use embassy_sync::signal::Signal;
use embassy_time::Instant;
use log::info;

use crate::auth::{HeapCell, with_auth};
use crate::config_task::{read_config, with_config};
use crate::installer_path::{PutGuard, stage_put};
use crate::raw_lock::CriticalSectionRawMutex as CS;
use crate::reader_bus;
use crate::rng::{self, Purpose};
use crate::shared::SLOTS;

/// The verdict of the staged change (`api::input_token::stored_result`), reset by [`stage_put`].
pub static RESULT: Signal<CS, Result<(), ApiError>> = Signal::new();

pub async fn change(
    gated: Gated<'_, InputTokenRequest, Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let mut check = begin(gated, authorization).inspect_err(log_refused)?;
    let (reply, action, _serialised) = loop {
        let quiet = reader_bus::quiet().await;
        if let Some(staged) = turn(&mut check, authorization, buf).inspect_err(log_refused)? {
            break staged; // the bus is free again before the store, which needs it
        }
        drop(quiet);
        yield_now().await;
    };
    let result = RESULT.wait().await;
    match &result {
        Ok(()) => info!("auth: input token {action}"),
        Err(e) => info!("auth: input token not {action} ({})", e.status()),
    }
    result.map(|()| reply)
}

fn log_refused(e: &ApiError) {
    info!("auth: input token change refused ({})", e.status());
}

/// Up to the hash of the PIN. A function of its own, as [`turn`], to keep the random bytes and the
/// check out of the future.
#[inline(never)]
fn begin(
    gated: Gated<'_, InputTokenRequest, Authorized>,
    authorization: Option<&[u8]>,
) -> Result<HeapCell<TokenCheck>, ApiError> {
    let mut random = [0; TOKEN_BYTES];
    let drawn = rng::fill(Purpose::InputToken, &mut random);
    let random = drawn.is_ok().then_some(random);
    let mut check = HeapCell::reserve()?;
    let allowed = read_config(|c| change_allowed(c, &SLOTS)).unwrap_or(Err(ApiError::Busy));
    let now_ms = Instant::now().as_millis();
    let begun = |a: &mut api::installer_auth::InstallerAuth| {
        a.begin_token_change(gated, authorization, now_ms, random, allowed)
    };
    check.put(with_auth(begun)??);
    Ok(check)
}

/// One step of the hash, or, once it is done, the staged change: its answer, to give when it is
/// stored, what the log calls it, and the PUT lock, to hold until then.
#[inline(never)]
fn turn(
    cell: &mut HeapCell<TokenCheck>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Option<(Reply, &'static str, PutGuard)>, ApiError> {
    // Always there: `begin` and each step put it back.
    let check = cell.take().ok_or(ApiError::Busy)?;
    let now_ms = Instant::now().as_millis();
    match with_auth(|a| a.settle_token_change(check, authorization, now_ms))?? {
        TokenCheckStep::Pending(mut check) => {
            check.hash(STEP_ITERATIONS); // no lock held
            cell.put(check);
            Ok(None)
        }
        TokenCheckStep::Approved(change) => {
            let action = change.action();
            let reply = change.render(buf).map_err(|_| ApiError::Busy)?;
            let serialised = stage_put(&RESULT, || {
                with_config(|c| change.stage(c, &SLOTS)).unwrap_or(Err(ApiError::Busy))
            })?;
            Ok(Some((reply, action, serialised)))
        }
    }
}
