//! The Wi-Fi scan's glue (change `m1-web-ui`, design D10, task 3.2): the hand-off between the
//! `POST /api/v1/installer/wifi-scan` handler and the `wifi` task that owns the radio. The
//! decisions are `config::wifi::{ScanGate, ScanMailbox}` (sans-IO, host-tested); this file wires
//! them to the executor.
//!
//! **No request waits on the radio owner.** The task publishes `idle` or `busy` into the mailbox;
//! the handler answers 503 `busy` at once when it is not `idle` or the depth-1 slot is full, and
//! otherwise sends one numbered request and waits for the answer to its own number, at most
//! [`SCAN_REPLY_BOUND_MS`] (then 503 `scan_failed`). The task answers `busy` itself from the
//! `select` of a connect attempt or a radio retry, so a request that raced the start of one is not
//! left unread (F36).
//!
//! Memory (design D19, F44): the mailbox (the result slot of 24 entries, about 900 B) and the two
//! wake signals are boxed on the heap at boot (`init`); the statics are one pointer. The reply is
//! rendered into the per-request heap reply buffer (`http.rs`, `STATE_BUF`); no handler holds a
//! buffer across an `.await`, and the entries are copied out of the critical section before they
//! are rendered.
//!
//! Cancellation: a handler dropped at any point (client gone, 6 s) withdraws its request when the
//! task has not taken it ([`Withdraw`]); one the task has taken runs to its end and its answer, tagged
//! with the old number, is never read by the next request.

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};
use core::future::Future;
use core::pin::Pin;

use api::error::ApiError;
use api::render::Reply;
use api::wifi_scan::{Network, render_reply};
use config::wifi::{SCAN_MAX_ENTRIES, SCAN_REPLY_BOUND_MS, ScanAnswer, ScanEntry, ScanMailbox};
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, with_timeout};
use heapless::Vec;

use crate::raw_lock::CriticalSectionRawMutex as CS;

/// The boxed hand-off.
pub struct Scan {
    mailbox: Mutex<CS, RefCell<ScanMailbox>>,
    /// Handler to task: a request is in the slot. A level, not a count: the task drains the slot.
    wake: Signal<CS, ()>,
    /// Task to handler: an answer is in the mailbox.
    reply: Signal<CS, ()>,
}

static SCAN: Mutex<CS, Cell<Option<&'static Scan>>> = Mutex::new(Cell::new(None));

/// Box the hand-off. Call once, at boot, before the `wifi` task and the HTTP tasks run.
pub fn init() {
    let scan: &'static Scan = Box::leak(Box::new(Scan {
        mailbox: Mutex::new(RefCell::new(ScanMailbox::new())),
        wake: Signal::new(),
        reply: Signal::new(),
    }));
    SCAN.lock(|s| s.set(Some(scan)));
}

fn get() -> Option<&'static Scan> {
    SCAN.lock(|s| s.get())
}

// ---- Task side (the `wifi` task) -----------------------------------------------------------

/// The task's handle on the hand-off.
#[derive(Clone, Copy)]
pub struct Port(&'static Scan);

impl Port {
    /// `None` before `init`.
    pub fn get() -> Option<Port> {
        get().map(Port)
    }

    /// Publish whether a request would be admitted (call whenever the gate may have changed).
    pub fn publish_idle(&self, idle: bool) {
        self.0.mailbox.lock(|m| m.borrow_mut().publish_idle(idle));
    }

    /// The request in the slot, if any.
    pub fn take_request(&self) -> Option<u32> {
        self.0.mailbox.lock(|m| m.borrow_mut().take_request())
    }

    /// Resolves when a handler has sent a request (or earlier: a stale signal is one spurious
    /// turn of the task's loop).
    pub async fn requested(&self) {
        self.0.wake.wait().await;
    }

    pub fn answer(&self, n: u32, answer: ScanAnswer) {
        self.0.mailbox.lock(|m| m.borrow_mut().answer(n, answer));
        self.0.reply.signal(());
    }

    pub fn answer_done(&self, n: u32, entries: impl IntoIterator<Item = ScanEntry>) {
        self.0
            .mailbox
            .lock(|m| m.borrow_mut().answer_done(n, entries));
        self.0.reply.signal(());
    }

    /// Answer every request in the slot `busy` (there is at most one: the slot has depth 1).
    pub fn refuse_waiting(&self) {
        while let Some(n) = self.take_request() {
            self.answer(n, ScanAnswer::Busy);
        }
    }

    /// Wait for a request and answer it `busy` (a connect attempt or a retry runs), forever.
    pub async fn refuse_requests(&self) -> ! {
        loop {
            self.refuse_waiting();
            self.requested().await;
        }
    }

    /// Run `work` and refuse every request that arrives meanwhile. A request in the slot when
    /// this starts is refused first: its wake may have been spent already. Not generic, so the
    /// `select` and its loop are compiled once for the connect attempt and the radio retry.
    pub async fn refusing_meanwhile(&self, work: Pin<&mut dyn Future<Output = bool>>) -> bool {
        self.refuse_waiting();
        match select(work, self.refuse_requests()).await {
            Either::First(done) => done,
        }
    }
}

// ---- Handler side --------------------------------------------------------------------------

/// Withdraws a request the task has not taken when its handler is dropped or gives up.
struct Withdraw {
    scan: &'static Scan,
    n: u32,
}

impl Drop for Withdraw {
    fn drop(&mut self) {
        self.scan.mailbox.lock(|m| m.borrow_mut().release(self.n));
    }
}

/// `POST /api/v1/installer/wifi-scan` after its access check: 200 with the networks, 503 `busy`
/// at once, 503 `scan_failed` after at most 6 s. `buf` is the per-request heap reply buffer.
pub async fn handle(buf: &mut [u8]) -> Result<Reply, ApiError> {
    let scan = get().ok_or(ApiError::Busy)?;
    let n = scan
        .mailbox
        .lock(|m| m.borrow_mut().submit())
        .map_err(|_| ApiError::Busy)?;
    // From here on, a dropped handler withdraws its request.
    let _withdraw = Withdraw { scan, n };
    scan.wake.signal(());
    let bound = Duration::from_millis(SCAN_REPLY_BOUND_MS);
    if with_timeout(bound, await_answer(scan, n)).await.is_err() {
        // 6 s without an answer: the task is stuck somewhere unexpected. The answer, if it ever
        // comes, carries a number nobody reads.
        return Err(ApiError::ScanFailed);
    }
    render_answer(scan, n, buf)
}

/// Resolves once the mailbox holds the answer to request `n`. The check comes first and the
/// signal second with no yield between a check and the wait, so an answer is never missed; a
/// signal left by an earlier answer is one spurious turn.
async fn await_answer(scan: &'static Scan, n: u32) {
    loop {
        if scan.mailbox.lock(|m| m.borrow().reply_for(n).is_some()) {
            return;
        }
        scan.reply.wait().await;
    }
}

/// The answer to request `n` as a reply: copies the entries out of the critical section, then
/// renders outside it, straight into `buf` (`api::wifi_scan::render_reply`). Not an `async fn`:
/// nothing here lives across an `.await`.
#[inline(never)]
fn render_answer(scan: &'static Scan, n: u32, buf: &mut [u8]) -> Result<Reply, ApiError> {
    let mut entries: Vec<ScanEntry, SCAN_MAX_ENTRIES> = Vec::new();
    let answer = scan.mailbox.lock(|m| {
        let m = m.borrow();
        let (answer, list) = m.reply_for(n)?;
        // Cannot overflow: the mailbox holds at most `SCAN_MAX_ENTRIES`.
        entries.extend(list.iter().copied());
        Some(answer)
    });
    match answer {
        Some(ScanAnswer::Done) => render_reply(
            entries.iter().filter_map(|e| {
                // The task stored visible text only; a record that is not is skipped, not shown.
                Some(Network {
                    ssid: core::str::from_utf8(e.ssid()).ok()?,
                    rssi_dbm: e.rssi_dbm,
                    open: e.open,
                })
            }),
            buf,
        )
        .map_err(|_| ApiError::Busy),
        Some(ScanAnswer::Busy) => Err(ApiError::Busy),
        Some(ScanAnswer::Failed) | None => Err(ApiError::ScanFailed),
    }
}
