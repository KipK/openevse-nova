//! `GET` and `PUT /api/v1/schedule` on core 0 (change `m2-schedule-boost`, design D8, D9): the
//! whole document. The `GET` is open to all; the `PUT` asks for a session when the Schedule page is
//! protected (`m3-settings-by-subject` D1, D2). Both are synchronous and not inlined, so that no
//! part of the schedule is held in a task's state and nothing can be cancelled half way.
//!
//! A `PUT` answers 200 once the manager holds the schedule (in force, written with the user record
//! within 30 s) and core 1's level has it ([`store_schedule`]). It waits for neither the flash nor
//! core 1, so it has no 504: a failed write raises `settings_not_saved`. Every 503 changed
//! nothing: a factory reset from its PIN match, no publish yet to judge the mode by, or no memory
//! for the reply.

use core::sync::atomic::Ordering;

use api::auth::Authorized;
use api::error::ApiError;
use api::render::{Reply, STATE_BUF};
use api::route::Gated;
use embassy_time::Instant;

use crate::auth::with_auth;
use crate::config_task::{CONFIG_WAKE, read_config, with_config};
use crate::revision;
use crate::shared::{CORE1_WAKE, PUBLISH_REQ, SLOTS, published_user, store_schedule};

/// The stored schedule.
#[inline(never)]
pub fn get(buf: &mut [u8]) -> Result<Reply, ApiError> {
    let schedule = read_config(|c| *c.schedule()).ok_or(ApiError::Busy)?;
    revision::observe_schedule(&schedule);
    api::schedule::render(&schedule, buf).map_err(|_| ApiError::Busy)
}

/// Access first (409, 401), then the body checked, stored and handed to core 1, then answered with
/// what is stored.
#[inline(never)]
pub fn put(
    gated: Gated<'_, &[u8], Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let now_ms = Instant::now().as_millis();
    let body = with_auth(|a| a.open(gated, authorization, now_ms))??;
    // The 200 carries the document, which the small error buffer does not hold: refused before
    // anything changes.
    if buf.len() < STATE_BUF || SLOTS.is_latched() {
        return Err(ApiError::Busy);
    }
    // The mode that judges the body is the last one published (D8, A12).
    let (snapshot, user) = published_user().ok_or(ApiError::Busy)?;
    let new = api::schedule::put(body, snapshot.state.settings.mode)?;
    with_config(|c| {
        let now_ms = Instant::now().as_millis();
        // The manager judges the mode too, by what it last observed, which a store in progress
        // holds back: it takes this publish first.
        let limit = user.session_limit.map(|view| view.limit);
        c.observe_user(now_ms, &snapshot.state.settings, limit, user.start_given);
        c.set_schedule(now_ms, &new)?;
        store_schedule(c);
        Ok(())
    })
    .unwrap_or(Err(ApiError::Busy))?;
    // Observed now as on a `GET`: a later `PUT` that reverts this one still moves the revision.
    revision::observe_schedule(&new);
    CONFIG_WAKE.signal(());
    // Core 1 takes it now and publishes what it makes of it, for the next state.
    PUBLISH_REQ.store(true, Ordering::Release);
    CORE1_WAKE.signal(());
    api::schedule::render(&new, buf).map_err(|_| ApiError::Busy)
}
