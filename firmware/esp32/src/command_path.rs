//! The user command path on core 0 (change `m1-firmware-integration`, design D5 "Commands", D3).
//!
//! A routed command takes a reply slot (`SLOTS.submit`), goes to core 1 through `CMD` with a
//! non-blocking `try_send`, raises `CORE1_WAKE` and waits for the first of: its slot's
//! `REPLY_WAKE` carrying its own ticket, or the command's deadline (`api::queue::REPLY_TIMEOUT_MS`
//! after submit). Then `Pending::finish` decides the answer in one critical section with
//! `Slots::run` on core 1, and the caller renders only that `Outcome`: no 504 is ever made up here,
//! so a command answered 504 is one `Slots::run` will refuse (spec `firmware-runtime`, "Stalled
//! control loop").
//!
//! Ownership: the slot is the handler's `Pending`, the queued copy is core 1's. Cancellation: a
//! handler future dropped at any point (client gone, connection task reset) drops the `Pending`,
//! which frees the slot, and a copy still queued is then refused by `Slots::run`. Reboot: nothing
//! here survives one, and nothing needs to.
//!
//! Ordering (design D4 step 3, D5 restart, constraint of the 3.1 safety review on task 5.4): core 1
//! marks a slot done inside `Slots::run`, before the batch's transmit and publish, and raises the
//! reply wakes only after the publish. So the answer is taken on the wake, not on `is_done()`, and
//! the wake carries the ticket it is for: a wake left over from an earlier request in the same slot
//! (its handler ended at the deadline before core 1 dropped its command) cannot release this one
//! between this command's run and its publish. Only when the slot is already done at the deadline
//! (core 1 ran it in the last instant, the publish still to come) is the wake awaited a little
//! longer, bounded by `PUBLISH_GRACE`, before `finish` frees the slot. A run landing between that
//! `is_done` and `finish` (microseconds) is answered without the wait (design D5, residual R2).
//! A restart does not lose such an answer: it waits until every applied command is published
//! (`Slots::runs_published`, `restart.rs`), so the change is stored before the reset.

use api::command::Outcome;
use api::queue::Ticket;
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, Timer, with_timeout};
use evse_core::charger::Command;

use crate::shared::{CMD, CORE1_WAKE, REPLY_WAKE, SLOTS};

/// How long an answer that `finish` found applied at the deadline waits for its publish (a batch
/// writes a few RAPI frames of about 3.5 ms each between `Slots::run` and the publish).
const PUBLISH_GRACE: Duration = Duration::from_millis(50);

/// Wait until core 1 raises `wake` for `ticket` (wakes for an earlier use of the slot are skipped).
async fn wake_for(wake: &Signal<CriticalSectionRawMutex, Ticket>, ticket: Ticket) {
    while wake.wait().await != ticket {}
}

/// Submit `command` to the control turn and wait for its outcome (design D5).
pub async fn submit(command: Command) -> Outcome {
    let now_ms = Instant::now().as_millis();
    #[cfg(feature = "test-hooks")]
    let started = Instant::now();
    let Some((pending, queued)) = SLOTS.submit(command, now_ms) else {
        return Outcome::QueueFull;
    };
    let ticket = queued.ticket;
    let deadline = Instant::from_millis(queued.deadline_ms);
    // `slot() < SLOTS` always; were it not, dropping `pending` frees the slot and nothing was sent.
    let Some(wake) = REPLY_WAKE.get(ticket.slot()) else {
        return Outcome::QueueFull;
    };
    if CMD.try_send(queued).is_err() {
        // Dropping `pending` frees the slot: nothing was queued, nothing will be applied.
        return Outcome::QueueFull;
    }
    CORE1_WAKE.signal(());
    let woken = matches!(
        select(wake_for(wake, ticket), Timer::at(deadline)).await,
        Either::First(())
    );
    #[cfg(feature = "test-hooks")]
    let woke_at = Instant::now();
    if !woken && pending.is_done() {
        // Run at the last instant: let its snapshot be published before the client hears. The
        // slot is still held here, so no later request can share this wake (safety review F1).
        let _ = with_timeout(PUBLISH_GRACE, wake_for(wake, ticket)).await;
    }
    let outcome = pending.finish();
    // Latency figures for `GET /debug/stats` (task 5.4); nothing of this is in a release image.
    #[cfg(feature = "test-hooks")]
    crate::hooks::note_command(ticket.slot(), woken, started, woke_at);
    outcome
}
