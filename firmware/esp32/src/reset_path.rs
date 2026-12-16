//! Factory reset and restart on core 0 (change `m1-firmware-integration`, task 5.7, design D5
//! "Factory reset" and "Restart", D12 "Held tokens"): `POST /api/v1/installer/factory-reset` and
//! `POST /api/v1/installer/restart`.
//!
//! **Held tokens.** Both answers are 202 `{}` and both act only after it: the handler returns the
//! reply together with a [`Held`] that owns the `EraseOrder` or the `Restart` token, and `http.rs`
//! keeps it until `write_to` has returned (the body written and flushed, or the write failed or hit
//! the 2 s response deadline of `http_socket.rs`) and drops it then, or on any early return, or
//! with the connection future. Dropping it moves the latch to `Erasing` and raises `CONFIG_WAKE`
//! (the `config` task, the only caller of `factory_reset`, takes the order at its next turn), or
//! requests the restart (`restart.rs`). So the erase runs on every path, the client reading its
//! answer or not.
//!
//! **Reset flow** (`api::reset::ResetFlow`): one turn settles the flow under the `INSTALLER_AUTH`
//! lock (`ResetFlow::settle`, which hashes nothing), then, while the PIN is being checked, hashes
//! one step of `STEP_ITERATIONS` outside every lock (`ResetFlow::hash`) and yields; with no
//! `.await` between the settle and the step, so a check taken over during a yield stops before its
//! next step (as the login, `auth.rs`). After the PIN phase the turn waits [`WAIT`] (250 ms, below
//! the 500 ms publish period, design D5) and settles again on the latest snapshot. On `Send` the
//! `SetMode(Off)` goes to core 1 by `CMD.try_send` (full: `queue_full`, 503 `busy`, the latch is
//! released with the flow). The flow (a PIN check of about 300 B) lives in a heap cell across the
//! yields, not in the nine static connection futures (design D14); no memory is 503 `busy` before
//! the lockout is touched.
//!
//! Locks: `INSTALLER_AUTH` alone, a short sans-IO hold (the `Slots` critical sections nest inside
//! it, as in the installer path); the snapshot is copied before it. None is held across an
//! `.await` or a flash operation.
//!
//! Cancellation: a flow dropped before `Accepted` (client gone, error) releases the latch with
//! nothing erased (the reset's Off stays applied); picoserve 0.21 does not drop a running handler
//! (`auth.rs` module doc), so in practice a flow always runs to its verdict. Once accepted, the
//! `Held` orders the erase however the write ends. Reboot: the latch, the flow and the sessions
//! are RAM only; the erase's prefixes are safe at any point (`m1-config` D8).

use api::auth::Authorized;
use api::error::ApiError;
use api::pin::STEP_ITERATIONS;
use api::queue::EraseOrder;
use api::render::Reply;
use api::reset::{self, Progress, ResetFlow, Restart};
use api::route::{Call, FactoryReset, Gated};
use embassy_futures::yield_now;
use embassy_time::{Duration, Instant, Timer};
use log::info;

use crate::auth::{HeapCell, with_auth};
use crate::config_task::CONFIG_WAKE;
use crate::shared::{CMD, CORE1_WAKE, SLOTS, SNAPSHOT};

/// How long the flow waits between two settles once the PIN is checked (design D5: below the
/// 500 ms publish period, so every new snapshot is looked at).
const WAIT: Duration = Duration::from_millis(250);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

enum Token {
    Erase(EraseOrder<'static>),
    Restart(Restart),
}

/// What an answer holds until it has been written (design D12 "Held tokens"). Empty for every
/// answer but the 202 of a reset or a restart. Dropping it acts: see the module doc.
pub struct Held(Option<Token>);

impl Held {
    pub const fn none() -> Held {
        Held(None)
    }

    /// The answer of a firmware switch (`m1-ota` D2, architecture re-pass A5): the `Restart` that
    /// `api::firmware_update::Switching::switched` alone mints, requested when this is dropped.
    pub fn restart(restart: Restart) -> Held {
        Held(Some(Token::Restart(restart)))
    }

    /// A restart or erase waits on this answer.
    pub fn is_token(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        match self.0.take() {
            Some(Token::Erase(order)) => {
                drop(order); // latch → Erasing
                info!("reset: answer written or abandoned, erase ordered");
                CONFIG_WAKE.signal(());
            }
            Some(Token::Restart(restart)) => {
                drop(restart);
                info!("restart: answer written or abandoned, restart requested");
                crate::restart::request();
            }
            None => {}
        }
    }
}

/// What [`serve`] did with a routed call.
pub enum Served<'a> {
    Reply(Result<(Reply, Held), ApiError>),
    /// Not a reset or restart route.
    Other(Call<'a>),
}

/// The reset and restart routes; every other call is handed back.
pub async fn serve<'a>(call: Call<'a>, authorization: Option<&[u8]>, buf: &mut [u8]) -> Served<'a> {
    Served::Reply(match call {
        Call::FactoryReset(gated) => factory_reset(gated, authorization, buf).await,
        Call::Restart(gated) => restart(gated, authorization, buf),
        other => return Served::Other(other),
    })
}

/// 202 `{}`. `render` fails only for a buffer under `ERROR_BUF`, never here; an empty 202 is still
/// the right status if it did, and the token must go out with a 202, not an error.
fn accepted(buf: &mut [u8]) -> Reply {
    reset::render_accepted(buf).unwrap_or(Reply {
        status: 202,
        len: 0,
        retry_after_s: None,
    })
}

/// `POST /installer/restart`: 409, 401, the body, 503 `busy` while a reset pauses the charger,
/// else 202 and the restart once it is written (`restart.rs` holds it while an accepted reset's
/// erase runs, task 6.2 carry-over).
fn restart(
    gated: Gated<'_, (), Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<(Reply, Held), ApiError> {
    let now = now_ms();
    let token = with_auth(|a| reset::restart(a, gated, authorization, now, &SLOTS))??;
    info!("restart: accepted");
    Ok((accepted(buf), Held(Some(Token::Restart(token)))))
}

/// What one turn of [`factory_reset`] leads to.
enum Next {
    Yield,
    Wait,
}

/// `POST /installer/factory-reset` (module doc).
async fn factory_reset(
    gated: Gated<'_, FactoryReset, Authorized>,
    authorization: Option<&[u8]>,
    buf: &mut [u8],
) -> Result<(Reply, Held), ApiError> {
    let mut cell = HeapCell::<ResetFlow<'static>>::reserve()?;
    let now = now_ms();
    cell.put(with_auth(|a| {
        ResetFlow::begin(a, gated, authorization, now, &SLOTS)
    })??);
    info!("reset: PIN check started");
    loop {
        // Everything that touches the flow on the stack is in this block, which ends before the
        // `.await`: the flow is never part of the connection future.
        let next = {
            let Some(mut flow) = cell.take() else {
                return Err(ApiError::Busy); // not reachable: the cell holds it between turns
            };
            // `None` only before core 1's first publish, long before the network is up. Dropping
            // the flow releases the latch.
            let snapshot = SNAPSHOT.lock(|s| s.get()).ok_or(ApiError::Busy)?;
            let now = now_ms();
            match with_auth(|a| flow.settle(a, &snapshot, now))? {
                Ok(Progress::Yield) => {
                    let checking = flow.hash(STEP_ITERATIONS); // no lock held
                    cell.put(flow);
                    if checking { Next::Yield } else { Next::Wait }
                }
                Ok(Progress::Send(queued)) => {
                    if CMD.try_send(queued).is_err() {
                        info!("reset: command queue full");
                        return Err(flow.queue_full());
                    }
                    CORE1_WAKE.signal(());
                    info!("reset: latch taken, mode Off queued");
                    cell.put(flow);
                    Next::Wait
                }
                Ok(Progress::Accepted(order)) => {
                    drop(flow);
                    info!("reset: pause proven, answering 202");
                    // The console option goes off when the reset is accepted (`m1-debug-console`
                    // D4); it is not automatic.
                    crate::console_path::factory_reset_accepted();
                    return Ok((accepted(buf), Held(Some(Token::Erase(order)))));
                }
                Err(e) => {
                    info!("reset: refused ({})", e.status());
                    return Err(e);
                }
            }
        };
        match next {
            Next::Yield => yield_now().await,
            Next::Wait => Timer::after(WAIT).await,
        }
    }
}
