//! The Wi-Fi join's hand-off (change `m1-setup-network`, design D5, task 3.3): the
//! `POST /api/v1/installer/wifi-join` handler, on both interfaces, and the mailbox it shares with
//! the `wifi` task, the scan's pattern (`scan.rs`). The decisions are `config::wifi::JoinMailbox`
//! (sans-IO, host-tested); the sequence itself runs in the `wifi` task (`wifi/join_run.rs`).
//!
//! **Hand-off.** The handler checks the session and the body (`api::wifi_join::admit`, with the
//! stored SSID for its early I17 answer), then `JoinMailbox::submit` copies the SSID and the
//! password into the heap slot in place (design D8 R7) and the parsed request, the only other
//! copy, is dropped before any `.await` (its `Secret` wipes itself). `submit` refuses at once
//! (503 `busy`) while the task has not published the join flag or the slot is in use. Then the
//! handler waits for the take, at most [`TAKE_WAIT`] (Review 0.8 R5):
//! - taken: 202 `{join: n}`, also when the join already ended (the mailbox keeps the take
//!   outcome of the latest numbers after they leave the slot);
//! - refused by the task: 422 `invalid_field` `wifi_psk` (no password given for an SSID other
//!   than the task's own, I17, safety review 0.9 S2) or 503 `busy` (its gate), and the slot is
//!   released; a refusal stays a refusal after another handler's `submit` reclaimed the slot
//!   (safety review 6.2 M1);
//! - `Gone` (an outcome the mailbox no longer knows): 503 `busy`, never 202;
//! - not taken in 2 s: withdrawn, 503 `busy`; if the task took it in the same critical section,
//!   202. A join therefore never runs without its number reaching the handler.
//!
//! **Cancellation.** A handler dropped at any point (client gone, write bound cut) withdraws its
//! request with its guard ([`Withdraw`]): an untaken request is freed and its password wiped; a
//! taken one runs to its end, and its outcome is in `info.network.join`. The guard is harmless
//! after a normal answer (`withdraw` touches only a pending or refused request of its number).
//!
//! **Outcome.** [`status`] is `info.network.join`: the mailbox's number and state, read in one
//! critical section and converted as one value (I9).
//!
//! Memory: the mailbox (about 150 B: SSID, password, number, state, the take outcomes of the 32 latest numbers) and the two signals are boxed
//! on the heap at boot ([`init`]); the static is one pointer. Core 0 only.

use alloc::boxed::Box;
use core::cell::{Cell, RefCell};

use api::auth::Authorized;
use api::error::ApiError;
use api::render::Reply;
use api::route::{Gated, WifiJoin};
use api::state::JoinView;
use api::wifi_join::{admit, render_reply};
use api::ws::Interface;
use config::Secret;
use config::wifi::{JoinMailbox, JoinReason, ScanGate, Ssid, Take, TakeState};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Instant, with_timeout};

use crate::config_task::{INSTALLER_AUTH, with_config};
use crate::raw_lock::CriticalSectionRawMutex as CS;

/// The handler waits this long for the `wifi` task to take its request (Review 0.8 R5).
const TAKE_WAIT: Duration = Duration::from_secs(2);

/// The boxed hand-off.
pub struct Join {
    mailbox: Mutex<CS, RefCell<JoinMailbox>>,
    /// Handler to task: a request is in the slot. A level, not a count.
    wake: Signal<CS, ()>,
    /// Task to handler: the request was taken or refused.
    taken: Signal<CS, ()>,
}

static JOIN: Mutex<CS, Cell<Option<&'static Join>>> = Mutex::new(Cell::new(None));

/// Box the hand-off. Call once, at boot, before the `wifi` task and the HTTP tasks run.
pub fn init() {
    let join: &'static Join = Box::leak(Box::new(Join {
        mailbox: Mutex::new(RefCell::new(JoinMailbox::new())),
        wake: Signal::new(),
        taken: Signal::new(),
    }));
    JOIN.lock(|j| j.set(Some(join)));
}

fn get() -> Option<&'static Join> {
    JOIN.lock(|j| j.get())
}

/// `info.network.join`: the latest join of this boot, `None` before the first one is taken.
pub fn status() -> Option<JoinView> {
    get()?
        .mailbox
        .lock(|m| m.borrow().status())
        .map(JoinView::from)
}

// ---- Task side (the `wifi` task) -----------------------------------------------------------

/// The task's handle on the hand-off.
#[derive(Clone, Copy)]
pub struct Port(&'static Join);

impl Port {
    /// `None` before `init`.
    pub fn get() -> Option<Port> {
        get().map(Port)
    }

    fn with<R>(&self, f: impl FnOnce(&mut JoinMailbox) -> R) -> R {
        self.0.mailbox.lock(|m| f(&mut m.borrow_mut()))
    }

    /// Publish whether a join would be admitted (call whenever it may have changed).
    pub fn publish_idle(&self, idle: bool) {
        self.with(|m| m.publish_idle(idle));
    }

    /// Resolves when a handler has sent a request (or earlier: a stale signal is one spurious
    /// turn of the task's loop).
    pub async fn requested(&self) {
        self.0.wake.wait().await;
    }

    /// Take the waiting request, if any, and tell its handler. `ssid` and `psk` are the task's
    /// current credentials: a request without a password is taken only for that SSID (I17). A
    /// request run from here has the flag published `busy` in the same critical section.
    pub fn take_request(
        &self,
        now_ms: u64,
        gate: &mut ScanGate,
        ssid: &[u8],
        psk: &Secret<63>,
    ) -> Option<Take> {
        let take = self.with(|m| {
            let take = m.take_request(now_ms, gate, ssid, psk);
            if matches!(take, Some(Take::Run { .. })) {
                m.publish_idle(false);
            }
            take
        });
        if take.is_some() {
            self.0.taken.signal(());
        }
        take
    }

    /// `f` on the running join's candidate network, `None` when no join runs. Synchronous: the
    /// candidate never leaves the slot across an `.await` (design D8 R7).
    pub fn with_candidate<R>(&self, f: impl FnOnce(&[u8], &Secret<63>) -> R) -> Option<R> {
        self.with(|m| m.candidate().map(|(ssid, psk)| f(ssid, psk)))
    }

    /// The join succeeded: the task's credentials become the candidate, then the slot is wiped
    /// and `joined` published, in one step (I8, I13).
    pub fn finish_joined(&self, ssid: &mut Ssid, psk: &mut Secret<63>) {
        self.with(|m| m.finish_joined(ssid, psk));
    }

    /// The join failed: the slot is wiped and `failed(reason)` published.
    pub fn finish_failed(&self, reason: JoinReason) {
        self.with(|m| m.finish_failed(reason));
    }

    /// The store's verdict was lost: the slot is wiped, no outcome is published.
    pub fn finish_unknown(&self) {
        self.with(|m| m.finish_unknown());
    }
}

// ---- Handler side --------------------------------------------------------------------------

/// Withdraws its request when its handler is dropped or gives up (module doc).
struct Withdraw {
    join: &'static Join,
    n: u32,
}

impl Drop for Withdraw {
    fn drop(&mut self) {
        self.join.mailbox.lock(|m| m.borrow_mut().withdraw(self.n));
    }
}

/// `POST /api/v1/installer/wifi-join` (module doc). `interface` is the connection's: through the
/// station the task waits 1 s before it cuts the link, so the 202 gets out first (I4).
pub async fn handle(
    gated: Gated<'_, WifiJoin, Authorized>,
    authorization: Option<&[u8]>,
    interface: Interface,
    buf: &mut [u8],
) -> Result<Reply, ApiError> {
    let join = get().ok_or(ApiError::Busy)?;
    let n = submit(join, gated, authorization, interface)?;
    // From here on, a dropped handler withdraws its request.
    let _withdraw = Withdraw { join, n };
    join.wake.signal(());
    let state = match with_timeout(TAKE_WAIT, await_take(join, n)).await {
        Ok(state) => state,
        Err(_) => join.mailbox.lock(|m| give_up(&mut m.borrow_mut(), n)),
    };
    let result = match state {
        // 202 only for a number the task took (safety review 6.2 M1).
        TakeState::Taken => Ok(n),
        TakeState::NeedsPsk => Err(ApiError::InvalidField {
            field: "wifi_psk",
            min: None,
            max: None,
        }),
        TakeState::Busy | TakeState::Waiting | TakeState::Gone => Err(ApiError::Busy),
    };
    if result.is_err() {
        join.mailbox.lock(|m| m.borrow_mut().release(n));
    }
    // `ERROR_BUF` bytes hold both answers; only a smaller buffer fails.
    render_reply(result, buf).map_err(|_| ApiError::Busy)
}

/// The access check, the body check and the hand-off, with no `.await`: the parsed request and its
/// password copy are dropped here (the `Secret` wipes itself), so the handler's future holds
/// neither. The stored SSID is read for the early I17 answer only; the take checks again.
#[inline(never)]
fn submit(
    join: &'static Join,
    gated: Gated<'_, WifiJoin, Authorized>,
    authorization: Option<&[u8]>,
    interface: Interface,
) -> Result<u32, ApiError> {
    let stored = with_config(|c| c.system().wifi_ssid.clone()).ok_or(ApiError::Busy)?;
    let now_ms = Instant::now().as_millis();
    let request = INSTALLER_AUTH
        .lock(|a| {
            a.borrow_mut()
                .as_mut()
                .map(|auth| admit(auth, gated, authorization, now_ms, interface, &stored))
        })
        .unwrap_or(Err(ApiError::Busy))?;
    join.mailbox
        .lock(|m| {
            m.borrow_mut().submit(
                request.via_station(),
                request.ssid.as_bytes(),
                request.psk.as_ref().map(Secret::expose),
            )
        })
        .ok_or(ApiError::Busy)
}

/// Resolves once the task took or refused request `n`. The check comes first and the signal
/// second with no yield between them, so a take is never missed; a stale signal is one spurious
/// turn.
async fn await_take(join: &'static Join, n: u32) -> TakeState {
    loop {
        let state = join.mailbox.lock(|m| m.borrow().take_state(n));
        if state != TakeState::Waiting {
            return state;
        }
        join.taken.wait().await;
    }
}

/// The 2 s are over: a request still waiting is withdrawn (503, nothing runs); one the task took
/// or refused meanwhile, in this same critical section, is answered as such.
fn give_up(mailbox: &mut JoinMailbox, n: u32) -> TakeState {
    match mailbox.take_state(n) {
        TakeState::Waiting => {
            if mailbox.withdraw(n) {
                TakeState::Busy
            } else {
                TakeState::Taken
            }
        }
        state => state,
    }
}
