//! Factory reset from the button of the Wi-Fi board (change `m4-physical-recovery`, design D3), as a
//! sans-IO state machine beside [`super::ResetFlow`]. It asks for no PIN and makes no session: its
//! key is the [`ResetGesture`], which only the button's own state machine builds, so no route can
//! start it. In exchange it refuses everything but a charger that is proven unplugged and at rest,
//! before Off and again after it.
//!
//! 1. [`BoardReset::begin`] checks the unit and the last reading, then takes the factory-reset latch
//!    and queues `SetMode(Off)` in one critical section ([`Slots`]). It never waits for what is under
//!    way: the gesture is spent either way (I1).
//! 2. [`BoardReset::settle`], every [`SETTLE_EVERY_MS`], waits for the reply to Off, then asks for a
//!    numbered status read, again every second, until one proves what I3 wants.
//! 3. [`Turn::Accepted`] carries the [`EraseOrder`]: from there it is the HTTP reset.
//!
//! Any [`Refusal`], and dropping the flow, erases nothing and releases the latch. An Off that was
//! applied stays. Nothing is stored here: a restart forgets the flow.
//!
//! **Glue obligations**: queue the command that `begin` returns, or drop the flow. Read the snapshot
//! and the [`Reading`] before the clock: a reading later than `now_ms` proves nothing and ends the
//! reset. On `Accepted`, with no `.await` in between, end the console option, drop the order and wake
//! the task that owns the `ConfigManager`.

use config::PinStatus;
use evse_core::board_button::ResetGesture;
use evse_core::charger::LinkStatus;
use rapi::link::{unplugged_at_rest, Health, Snapshot as LinkSnapshot};

use super::{stopped, PAUSE_WAIT_MS};
use crate::queue::{EraseOrder, Exclusive, Pending, QueuedCommand, Slots};
use crate::state::Snapshot;

/// The period of [`BoardReset::settle`].
pub const SETTLE_EVERY_MS: u64 = 250;
/// A status read that proved nothing is asked for again after this time.
const ASK_AGAIN_MS: u64 = 1_000;
/// The reading that proves the rest is at most this old.
const PROOF_MAX_AGE_MS: u64 = 2_000;

/// Why a reset from the board ended without erasing. Its name is what the log says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    StorageReadOnly,
    /// The stored installer credentials cannot be read.
    RecoveryRequired,
    LinkNotUp,
    /// A vehicle, a fault, a closed relay, the boot lock, or a reading that does not tell.
    NotUnpluggedAtRest,
    /// Another reset, an update, a pending restart or an installer command.
    Busy,
    /// No reply to Off in time, or it was refused.
    OffNotApplied,
    /// No proof within [`PAUSE_WAIT_MS`] of the reply to Off.
    NotProvenInTime,
}

/// What the unit itself must allow.
#[derive(Debug, Clone, Copy)]
pub struct Unit {
    pub storage_read_only: bool,
    pub pin: PinStatus,
}

/// The link's latest status reading.
#[derive(Debug, Clone, Copy)]
pub struct Reading<'a> {
    pub link: &'a LinkSnapshot,
    pub health: Health,
    /// How old a polled reading may be.
    pub max_age_ms: u64,
    /// The number of the last request that a `$GS` sent after it has answered.
    pub answered: u32,
}

impl Reading<'_> {
    fn check(&self, now_ms: u64, max_age_ms: u64) -> Result<(), Refusal> {
        if self.health != Health::Up {
            Err(Refusal::LinkNotUp)
        } else if !unplugged_at_rest(self.link, self.health, now_ms, max_age_ms) {
            Err(Refusal::NotUnpluggedAtRest)
        } else {
            Ok(())
        }
    }
}

/// Where a turn leaves the reset.
#[derive(Debug)]
#[must_use = "a dropped reset ends; a dropped order orders the erase"]
pub enum Turn<'a> {
    /// Settle again after [`SETTLE_EVERY_MS`].
    Wait(BoardReset<'a>),
    /// Off is applied and the charger proven unplugged after it: see the module's glue obligations.
    Accepted(EraseOrder<'a>),
}

#[derive(Debug)]
enum Phase<'a> {
    Replying {
        pending: Pending<'a>,
        deadline_ms: u64,
    },
    Proving {
        /// The reply to Off was seen.
        since_ms: u64,
        /// The number of the latest status request, and its time.
        request: u32,
        asked_at_ms: u64,
    },
}

/// One reset from the board, from the gesture to the erase order. It holds the factory-reset latch.
#[derive(Debug)]
#[must_use = "a dropped reset ends"]
pub struct BoardReset<'a> {
    hold: Exclusive<'a>,
    phase: Phase<'a>,
}

impl<'a> BoardReset<'a> {
    /// Starts the reset that `_gesture` asks for, or refuses it for good. The command goes to the
    /// charger loop at once; if there is no room, drop the reset.
    pub fn begin(
        _gesture: ResetGesture,
        unit: Unit,
        reading: Reading<'_>,
        now_ms: u64,
        slots: &'a Slots,
    ) -> Result<(Self, QueuedCommand), Refusal> {
        if unit.storage_read_only {
            return Err(Refusal::StorageReadOnly);
        }
        credentials_readable(unit.pin)?;
        reading.check(now_ms, reading.max_age_ms)?;
        let (hold, pending, queued) = slots
            .submit_exclusive_at_board(now_ms)
            .ok_or(Refusal::Busy)?;
        let phase = Phase::Replying {
            pending,
            deadline_ms: queued.deadline_ms,
        };
        Ok((Self { hold, phase }, queued))
    }

    /// One turn. `snapshot` is the latest one that core 1 published; `ask` asks it for a status read
    /// now and returns the number of the request.
    pub fn settle(
        self,
        snapshot: &Snapshot,
        reading: Reading<'_>,
        now_ms: u64,
        ask: impl FnOnce() -> u32,
    ) -> Result<Turn<'a>, Refusal> {
        let Self { hold, phase } = self;
        let (since_ms, request, asked_at_ms) = match phase {
            Phase::Replying {
                pending,
                deadline_ms,
            } => {
                let phase = if pending.is_done() || now_ms > deadline_ms {
                    let reply = pending.finish().into_result();
                    reply.map_err(|_| Refusal::OffNotApplied)?;
                    Phase::Proving {
                        since_ms: now_ms,
                        request: ask(),
                        asked_at_ms: now_ms,
                    }
                } else {
                    Phase::Replying {
                        pending,
                        deadline_ms,
                    }
                };
                return Ok(Turn::Wait(Self { hold, phase }));
            }
            Phase::Proving {
                since_ms,
                request,
                asked_at_ms,
            } => (since_ms, request, asked_at_ms),
        };
        // First: a turn that comes late must not accept a reading that would prove the rest.
        if now_ms.saturating_sub(since_ms) >= PAUSE_WAIT_MS {
            return Err(Refusal::NotProvenInTime);
        }
        // Before `stopped`, which takes a link that is down for a pause. The snapshot may be older
        // than the reading.
        if snapshot.state.link != LinkStatus::Up {
            return Err(Refusal::LinkNotUp);
        }
        // Whatever its age, the last reading must not disprove the rest: it did not at `begin`.
        reading.check(now_ms, u64::MAX)?;
        let proven = stopped(snapshot, since_ms, now_ms)
            && reading.answered == request
            && reading.check(now_ms, PROOF_MAX_AGE_MS).is_ok();
        if proven {
            return Ok(Turn::Accepted(hold.accept_erase()));
        }
        let (request, asked_at_ms) = if now_ms.saturating_sub(asked_at_ms) >= ASK_AGAIN_MS {
            (ask(), now_ms)
        } else {
            (request, asked_at_ms)
        };
        let phase = Phase::Proving {
            since_ms,
            request,
            asked_at_ms,
        };
        Ok(Turn::Wait(Self { hold, phase }))
    }
}

/// A unit whose installer credentials cannot be read keeps to the USB recovery (`m1-config` D4).
/// Two things rest on it: the erase order takes the credentials last, so that a cut leaves the unit
/// claimed, which fails when they are missing already; and the glue says `RecoveryRequired` when
/// there is no `ConfigManager` to erase anything.
fn credentials_readable(pin: PinStatus) -> Result<(), Refusal> {
    match pin {
        PinStatus::RecoveryRequired => Err(Refusal::RecoveryRequired),
        PinStatus::Unclaimed | PinStatus::Claimed => Ok(()),
    }
}
