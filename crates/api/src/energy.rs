//! The installer energy resource and its two jobs (change `m2-phases-energy-meter`, design D7,
//! D8, D10). Sans-IO: callers pass `now_ms` (the charger clock, the one the meter observes with)
//! and the config manager; nothing here waits.
//!
//! **`$GU` on request.** [`GuPort`] is the handlers' view of `rapi::link::Link`'s one-slot energy
//! read (the firmware routes it like the console path, task 5.3). [`GuRead`] is one request's
//! bound: [`BOUND_MS`] from the request, answer or not. The slot is not the handler's: a handler
//! that gives up or goes away leaves the read to finish, and the next request replaces its
//! answer, so nothing stays held. The answer's time is stamped by the port when it takes the
//! answer, never earlier than the answer itself: a status reading must be observed later than
//! it to count (D7), so a late stamp only makes the import wait for one more reading.
//!
//! **Import** ([`ImportFlow`]). Read `$GU`, then try [`ConfigManager::stage_energy_import`]
//! after each core-0 turn until it stages or the same bound ends (409 `session_changing`). The
//! check and the staging are one call under the manager's lock, so no reading can change
//! between them.
//!
//! **Completion** ([`EnergyResults`], [`EnergyWait`]). The manager ends every staged job with
//! one completion. The handler waits at most [`BOUND_MS`] after staging for it; past that it
//! answers 504 `save_pending` and the job completes anyway, its result shown by the state. A
//! handler that goes away changes nothing.

use config::{Completion, ConfigManager, EnergyStageError, EnergyTicket};
use evse_core::energy::Meter;
use heapless::Deque;
use rapi::link::EnergyReadError;
use serde::Serialize;

use crate::error::ApiError;
use crate::installer::resetting;
use crate::queue::Slots;
use crate::render::{self, BufferFull, Reply};

/// The `$GU` read, and the wait for a stored meter job, end this long after their start (D7, D8).
pub const BOUND_MS: u64 = 5000;

/// Outcomes kept for waiting handlers. One job runs at a time and a handler gives up after
/// [`BOUND_MS`], so this is room, not a limit.
const KEPT: usize = 4;

/// The `$GU` answer with the time it was taken (charger clock).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuAnswer {
    pub result: Result<u32, EnergyReadError>,
    pub answered_at_ms: u64,
}

/// `Link::request_energy_read` and `Link::take_energy_read`, as the handlers see them.
pub trait GuPort {
    /// `Err(LinkNotReady)` at once when the link is not up, `Err(Busy)` while a read is pending.
    fn request(&mut self, now_ms: u64) -> Result<(), EnergyReadError>;
    /// The answer, once.
    fn take(&mut self) -> Option<GuAnswer>;
}

/// A `$GU` total in Wh with the time of its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuValue {
    pub total_wh: u32,
    pub answered_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuPoll {
    Pending,
    /// The controller's total, or why there is none; past the bound it is `Failed`.
    Done(Result<GuValue, EnergyReadError>),
}

/// One request's `$GU` read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuRead {
    deadline_ms: u64,
}

impl GuRead {
    pub fn start(port: &mut impl GuPort, now_ms: u64) -> Result<GuRead, EnergyReadError> {
        port.request(now_ms)?;
        Ok(GuRead {
            deadline_ms: now_ms.saturating_add(BOUND_MS),
        })
    }

    /// An answer taken after the bound is late: it counts as no answer, like silence.
    pub fn poll(&self, port: &mut impl GuPort, now_ms: u64) -> GuPoll {
        if let Some(a) = port.take() {
            return GuPoll::Done(match a.result {
                Ok(_) if a.answered_at_ms > self.deadline_ms => Err(EnergyReadError::Failed),
                Ok(total_wh) => Ok(GuValue {
                    total_wh,
                    answered_at_ms: a.answered_at_ms,
                }),
                Err(e) => Err(e),
            });
        }
        if now_ms > self.deadline_ms {
            GuPoll::Done(Err(EnergyReadError::Failed))
        } else {
            GuPoll::Pending
        }
    }
}

/// `GET installer/energy`.
#[derive(Serialize)]
struct EnergyDoc {
    total_wh: u64,
    import_allowed: bool,
    controller_total_wh: Option<u32>,
    import_wh: Option<u64>,
}

/// 200 of an import or a reset: the meter's total once saved.
#[derive(Serialize)]
struct TotalDoc {
    total_wh: u64,
}

/// What an import would set: the controller's total times the phase count, plus the open
/// session, which the controller has not added yet (D7). Whole Wh, as the state shows.
fn import_wh(meter: &Meter, phases: u8, controller_total_wh: u32) -> u64 {
    let session_wh = if meter.session_open() {
        meter.session_wh()
    } else {
        0
    };
    u64::from(controller_total_wh)
        .saturating_mul(u64::from(phases))
        .saturating_add(session_wh)
}

/// `GET installer/energy`, always 200: `read` is the `$GU` answer, `None` when the read failed,
/// the link is not up, another read is pending or no answer came in time.
pub fn render_energy(
    meter: &Meter,
    phases: u8,
    read: Option<u32>,
    buf: &mut [u8],
) -> Result<Reply, BufferFull> {
    render::json(
        200,
        &EnergyDoc {
            total_wh: meter.total_wh(),
            import_allowed: meter.importable(),
            controller_total_wh: read,
            import_wh: read.map(|wh| import_wh(meter, phases, wh)),
        },
        buf,
    )
}

/// The answer of an import or a reset: 200 with the total the completion left (from
/// [`WaitPoll`]), or the error.
pub fn render_job(result: Result<u64, ApiError>, buf: &mut [u8]) -> Result<Reply, BufferFull> {
    match result {
        Ok(total_wh) => render::json(200, &TotalDoc { total_wh }, buf),
        Err(e) => render::error(e, buf),
    }
}

fn stage_error(e: EnergyStageError) -> ApiError {
    match e {
        EnergyStageError::Resetting | EnergyStageError::Busy => ApiError::Busy,
        EnergyStageError::ImageNotConfirmed => ApiError::ImageNotConfirmed,
        EnergyStageError::NotImportable => ApiError::ImportNotAllowed,
        EnergyStageError::ControllerTotalChanged => ApiError::ControllerTotalChanged,
        // Only after the bound: `ImportFlow::poll` keeps waiting before it.
        EnergyStageError::AwaitingReading | EnergyStageError::SessionChanging => {
            ApiError::SessionChanging
        }
    }
}

/// `POST installer/energy/reset`, run by the task that owns `config`. 503 `busy` while a factory
/// reset holds the latch or runs, or another reset or import is pending.
pub fn stage_reset(config: &mut ConfigManager, slots: &Slots) -> Result<EnergyTicket, ApiError> {
    if resetting(config, slots) {
        return Err(ApiError::Busy);
    }
    config.stage_energy_reset().map_err(stage_error)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportPoll {
    /// Poll again after the next core-0 turn (or the answer).
    Pending,
    Staged(EnergyTicket),
    Refused(ApiError),
}

/// One `POST installer/energy/import`, from the request to the staging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportFlow {
    read: GuRead,
    confirmed_wh: u64,
    answer: Option<GuValue>,
}

impl ImportFlow {
    /// Asks for the `$GU` read: 503 `link_not_ready` (no link) or `busy` (a read is pending).
    pub fn start(
        port: &mut impl GuPort,
        now_ms: u64,
        confirmed_wh: u64,
    ) -> Result<ImportFlow, ApiError> {
        let read = GuRead::start(port, now_ms).map_err(|e| match e {
            EnergyReadError::Busy => ApiError::Busy,
            EnergyReadError::LinkNotReady | EnergyReadError::Failed => ApiError::EnergyLinkNotReady,
        })?;
        Ok(ImportFlow {
            read,
            confirmed_wh,
            answer: None,
        })
    }

    /// Called by the task that owns `config`, after each of its turns. No answer by the bound is
    /// 503 `link_not_ready`; no status reading after the answer by the bound is 409
    /// `session_changing`.
    pub fn poll(
        &mut self,
        port: &mut impl GuPort,
        config: &mut ConfigManager,
        slots: &Slots,
        now_ms: u64,
    ) -> ImportPoll {
        let answer = match self.answer {
            Some(a) => a,
            None => match self.read.poll(port, now_ms) {
                GuPoll::Pending => return ImportPoll::Pending,
                GuPoll::Done(Err(_)) => return ImportPoll::Refused(ApiError::EnergyLinkNotReady),
                GuPoll::Done(Ok(a)) => *self.answer.insert(a),
            },
        };
        if resetting(config, slots) {
            return ImportPoll::Refused(ApiError::Busy);
        }
        match config.stage_energy_import(
            self.confirmed_wh,
            u64::from(answer.total_wh),
            answer.answered_at_ms,
        ) {
            Ok(ticket) => ImportPoll::Staged(ticket),
            Err(EnergyStageError::AwaitingReading) if now_ms <= self.read.deadline_ms => {
                ImportPoll::Pending
            }
            Err(e) => ImportPoll::Refused(stage_error(e)),
        }
    }
}

/// Outcomes of the staged meter jobs, from the manager's completions.
#[derive(Debug, Default)]
pub struct EnergyResults {
    /// Per ticket: the meter total right after the job was stored and applied, or `None` when
    /// the store failed.
    done: Deque<(EnergyTicket, Option<u64>), KEPT>,
}

impl EnergyResults {
    pub const fn new() -> Self {
        Self { done: Deque::new() }
    }

    /// Every completion of the config manager, in order; only the energy ones count. `meter` is
    /// read now, in the turn that delivers the completion: the manager has applied the job and
    /// no later energy is added before this call.
    pub fn completed(&mut self, completion: &Completion, meter: &Meter) {
        let (ticket, stored) = match *completion {
            Completion::EnergyStored { ticket } => (ticket, Some(meter.total_wh())),
            Completion::EnergyRefused { ticket } => (ticket, None),
            _ => return,
        };
        if self.done.is_full() {
            self.done.pop_front();
        }
        // Cannot fail: room was made above.
        let _ = self.done.push_back((ticket, stored));
    }

    fn outcome(&self, ticket: EnergyTicket) -> Option<Option<u64>> {
        self.done
            .iter()
            .find(|(t, _)| *t == ticket)
            .map(|(_, stored)| *stored)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitPoll {
    Pending,
    /// Stored (200 with the total), refused by the store (503 `storage_error`), or not finished
    /// within the bound (504 `save_pending`).
    Done(Result<u64, ApiError>),
}

/// A handler's wait for its staged job's completion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnergyWait {
    ticket: EnergyTicket,
    deadline_ms: u64,
}

impl EnergyWait {
    pub fn new(ticket: EnergyTicket, staged_at_ms: u64) -> Self {
        Self {
            ticket,
            deadline_ms: staged_at_ms.saturating_add(BOUND_MS),
        }
    }

    /// A result found is returned even past the bound: the job ended, the truth is known.
    pub fn poll(&self, results: &EnergyResults, now_ms: u64) -> WaitPoll {
        match results.outcome(self.ticket) {
            Some(Some(total_wh)) => WaitPoll::Done(Ok(total_wh)),
            Some(None) => WaitPoll::Done(Err(ApiError::StorageError)),
            None if now_ms > self.deadline_ms => WaitPoll::Done(Err(ApiError::SavePending)),
            None => WaitPoll::Pending,
        }
    }
}
