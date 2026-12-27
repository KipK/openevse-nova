//! The controller's own settings and its restart on core 0 (changes `m3-cable-current-detection`
//! D9 and `m3-controller-installer-tools` D10, D12, D13): `GET`/`PUT /api/v1/installer/controller`,
//! `.../calibration`, `.../display` and `POST .../restart`. `api::controller` decides and renders;
//! here is only the wait.
//!
//! A write: [`ask`] (the auth lock for that one call, released before the wait), a wake of core 1,
//! then `controller::answer` every [`POLL`] until core 1 has published the values read back and
//! ended the command. That is at most 12 s for a setting and 23 s for the restart of the
//! controller, from the arrival of the request (`api::queue`). Nothing else on the way cuts the
//! wait: picoserve's read timeout does not end a running handler, the write bounds
//! (`http_socket.rs`) start with the answer, and the socket's 45 s idle timeout is longer.
//!
//! The wait holds one connection task; a second write is 503 `busy` at once, never queued.
//!
//! Cancellation: a client that leaves does not end the wait: picoserve does not watch the socket
//! while a handler runs, so the handler and its connection stay until the outcome. A handler that is
//! dropped all the same drops its `InstallerWait`: a command that core 1 has not taken is never
//! sent, one in the link keeps the slot until the link has ended it. Reboot:
//! nothing is stored; the next sync reads the settings again.

use api::controller::{self, Resource};
use api::error::ApiError;
use api::queue::InstallerWait;
use api::render::{Reply, STATE_BUF};
use embassy_time::{Duration, Instant, Timer};
use rapi::InstallerCommand;

use crate::auth::with_auth;
use crate::controller_info;
use crate::shared::{CORE1_WAKE, SLOTS};

/// How often a waiting handler looks for the outcome.
const POLL: Duration = Duration::from_millis(10);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The values of `resource` as core 1 last published them; 503 `busy` before its first publish. A
/// function of its own, so the view is never in the handler's future.
#[inline(never)]
pub fn show(resource: Resource, buf: &mut [u8]) -> Result<Reply, ApiError> {
    let view = controller_info::view().ok_or(ApiError::Busy)?;
    controller::render(resource, &view, buf).map_err(|_| ApiError::Busy)
}

/// Asks core 1 for `command` and wakes it, with no `.await`. The command has 3000 ms from
/// `arrived_ms` to leave.
#[inline(never)]
fn ask(
    command: InstallerCommand,
    authorization: Option<&[u8]>,
    arrived_ms: u64,
) -> Result<InstallerWait<'static>, ApiError> {
    // Before core 1's first publish the link counts as not synced.
    let Some(view) = controller_info::view() else {
        return Err(match command {
            InstallerCommand::RestartController => ApiError::LinkNotReady,
            _ => ApiError::ControllerStateUnknown,
        });
    };
    let wait =
        with_auth(|a| controller::ask(a, &SLOTS, command, authorization, &view, arrived_ms))??;
    CORE1_WAKE.signal(());
    Ok(wait)
}

/// One write of `command`, whose body was accepted: answered with the values read back.
pub async fn change(
    command: InstallerCommand,
    authorization: Option<&[u8]>,
    arrived_ms: u64,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    // Before anything is asked: with only the small error buffer (`http.rs`) the values read back
    // could not be rendered, which would answer 503 for a change that was made.
    if buf.len() < STATE_BUF {
        return Err(ApiError::Busy);
    }
    let wait = ask(command, authorization, arrived_ms)?;
    loop {
        if let Some(outcome) = controller::answer(&wait, now_ms()) {
            outcome?;
            return show(controller::resource_of(command), buf);
        }
        Timer::after(POLL).await;
    }
}
