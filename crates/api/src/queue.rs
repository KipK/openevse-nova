//! The host-testable half of the command path to the charger loop (design D4, "A 504 command is
//! never applied later"). The firmware glue owns the bounded channel, the wait and the tasks;
//! this module owns the rules that make a 504 honest:
//!
//! - a queued command carries a deadline (submit time + [`REPLY_TIMEOUT_MS`]) and a [`Ticket`]
//!   for one reply slot;
//! - the charger loop starts a command only through [`ReplySlots::begin`], which refuses it once
//!   the deadline has passed or the handler gave up, so a command that got 504 changes nothing
//!   when the loop resumes;
//! - a slot is reused with a new generation, so a late reply to one request can never be read
//!   as the reply to another.
//!
//! Sans-IO: callers pass `now_ms` and share a `ReplySlots` behind their own lock.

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
    /// The loop started it; its reply is due.
    Running,
    Done(Reply),
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    generation: u32,
    state: State,
}

/// What the handler finds when its wait ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GiveUp {
    /// The command was not started and never will be: 504 `outcome_unknown`.
    NotApplied,
    /// The loop is applying it right now (one non-blocking call): wait for [`ReplySlots::poll`].
    Running,
    /// The reply arrived in time after all.
    Replied(Reply),
}

#[derive(Debug)]
pub struct ReplySlots {
    slots: [Slot; SLOTS],
}

impl Default for ReplySlots {
    fn default() -> Self {
        ReplySlots {
            slots: [Slot {
                generation: 0,
                state: State::Free,
            }; SLOTS],
        }
    }
}

impl ReplySlots {
    /// Handler: take a slot for `command` queued at `now_ms`. `None` when every slot is taken,
    /// which the handler answers with 503 `busy`, applying nothing.
    pub fn submit(&mut self, command: Command, now_ms: u64) -> Option<QueuedCommand> {
        let (index, slot) = self
            .slots
            .iter_mut()
            .enumerate()
            .find(|(_, s)| s.state == State::Free)?;
        slot.generation = slot.generation.wrapping_add(1);
        slot.state = State::Open;
        Some(QueuedCommand {
            command,
            ticket: Ticket {
                index,
                generation: slot.generation,
            },
            deadline_ms: now_ms.saturating_add(REPLY_TIMEOUT_MS),
        })
    }

    /// Handler: the channel refused the command; release the slot.
    pub fn cancel(&mut self, ticket: Ticket) {
        if let Some(slot) = self.current(ticket) {
            slot.state = State::Free;
        }
    }

    /// Charger loop: the command to apply, or `None` to drop it unapplied because its deadline
    /// passed or its handler is gone. On `Some` the slot is `Running`, so the handler cannot
    /// give up on a command that is being applied.
    pub fn begin(&mut self, queued: &QueuedCommand, now_ms: u64) -> Option<Command> {
        let live = now_ms <= queued.deadline_ms;
        let slot = self.current(queued.ticket)?;
        if slot.state != State::Open || !live {
            return None;
        }
        slot.state = State::Running;
        Some(queued.command)
    }

    /// Charger loop: the reply of a command it began. Returns false (and drops the reply) when
    /// the ticket is no longer current.
    pub fn complete(&mut self, ticket: Ticket, reply: Reply) -> bool {
        match self.current(ticket) {
            Some(slot) if slot.state == State::Running => {
                slot.state = State::Done(reply);
                true
            }
            _ => false,
        }
    }

    /// Handler: the reply if it is there, releasing the slot.
    pub fn poll(&mut self, ticket: Ticket) -> Option<Reply> {
        let slot = self.current(ticket)?;
        if let State::Done(reply) = slot.state {
            slot.state = State::Free;
            return Some(reply);
        }
        None
    }

    /// Handler: the wait is over. A command still queued is withdrawn, so the loop drops it
    /// when it gets there; one the loop is applying must be waited for.
    pub fn give_up(&mut self, ticket: Ticket) -> GiveUp {
        let Some(slot) = self.current(ticket) else {
            return GiveUp::NotApplied;
        };
        match slot.state {
            State::Open => {
                // Free, so `begin` refuses the queued entry; a reuse bumps the generation.
                slot.state = State::Free;
                GiveUp::NotApplied
            }
            State::Running => GiveUp::Running,
            State::Done(reply) => {
                slot.state = State::Free;
                GiveUp::Replied(reply)
            }
            State::Free => GiveUp::NotApplied,
        }
    }

    fn current(&mut self, ticket: Ticket) -> Option<&mut Slot> {
        self.slots
            .get_mut(ticket.index)
            .filter(|s| s.generation == ticket.generation)
    }
}

impl GiveUp {
    /// The outcome to render, `None` while the loop is still applying the command.
    pub fn outcome(self) -> Option<Outcome> {
        match self {
            GiveUp::NotApplied => Some(Outcome::NoReply),
            GiveUp::Replied(reply) => Some(Outcome::Replied(reply)),
            GiveUp::Running => None,
        }
    }
}
