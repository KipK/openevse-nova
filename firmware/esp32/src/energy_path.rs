//! The installer energy routes on core 0 (change `m2-phases-energy-meter`, design D7, D8; tasks
//! 5.3, 5.4): `GET /api/v1/installer/energy`, `POST /api/v1/installer/energy/import` and
//! `POST /api/v1/installer/energy/reset`, reached through `installer_path` after its access check.
//!
//! **`$GU` read** (D8). [`Port`] is `api::energy::GuPort` over the cross-core slot
//! [`ENERGY_READ`]: one read at a time; a second request while one is asked or pending, or while an
//! answer waits for its handler (until `BOUND_MS` after its request), is `busy`. Each request
//! carries an id, so a handler only ever takes its own answer. Core 1 hands the request to the link
//! and stamps the answer when it takes it (`control.rs`), on the clock of the snapshots'
//! `read_at_ms`. A handler that gives up or is dropped leaves the slot to end by itself: the link
//! ends every read, and an untaken answer is replaced by the next request after its `until_ms`.
//!
//! **Jobs** (D7). The import tries `ImportFlow::poll` under the manager lock every [`POLL`] (so
//! after each `config` turn) until it stages or its bound ends; the reset stages at once. Then the
//! handler waits for the job's completion, which `config_task::deliver` puts in [`ENERGY_RESULT`],
//! at most `BOUND_MS` (504 `save_pending`; the job still completes and the state shows it). A
//! poll, not a `Signal` wait: a `Signal` has one waker, and two handlers waiting on it (one woken
//! by its completion, the next one already staged) would wake each other in turn.
//!
//! Locks: the config lock (with `ENERGY_READ` nested inside during `ImportFlow::poll`), then
//! `ENERGY_RESULT` alone; every hold is a short sans-IO call, never across an `.await`; the meter
//! is copied out and rendered outside the lock. Cancellation: a dropped handler leaves
//! its staged job to the manager (it completes, its result is dropped from the bounded results
//! later) and its read to the slot. Reboot: all of it is RAM; a job not stored is lost with it.

use core::sync::atomic::{AtomicU32, Ordering};

use api::energy::{
    BOUND_MS, EnergyWait, GuAnswer, GuPoll, GuPort, GuRead, ImportFlow, ImportPoll, WaitPoll,
    render_energy, render_job, stage_reset,
};
use api::error::ApiError;
use api::render::Reply;
use api::route::EnergyImport;
use config::EnergyTicket;
use embassy_time::{Duration, Instant, Timer};
use rapi::link::EnergyReadError;

use crate::config_task::{CONFIG_WAKE, ENERGY_RESULT, with_config};
use crate::shared::{CORE1_WAKE, ENERGY_READ, EnergyRead, EnergyStep, SLOTS};

/// How often a waiting handler polls (module doc): well below a store or a RAPI round trip.
const POLL: Duration = Duration::from_millis(10);

/// The last read id given out (wraps; ids start at 1).
static LAST_ID: AtomicU32 = AtomicU32::new(0);

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

/// One handler's side of the `$GU` slot (module doc).
#[derive(Default)]
struct Port {
    /// The id of this handler's request; 0 before it asked.
    id: u32,
}

impl GuPort for Port {
    fn request(&mut self, now_ms: u64) -> Result<(), EnergyReadError> {
        let id = LAST_ID.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        let asked = ENERGY_READ.lock(|slot| {
            let free = match slot.get() {
                None => true,
                Some(read) => match read.step {
                    EnergyStep::Asked | EnergyStep::Pending => false,
                    // An answer its handler may still take.
                    EnergyStep::Done(_) => now_ms > read.until_ms,
                },
            };
            if free {
                slot.set(Some(EnergyRead {
                    id,
                    until_ms: now_ms.saturating_add(BOUND_MS),
                    step: EnergyStep::Asked,
                }));
            }
            free
        });
        if !asked {
            return Err(EnergyReadError::Busy);
        }
        self.id = id;
        CORE1_WAKE.signal(());
        Ok(())
    }

    fn take(&mut self) -> Option<GuAnswer> {
        ENERGY_READ.lock(|slot| match slot.get() {
            Some(EnergyRead {
                id,
                step: EnergyStep::Done(answer),
                ..
            }) if id == self.id => {
                slot.set(None);
                Some(answer)
            }
            _ => None,
        })
    }
}

/// `GET installer/energy`: always 200; `controller_total_wh` is null when the read fails, is
/// refused or is not answered within `BOUND_MS`.
pub async fn get(buf: &mut [u8]) -> Result<Reply, ApiError> {
    let mut port = Port::default();
    let read = match GuRead::start(&mut port, now_ms()) {
        Ok(read) => loop {
            match read.poll(&mut port, now_ms()) {
                GuPoll::Pending => Timer::after(POLL).await,
                GuPoll::Done(result) => break result.ok().map(|v| v.total_wh),
            }
        },
        Err(_) => None,
    };
    // A copy, so the document is rendered outside the config lock (`installer_path`).
    let (meter, phases) =
        with_config(|c| (c.energy_meter().clone(), c.installer_phases())).ok_or(ApiError::Busy)?;
    render_energy(&meter, phases, read, buf).map_err(|_| ApiError::Busy)
}

/// `POST installer/energy/import` (module doc).
pub async fn import(body: EnergyImport, buf: &mut [u8]) -> Result<Reply, ApiError> {
    // Refusals that need no `$GU`, answered at once; `ImportFlow::poll` checks both again at the
    // staging, under the same lock as the staging itself.
    with_config(|c| {
        if !c.is_image_confirmed() {
            Err(ApiError::ImageNotConfirmed)
        } else if !c.energy_meter().importable() {
            Err(ApiError::ImportNotAllowed)
        } else {
            Ok(())
        }
    })
    .unwrap_or(Err(ApiError::Busy))?;
    let mut port = Port::default();
    let mut flow = ImportFlow::start(&mut port, now_ms(), body.controller_total_wh)?;
    let ticket = loop {
        let polled =
            with_config(|c| flow.poll(&mut port, c, &SLOTS, now_ms())).ok_or(ApiError::Busy)?;
        match polled {
            ImportPoll::Pending => Timer::after(POLL).await,
            ImportPoll::Staged(ticket) => break ticket,
            ImportPoll::Refused(e) => return Err(e),
        }
    };
    finish(ticket, buf).await
}

/// `POST installer/energy/reset` (module doc).
pub async fn reset(buf: &mut [u8]) -> Result<Reply, ApiError> {
    let ticket = with_config(|c| stage_reset(c, &SLOTS)).unwrap_or(Err(ApiError::Busy))?;
    finish(ticket, buf).await
}

/// After a staging: the `config` task writes now; the answer is the job's completion, or 504
/// `save_pending` past `BOUND_MS`.
async fn finish(ticket: EnergyTicket, buf: &mut [u8]) -> Result<Reply, ApiError> {
    CONFIG_WAKE.signal(());
    let wait = EnergyWait::new(ticket, now_ms());
    let result = loop {
        match ENERGY_RESULT.lock(|r| wait.poll(&r.borrow(), now_ms())) {
            WaitPoll::Pending => Timer::after(POLL).await,
            WaitPoll::Done(result) => break result,
        }
    };
    render_job(result, buf).map_err(|_| ApiError::Busy)
}
