//! `test-hooks` routes (design D13). Only `POST /debug/stall {"ms": n}` (n ≤ 8000) so far: task 5.3
//! needs it for the "Stalled control loop" and "Cancelled requests" scenarios at L2; task 5.2 owns
//! the hook routes and folds this one into its set. Built for the esp32s3 `test` image only, until
//! 5.2 adds the installer-session check that the esp32 bench `test` images need (design D13).
//!
//! The route goes through the Host and Origin guard first. The stall itself runs on core 1, at step
//! 9 of the control turn (`control.rs`), as an await: the turn publishes nothing, applies nothing
//! and sends nothing for `n` ms.

use core::sync::atomic::{AtomicU32, Ordering};

use api::error::ApiError;
use api::render::Reply;
use api::route::Request;
use heapless::Vec;

use crate::shared::CORE1_WAKE;

/// The stall the next control turn takes, in ms (0: none). Core 0 writes, core 1 swaps it to 0.
pub static STALL_MS: AtomicU32 = AtomicU32::new(0);

const STALL_PATH: &[u8] = b"/debug/stall";
/// Design D13: a stall is at most 8 s (below the 10 s watchdog bound of design D9).
const STALL_MAX_MS: u32 = 8000;

/// Whether `request` is for a hook route (then `serve` answers it).
pub fn is_hook(request: &Request<'_>) -> bool {
    request.path == STALL_PATH
}

/// Answer a hook route whose Host and Origin passed the guard.
pub fn serve(request: &Request<'_>, buf: &mut [u8]) -> Result<Reply, ApiError> {
    if request.method != b"POST" {
        return Err(ApiError::MethodNotAllowed);
    }
    let ms = stall_ms(request.body).ok_or(ApiError::InvalidBody)?;
    STALL_MS.store(ms, Ordering::Release);
    CORE1_WAKE.signal(());
    log::warn!("hooks: stall of {} ms requested", ms);
    let body = b"{}";
    buf.get_mut(..body.len())
        .ok_or(ApiError::Busy)?
        .copy_from_slice(body);
    Ok(Reply {
        status: 200,
        len: body.len(),
        retry_after_s: None,
    })
}

/// `{"ms": n}` with `1 ≤ n ≤ STALL_MAX_MS`, whitespace ignored; anything else is `None`.
fn stall_ms(body: &[u8]) -> Option<u32> {
    let mut compact: Vec<u8, 24> = Vec::new();
    for &b in body.iter().filter(|b| !b.is_ascii_whitespace()) {
        compact.push(b).ok()?;
    }
    let digits = compact.strip_prefix(b"{\"ms\":")?.strip_suffix(b"}")?;
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let ms: u32 = core::str::from_utf8(digits).ok()?.parse().ok()?;
    (1..=STALL_MAX_MS).contains(&ms).then_some(ms)
}
