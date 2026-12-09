//! The host-testable half of the command path to the charger loop (design D4, "A 504 command is
//! never applied later"). The firmware glue owns the bounded channel, the wait and the tasks;
//! this module owns the rules that make a 504 honest and keep the path from wedging:
//!
//! - a queued command carries a deadline (submit time + [`REPLY_TIMEOUT_MS`]) and a [`Ticket`]
//!   for one slot of [`Slots`];
//! - the charger loop applies a command only through [`Slots::run`], which refuses it once the
//!   deadline has passed or its handler is gone. `run` is one synchronous critical section from
//!   the check to the stored reply (the closure cannot await), so a handler never sees a command
//!   half-applied and a 504 command changes nothing when the loop resumes;
//! - the handler holds a [`Pending`], which frees its slot when dropped. A handler future that
//!   is cancelled (client gone, caller timed out) therefore cannot leak a slot, however it ends;
//! - a slot is reused with a new generation, so a late reply to one request is never read as
//!   the reply to another.
//!
//! Sans-IO: callers pass `now_ms`. The table sits behind a `critical_section` mutex, so the
//! network core and the charger core share one `static Slots`. That lock is blocking and held
//! across `apply` (the charger's `command`, a short pure call): the glue's critical-section
//! implementation must be a plain blocking one, and nothing may be awaited inside `apply`
//! (the closure is synchronous, so the compiler enforces it). `apply` must not call back into
//! `Slots`: the table is already borrowed and a nested call panics.

use core::cell::RefCell;

use critical_section::Mutex;
use evse_core::charger::{Accepted, Command, Rejected};

use crate::command::Outcome;

/// How long a handler waits for the charger's reply once its command is queued.
pub const REPLY_TIMEOUT_MS: u64 = 1000;

/// One slot per concurrent HTTP connection (design D8).
pub const SLOTS: usize = 4;

type Reply = Result<Accepted, Rejected>;

/// Names one request's slot for as long as its generation is current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    index: usize,
    generation: u32,
}

impl Ticket {
    /// Which of the [`SLOTS`] the ticket names (diagnostics and tests).
    pub const fn slot(self) -> usize {
        self.index
    }
}

/// What goes through the channel to the charger loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedCommand {
    pub command: Command,
    pub ticket: Ticket,
    /// The command must not be started after this time.
    pub deadline_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Free,
    /// Queued, not started.
    Open,
    /// Applied; the handler has not collected the reply.
    Done(Reply),
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    generation: u32,
    state: State,
}

const FREE: Slot = Slot {
    generation: 0,
    state: State::Free,
};

#[derive(Debug)]
pub struct Slots {
    table: Mutex<RefCell<[Slot; SLOTS]>>,
}

impl Default for Slots {
    fn default() -> Self {
        Self::new()
    }
}

impl Slots {
    pub const fn new() -> Self {
        Slots {
            table: Mutex::new(RefCell::new([FREE; SLOTS])),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut [Slot; SLOTS]) -> R) -> R {
        critical_section::with(|cs| f(&mut self.table.borrow(cs).borrow_mut()))
    }

    /// Handler: take a slot for `command` queued at `now_ms`. `None` when every slot is taken,
    /// which the handler answers with 503 `busy`, applying nothing. Send the [`QueuedCommand`]
    /// with a non-blocking `try_send`; if the channel is full, drop the [`Pending`].
    pub fn submit(&self, command: Command, now_ms: u64) -> Option<(Pending<'_>, QueuedCommand)> {
        let ticket = self.with(|slots| {
            let (index, slot) = slots
                .iter_mut()
                .enumerate()
                .find(|(_, s)| s.state == State::Free)?;
            slot.generation = slot.generation.wrapping_add(1);
            slot.state = State::Open;
            Some(Ticket {
                index,
                generation: slot.generation,
            })
        })?;
        let queued = QueuedCommand {
            command,
            ticket,
            deadline_ms: now_ms.saturating_add(REPLY_TIMEOUT_MS),
        };
        Some((
            Pending {
                slots: self,
                ticket,
            },
            queued,
        ))
    }

    /// Charger loop: apply `queued` with `apply` (normally `Charger::command`) if its handler
    /// still waits and its deadline has not passed, and store the reply. Returns false, with
    /// `apply` not called, when the command is dropped; a slot found past its deadline is freed.
    /// The whole call is one critical section: keep `apply` short and non-blocking.
    pub fn run(
        &self,
        queued: &QueuedCommand,
        now_ms: u64,
        apply: impl FnOnce(Command) -> Reply,
    ) -> bool {
        self.with(|slots| {
            let Some(slot) = current(slots, queued.ticket) else {
                return false;
            };
            if slot.state != State::Open {
                return false;
            }
            if now_ms > queued.deadline_ms {
                slot.state = State::Free;
                return false;
            }
            slot.state = State::Done(apply(queued.command));
            true
        })
    }

    /// Slots not in use (diagnostics and tests).
    pub fn free_count(&self) -> usize {
        self.with(|slots| slots.iter().filter(|s| s.state == State::Free).count())
    }
}

fn current(slots: &mut [Slot; SLOTS], ticket: Ticket) -> Option<&mut Slot> {
    slots
        .get_mut(ticket.index)
        .filter(|s| s.generation == ticket.generation)
}

/// The handler's claim on a slot. Dropping it, at any point and in any state, frees the slot, so
/// a cancelled handler cannot leak one; a command still queued is then dropped by [`Slots::run`].
#[derive(Debug)]
pub struct Pending<'a> {
    slots: &'a Slots,
    ticket: Ticket,
}

impl Pending<'_> {
    /// The reply is stored: [`finish`](Self::finish) would return it. One short lock, for the
    /// glue to wake on instead of always waiting out the deadline.
    pub fn is_done(&self) -> bool {
        self.slots.with(|slots| {
            matches!(
                current(slots, self.ticket),
                Some(Slot {
                    state: State::Done(_),
                    ..
                })
            )
        })
    }

    /// The wait is over: the charger's reply if it came, else [`Outcome::NoReply`] (504). In
    /// the second case the command is withdrawn and will never be applied. The reply is read
    /// and the slot freed in one critical section: were they two, the loop on the other core
    /// could apply the command between them, and the client would be told "not applied" about
    /// a command that was. Call it when the reply is signalled or at the deadline, and render
    /// the response only from its result (an outer timeout that drops the `Pending` must not
    /// answer 504 by itself).
    pub fn finish(self) -> Outcome {
        let reply = self.slots.with(|slots| {
            let slot = current(slots, self.ticket)?;
            let reply = match slot.state {
                State::Done(reply) => Some(reply),
                State::Open | State::Free => None,
            };
            slot.state = State::Free;
            reply
        });
        // `Drop` runs after this and finds the slot free or reused: it does nothing.
        reply.map_or(Outcome::NoReply, Outcome::Replied)
    }
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.slots.with(|slots| {
            if let Some(slot) = current(slots, self.ticket) {
                slot.state = State::Free;
            }
        });
    }
}
