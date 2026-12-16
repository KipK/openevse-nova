//! The debug console on core 0 (change `m1-debug-console`, task 4.2, design D2–D5, D7): the
//! routes `PUT /api/v1/installer/console` and `POST /api/v1/installer/console/rapi`, the network
//! side of the console mailbox, the stream sessions' console source, the boot identifier, the
//! `rapi_console` supervision and the `console:` lines written on this core.
//!
//! **Command path** (design D5). The route hands `api` the gated body; `api` checks access, the
//! body, the option and parses it into a typed `ConsoleCommand` (the route never produces bytes).
//! The handler then takes the **busy slot** (one console request in progress, else 503 `busy`),
//! pushes `ConsoleRequest { id, command, send_by_ms }` to `CONSOLE_REQ` (depth 1) and raises
//! `CORE1_WAKE`, and waits for `CONSOLE_DONE` carrying its own id until `send_by_ms` plus the
//! reply bound plus 1000 ms (6000 ms after the push, 14000 ms for `$FR`). Only then does it answer
//! 504 `outcome_unknown`: by that time core 1 can no longer send the frame (it drops a request
//! taken at or after `send_by_ms`, the link never picks one at or after it, and `control.rs`
//! checks it again right before the UART write), and any reply bound has passed. An outcome with
//! another id (a handler that gave up earlier) is skipped, never answered from.
//!
//! **Busy slot.** Owned by core 0 (this module), as [`Slot`]: held from before the push until the
//! handler gets its outcome or its wait ends, whichever comes first, so a second request cannot
//! enter while the first can still be sent. A live holder is never taken over, however late its
//! executor polls it after its timer: only its own [`SlotGuard`] frees the slot, after its last poll
//! of `CONSOLE_DONE`. So no other request's handler waits on `CONSOLE_DONE` while it still may, and
//! a handler cannot take (and drop) a later request's outcome (`shared::CONSOLE_DONE`, safety
//! review 6.2). A handler that is dropped (client gone; picoserve 0.21 does not do it, `auth.rs`
//! module doc) marks the slot abandoned instead of freeing it: a dropped future polls nothing, and
//! the slot ends by itself at `until_ms`, the same bound as the wait, so a cancelled request still
//! holds it while it can be sent. Only the slot holder pushes to `CONSOLE_REQ`, so a push after
//! `is_full()` was seen false with no `.await` between cannot fail; a request that a stalled core 1
//! left in the channel past its slot keeps the channel full, and the next request is refused 503
//! `busy` until core 1 takes (and expires) it.
//!
//! **Logs** (design D7, target `console`): `#<id> installer <canonical> queued`, `#<id> installer
//! refused <reason> <shown>` (`shown` is `api::console::shown`: the canonical form or the command
//! code, never other typed text), `#<id> outcome unknown`, and `rapi_console on|off (<cause>)` for
//! every change of the option. Core 1 writes the note, `sent seq`, the outcome and the re-apply
//! tag (`control.rs`). Never a request body, header, PIN or token.
//!
//! Locks: `INSTALLER_AUTH` only, a short sans-IO hold (`with_auth`), never across an `.await`;
//! the busy slot is its own critical-section cell. Reboot: everything here is RAM; the option is
//! off and the boot identifier new after any restart, and a request in flight is lost with its
//! answer (the link's resync after a Nova restart is the link's normal boot path).

use core::cell::Cell;
use core::sync::atomic::{AtomicU32, Ordering};

use api::console::{ConsoleSource, Ring, render_answer, render_toggle};
use api::dto::{ConsoleRapiRequest, ConsoleToggle};
use api::error::ApiError;
use api::installer_auth::ConsoleBeginRefused;
use api::render::Reply;
use api::route::{Call, Gated};
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex as CS};
use embassy_time::{Instant, Timer};
use log::{info, warn};
use rapi::ConsoleCommand;
use rapi::link::{
    CONSOLE_RESTART_WAIT_MS, CONSOLE_SEND_WINDOW_MS, ConsoleOutcome, ConsoleRequest,
    DEFAULT_REPLY_TIMEOUT_MS,
};

use crate::auth::with_auth;
use crate::rng::{self, Purpose};
use crate::shared::{CONSOLE_DONE, CONSOLE_REQ, CORE1_WAKE};

/// The link's reply timeout: a console reply ends by then. The firmware's link runs with the
/// default configuration (`evse_core::charger::ChargerConfig`), whose timeout is this constant.
const REPLY_BOUND_MS: u64 = DEFAULT_REPLY_TIMEOUT_MS as u64;
/// Added to the send deadline and the reply bound before a 504 (design D5).
const WAIT_MARGIN_MS: u64 = 1000;

/// Drawn once by [`draw_boot_id`] when the HTTP server starts; 0 before (no reader exists then).
static BOOT_ID: AtomicU32 = AtomicU32::new(0);
/// The last request id given out (wraps; ids start at 1).
static LAST_ID: AtomicU32 = AtomicU32::new(0);
/// The busy slot (module doc).
static BUSY: Mutex<CS, Cell<Option<Slot>>> = Mutex::new(Cell::new(None));

/// The request holding the busy slot.
#[derive(Clone, Copy)]
struct Slot {
    id: u32,
    /// When its handler's wait ends; the slot is free from then only once `abandoned`.
    until_ms: u64,
    /// Its handler was dropped before it released the slot.
    abandoned: bool,
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// The boot identifier of the console messages and `GET /debug/log`.
pub fn boot_id() -> u32 {
    BOOT_ID.load(Ordering::Relaxed)
}

/// Draw the boot identifier from the TRNG (design D3). Call once, after the radio has started
/// (`rng` rule 2) and before the HTTP tasks run. A refused draw leaves 0: boots then look alike to
/// a reader, which only makes it miss a `restarted`.
pub fn draw_boot_id() {
    let mut bytes = [0u8; 4];
    match rng::fill(Purpose::BootId, &mut bytes) {
        Ok(()) => BOOT_ID.store(u32::from_le_bytes(bytes), Ordering::Relaxed),
        Err(_) => warn!("console: no boot identifier, 0 used"),
    }
}

/// The stream sessions' console source (design D3): the boot identifier, the option, and the ring
/// in one critical section per call (`logger::with_ring`; `api::console::render_message` copies
/// at most one 256 B piece per call).
pub struct Source;

impl ConsoleSource for Source {
    fn boot_id(&self) -> u32 {
        boot_id()
    }

    fn rapi_console(&self) -> bool {
        with_auth(|a| a.rapi_console()).unwrap_or(false)
    }

    fn with_ring<R>(&self, f: impl FnOnce(&Ring) -> R) -> R {
        crate::logger::with_ring(f)
    }
}

/// Writes `console: rapi_console on|off (<cause>)` for every change not logged yet (design D4),
/// outside the auth lock.
pub fn log_changes() {
    loop {
        let mut changes = heapless::Vec::<api::console::ConsoleChange, 4>::new();
        let _ = with_auth(|a| {
            while !changes.is_full() {
                match a.take_console_change() {
                    Some(change) => {
                        let _ = changes.push(change);
                    }
                    None => break,
                }
            }
        });
        if changes.is_empty() {
            return;
        }
        for change in &changes {
            let on = if change.on { "on" } else { "off" };
            info!(target: "console", "rapi_console {} ({})", on, change.cause.name());
        }
    }
}

/// The 1 s supervisor tick (`watchdog::supervise`): the option goes off once no installer
/// session is live (design D4), and every change is logged.
pub fn supervise(now_ms: u64) {
    let _ = with_auth(|a| a.console_supervise(now_ms));
    log_changes();
}

/// A factory reset was accepted (`reset_path`): the option goes off at once (design D4).
pub fn factory_reset_accepted() {
    let _ = with_auth(|a| a.factory_reset_accepted());
    log_changes();
}

/// What [`serve`] did with a routed call.
pub enum Served<'a> {
    Reply(Result<Reply, ApiError>),
    /// Not a console route.
    Other(Call<'a>),
}

/// The console routes; every other call is handed back.
pub async fn serve<'a>(call: Call<'a>, authorization: Option<&[u8]>, buf: &mut [u8]) -> Served<'a> {
    Served::Reply(match call {
        Call::PutConsole(gated) => toggle(gated, authorization, buf),
        Call::ConsoleRapi(gated) => command(gated, authorization, buf).await,
        other => return Served::Other(other),
    })
}

/// `PUT installer/console`: 200 `{rapi_console}`.
fn toggle(
    gated: Gated<'_, ConsoleToggle, api::auth::Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let on = with_auth(|a| a.put_console(gated, authorization, now_ms()))?;
    // Before the error check: `put_console` may have cleared an ended session's option first.
    log_changes();
    render_toggle(on?, buf).map_err(|_| ApiError::Busy)
}

/// The reason word of a refusal line (both cores): `command_refused`'s `reason`, else the code.
pub(crate) fn reason(e: &ApiError) -> &'static str {
    match e {
        ApiError::CommandRefused(r) => r.reason(),
        e => e.code(),
    }
}

/// The busy slot as held by one handler. [`SlotGuard::release`] frees it; dropping the guard
/// without that (the handler future dropped) marks it abandoned, free at its `until_ms`.
struct SlotGuard {
    id: u32,
    released: bool,
}

impl SlotGuard {
    /// Takes the slot for `id` until `until_ms`: refused while a live handler holds it, or an
    /// abandoned one before its `until_ms`.
    fn take(id: u32, now_ms: u64, until_ms: u64) -> Option<SlotGuard> {
        BUSY.lock(|slot| match slot.get() {
            Some(held) if !held.abandoned || now_ms < held.until_ms => None,
            _ => {
                slot.set(Some(Slot {
                    id,
                    until_ms,
                    abandoned: false,
                }));
                Some(SlotGuard {
                    id,
                    released: false,
                })
            }
        })
    }

    fn release(mut self) {
        self.released = true;
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        BUSY.lock(|slot| match slot.get() {
            Some(held) if held.id == self.id => slot.set(if self.released {
                None
            } else {
                Some(Slot {
                    abandoned: true,
                    ..held
                })
            }),
            _ => {}
        });
    }
}

/// Waits for the outcome carrying `id`; outcomes of earlier, abandoned requests are skipped.
async fn own_outcome(id: u32) -> ConsoleOutcome {
    loop {
        let outcome = CONSOLE_DONE.wait().await;
        if outcome.id == id {
            return outcome;
        }
    }
}

/// Takes the busy slot and pushes the request (module doc); returns the slot and when its wait
/// ends. Not async: nothing here crosses an `.await`, so the canonical text is not kept in the
/// connection future.
fn queue(id: u32, command: &ConsoleCommand) -> Result<(SlotGuard, u64), ApiError> {
    let canonical = command.canonical().unwrap_or_default();
    let reply_bound_ms = if *command == ConsoleCommand::Restart {
        CONSOLE_RESTART_WAIT_MS
    } else {
        REPLY_BOUND_MS
    };
    let now = now_ms();
    let send_by_ms = now.saturating_add(CONSOLE_SEND_WINDOW_MS);
    let until_ms = send_by_ms
        .saturating_add(reply_bound_ms)
        .saturating_add(WAIT_MARGIN_MS);
    // Only the slot holder pushes, and nothing between this check and the push yields.
    let busy = || {
        info!(target: "console", "#{} installer refused busy {}", id, canonical);
        Err(ApiError::Busy)
    };
    let Some(slot) = SlotGuard::take(id, now, until_ms) else {
        return busy();
    };
    if CONSOLE_REQ.is_full() {
        slot.release(); // nothing was queued: free, not abandoned
        return busy();
    }
    info!(target: "console", "#{} installer {} queued", id, canonical);
    let request = ConsoleRequest {
        id,
        command: command.clone(),
        send_by_ms,
    };
    if CONSOLE_REQ.try_send(request).is_err() {
        // Not reachable (above); nothing was queued.
        slot.release();
        info!(target: "console", "#{} not queued, busy", id);
        return Err(ApiError::Busy);
    }
    CORE1_WAKE.signal(());
    Ok((slot, until_ms))
}

/// `POST installer/console/rapi` (module doc).
async fn command(
    gated: Gated<'_, ConsoleRapiRequest, api::auth::Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let id = LAST_ID.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
    let begun = with_auth(|a| a.begin_console_command_shown(gated, authorization, now_ms()))?;
    log_changes();
    let command = match begun {
        Ok(command) => command,
        Err(ConsoleBeginRefused { error, shown }) => {
            if let Some(shown) = shown {
                info!(target: "console", "#{} installer refused {} {}", id, reason(&error), shown);
            }
            return Err(error);
        }
    };
    let (slot, until_ms) = queue(id, &command)?;
    let wait = select(own_outcome(id), Timer::at(Instant::from_millis(until_ms))).await;
    // After the last poll of `CONSOLE_DONE` by this handler, never before (module doc).
    slot.release();
    match wait {
        Either::First(outcome) => {
            render_answer(&command, &outcome, buf).map_err(|_| ApiError::Busy)
        }
        Either::Second(()) => {
            info!(target: "console", "#{} outcome unknown", id);
            Err(ApiError::OutcomeUnknown)
        }
    }
}
