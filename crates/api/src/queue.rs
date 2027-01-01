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
//! **Factory-reset latch** (design D3 "Factory reset"). The latch lives here, in the critical
//! section of the slots, so its rules hold whatever the task layout:
//! - [`Slots::submit_exclusive`] latches and queues the reset's command in one critical section,
//!   and refuses while latched;
//! - [`Slots::submit`] refuses while latched (503 `busy`, nothing queued);
//! - [`Slots::run`] refuses every other command while latched, even one queued before the latch:
//!   it is dropped unapplied, its slot freed, and its handler answers 503 `busy`. So from the
//!   latch to the restart (or the release) no command but the reset's own is applied.
//!
//! The [`Exclusive`] guard releases the latch when dropped during the pause. Once the erase is
//! accepted ([`Exclusive::accept_erase`]) the latch is held until the restart. Sources that do
//! not queue through `Slots` (the front button on core 1, a scheduler) must consult
//! [`Slots::is_latched`] before acting (firmware glue, tasks.md follow-up).
//!
//! Sans-IO: callers pass `now_ms`. The table sits behind a `critical_section` mutex, so the
//! network core and the charger core share one `static Slots`. That lock is blocking and held
//! across `apply` (the charger's `command`, a short pure call): the glue's critical-section
//! implementation must be a plain blocking one, and nothing may be awaited inside `apply`
//! (the closure is synchronous, so the compiler enforces it). `apply` must not call back into
//! `Slots`: the table is already borrowed and a nested call panics.

use core::cell::RefCell;

use critical_section::Mutex;
use evse_core::charger::{Accepted, Command, Mode, Rejected};

use crate::command::{is_stop, Outcome};
use crate::error::ApiError;

mod installer;
pub(crate) use installer::Uploading;
pub use installer::{InstallerWait, LanguageJob};

/// How long a handler waits for the charger's reply once its command is queued.
pub const REPLY_TIMEOUT_MS: u64 = 1000;

/// The commands that wait for an answer at the same time, from the HTTP connections, which are more,
/// and from the MQTT task, which submits one at a time. One that finds no slot is `busy`. The last
/// free slot takes only a stop, over HTTP as over MQTT, so four other commands that wait never make
/// one busy (`m3-mqtt-discovery` D4, INV3). The channel to the charger loop holds as many.
pub const SLOTS: usize = 5;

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
    /// Dropped unapplied by [`Slots::run`] under the latch. Free for reuse; its handler, while
    /// the generation is current, answers 503 `busy`.
    Refused,
}

impl State {
    fn is_free(self) -> bool {
        matches!(self, State::Free | State::Refused)
    }
}

#[derive(Debug, Clone, Copy)]
struct Slot {
    generation: u32,
    state: State,
    /// Queued by a factory reset, with its latch: the latch does not refuse it.
    exclusive: bool,
}

const FREE: Slot = Slot {
    generation: 0,
    state: State::Free,
    exclusive: false,
};

/// Where the factory-reset latch stands. Every state but `Open` refuses other commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Latch {
    Open,
    /// A reset pauses the charger. Released if it ends without erasing.
    Pausing,
    /// The pause is confirmed; the 202 is being written. Held until the restart.
    EraseAccepted,
    /// The erase is ordered: the config owner calls `ConfigManager::factory_reset`, then
    /// restarts once `reset_complete()`. Held until the restart.
    Erasing,
}

#[derive(Debug)]
struct Table {
    slots: [Slot; SLOTS],
    latch: Latch,
    /// A firmware update switched the boot slot and waits for its restart (`m1-ota` D2
    /// `Switched`). Held until the restart; only a factory reset is refused for it, so an Off
    /// still reaches the store in that window.
    switched: bool,
    /// The number of the upload whose update hold is in force, 0 for none (`m2-ota-not-while-
    /// charging` D2, A27). Set and cleared only through a [`HoldToken`], under this critical
    /// section; core 1 reads it before each input call ([`Slots::update_hold`]).
    update_hold: u32,
    /// The `otadata` sequence of a switch made by an upload that owned a [`HoldToken`], 0 for
    /// none: a foreign-confirmed switch leaves it 0, so no hand-over note follows it. Set with
    /// `switched`, cleared with it.
    handover_seq: u32,
    /// Commands applied by [`Slots::run`] (wraps).
    runs: u32,
    /// [`Table::runs`] as of the last published snapshot ([`Slots::published`]).
    published: u32,
    /// The one installer command, from its request until its handler has the outcome.
    installer: Option<installer::Request>,
    /// The number of the last one (wraps).
    installer_id: u32,
    /// An upload was admitted and has not ended, with an update hold or not.
    uploading: bool,
    /// A language is downloaded or removed (`m6-language-packs`).
    language: bool,
    /// A restart of Nova was asked. Never cleared: it always comes.
    nova_restarts: bool,
}

#[derive(Debug)]
pub struct Slots {
    table: Mutex<RefCell<Table>>,
}

impl Default for Slots {
    fn default() -> Self {
        Self::new()
    }
}

impl Slots {
    pub const fn new() -> Self {
        Slots {
            table: Mutex::new(RefCell::new(Table {
                slots: [FREE; SLOTS],
                latch: Latch::Open,
                switched: false,
                update_hold: 0,
                handover_seq: 0,
                runs: 0,
                published: 0,
                installer: None,
                installer_id: 0,
                uploading: false,
                language: false,
                nova_restarts: false,
            })),
        }
    }

    fn with_table<R>(&self, f: impl FnOnce(&mut Table) -> R) -> R {
        critical_section::with(|cs| f(&mut self.table.borrow(cs).borrow_mut()))
    }

    fn with<R>(&self, f: impl FnOnce(&mut [Slot; SLOTS]) -> R) -> R {
        self.with_table(|t| f(&mut t.slots))
    }

    /// Handler: take a slot for `command` queued at `now_ms`. `None` when no slot is free for it
    /// (the last one takes only a stop) or a factory reset holds the latch, which the handler
    /// answers with 503 `busy`, applying nothing. Send the [`QueuedCommand`] with a non-blocking
    /// `try_send`; if the channel is full, drop the [`Pending`].
    pub fn submit(&self, command: Command, now_ms: u64) -> Option<(Pending<'_>, QueuedCommand)> {
        let ticket = self.with_table(|t| {
            if t.latch != Latch::Open {
                return None;
            }
            take(&mut t.slots, command, false)
        })?;
        Some(self.queued(command, ticket, now_ms))
    }

    /// The factory reset's command: latch and take a slot in one critical section. `None`, with
    /// nothing latched, when already latched, no slot is free for it, or the controller restarts.
    /// The latch is held while the returned [`Exclusive`] lives.
    pub fn submit_exclusive(
        &self,
        command: Command,
        now_ms: u64,
    ) -> Option<(Exclusive<'_>, Pending<'_>, QueuedCommand)> {
        self.latch_for(command, now_ms, |t| {
            t.latch != Latch::Open || t.switched || t.controller_restarting()
        })
    }

    /// [`Slots::submit_exclusive`] of `SetMode(Off)` for the reset from the board
    /// (`m4-physical-recovery` D3), which no one can ask to come back later: refused, with nothing
    /// latched, for an upload, an update hold, a pending restart and any installer command under way
    /// too. `pub(crate)`: only [`crate::reset::board::BoardReset`], which takes the proof of the
    /// gesture, gets here.
    pub(crate) fn submit_exclusive_at_board(
        &self,
        now_ms: u64,
    ) -> Option<(Exclusive<'_>, Pending<'_>, QueuedCommand)> {
        self.latch_for(
            Command::SetMode(Mode::Off),
            now_ms,
            Table::refuses_reset_at_board,
        )
    }

    fn latch_for(
        &self,
        command: Command,
        now_ms: u64,
        refused: impl FnOnce(&Table) -> bool,
    ) -> Option<(Exclusive<'_>, Pending<'_>, QueuedCommand)> {
        let ticket = self.with_table(|t| {
            if refused(t) {
                return None;
            }
            let ticket = take(&mut t.slots, command, true)?;
            t.latch = Latch::Pausing;
            Some(ticket)
        })?;
        let (pending, queued) = self.queued(command, ticket, now_ms);
        Some((Exclusive { slots: self }, pending, queued))
    }

    /// A factory reset holds the command path: every command source refuses with 503 `busy`.
    pub fn is_latched(&self) -> bool {
        self.latch() != Latch::Open
    }

    /// The firmware switch is done and the restart is pending: a factory reset is refused with
    /// 503 `busy` (`m1-ota` D2).
    pub fn is_switched(&self) -> bool {
        self.with_table(|t| t.switched)
    }

    /// Moves to `Switched` unless a factory reset holds the latch, checked and moved in one
    /// critical section so the two cannot race: 503 `busy`, nothing switched, if it does.
    /// `handover_seq` is the `otadata` sequence of the switch when the switching upload owns a
    /// [`HoldToken`], else 0 (design D5, A32).
    pub(crate) fn enter_switched(&self, handover_seq: u32) -> Result<(), ApiError> {
        self.with_table(|t| {
            if t.latch != Latch::Open {
                return Err(ApiError::Busy);
            }
            t.switched = true;
            t.handover_seq = handover_seq;
            Ok(())
        })
    }

    /// Leaves `Switched`: a failed switch was restored, `otadata` is as before it (`m1-ota` D7).
    pub(crate) fn leave_switched(&self) {
        self.with_table(|t| {
            t.switched = false;
            t.handover_seq = 0;
        });
    }

    /// Core 1: the number of the upload whose update hold is in force, 0 for none. Give it to
    /// `Charger::hold_for_update` before each input call (design D2).
    pub fn update_hold(&self) -> u32 {
        self.with_table(|t| t.update_hold)
    }

    /// Raises the update hold for upload `number`. `None` for 0: 0 means "no hold" on the other
    /// side of the cell, so it can never be a hold. The update latch guarantees one upload at a
    /// time, so the cell is overwritten.
    pub(crate) fn raise_hold(&self, number: u32) -> Option<HoldToken<'_>> {
        if number == 0 {
            return None;
        }
        self.with_table(|t| t.update_hold = number);
        Some(HoldToken {
            slots: self,
            number,
        })
    }

    /// Charger loop: gives `keep` what the hand-over note depends on
    /// ([`crate::handover::note_to_keep`]), and holds the critical section until it returns, so
    /// no command is queued and no switch recorded between that decision and the store of the
    /// words. The view cannot leave the closure. Both cores wait on this section: `keep` only
    /// loads and stores the words. No log line, no allocation and no call into `Slots` (it
    /// panics); return what there is to log and log it afterwards.
    pub fn with_note_view<R: Copy>(&self, keep: impl FnOnce(&NoteView) -> R) -> R {
        self.with_table(|t| {
            keep(&NoteView {
                switched: t.switched,
                handover_seq: t.handover_seq,
                no_slot_open: !t.slots.iter().any(|s| s.state == State::Open),
            })
        })
    }

    pub fn latch(&self) -> Latch {
        self.with_table(|t| t.latch)
    }

    /// Config owner: the erase is ordered; call `ConfigManager::factory_reset` (idempotent).
    pub fn erase_ordered(&self) -> bool {
        self.latch() == Latch::Erasing
    }

    fn queued(
        &self,
        command: Command,
        ticket: Ticket,
        now_ms: u64,
    ) -> (Pending<'_>, QueuedCommand) {
        let queued = QueuedCommand {
            command,
            ticket,
            deadline_ms: now_ms.saturating_add(REPLY_TIMEOUT_MS),
        };
        (
            Pending {
                slots: self,
                ticket,
            },
            queued,
        )
    }

    fn move_latch(&self, from: Latch, to: Latch) {
        self.with_table(|t| {
            if t.latch == from {
                t.latch = to;
            }
        });
    }

    /// Charger loop: apply `queued` with `apply` (normally `Charger::command`) if its handler
    /// still waits, its deadline has not passed and no factory reset holds the latch (the
    /// reset's own command excepted), and store the reply. An applied command counts in
    /// [`Slots::runs`]. Returns false, with `apply` not
    /// called, when the command is dropped; a slot found past its deadline or refused by the
    /// latch is freed. The whole call is one critical section: keep `apply` short and
    /// non-blocking.
    pub fn run(
        &self,
        queued: &QueuedCommand,
        now_ms: u64,
        apply: impl FnOnce(Command) -> Reply,
    ) -> bool {
        self.with_table(|t| {
            let latched = t.latch != Latch::Open;
            let Some(slot) = current(&mut t.slots, queued.ticket) else {
                return false;
            };
            if slot.state != State::Open {
                return false;
            }
            if now_ms > queued.deadline_ms {
                slot.state = State::Free;
                return false;
            }
            if latched && !slot.exclusive {
                slot.state = State::Refused;
                return false;
            }
            slot.state = State::Done(apply(queued.command));
            t.runs = t.runs.wrapping_add(1);
            true
        })
    }

    /// Charger loop: the count of applied commands, read before it reads the snapshot it then
    /// publishes ([`Slots::published`]).
    pub fn runs(&self) -> u32 {
        self.with_table(|t| t.runs)
    }

    /// Charger loop: the snapshot read after [`Slots::runs`] returned `runs` is published.
    pub fn published(&self, runs: u32) {
        self.with_table(|t| t.published = runs);
    }

    /// Every applied command is in a published snapshot. A handler may answer a command before
    /// its snapshot is published (deadline path of the firmware's `command_path`), so the
    /// restart waits for this as well (firmware `restart.rs`).
    pub fn runs_published(&self) -> bool {
        self.with_table(|t| t.published == t.runs)
    }

    /// Slots not in use. All of them: every command is over, applied ones are in a published snapshot
    /// unless their answer could not wait for it ([`Self::runs_published`]).
    pub fn free_count(&self) -> usize {
        self.with(|slots| slots.iter().filter(|s| s.state.is_free()).count())
    }
}

/// What the hand-over note needs of the table, lent by [`Slots::with_note_view`].
#[derive(Debug)]
pub struct NoteView {
    /// A firmware switch is done or under way ([`Slots::is_switched`]).
    pub(crate) switched: bool,
    /// The `otadata` sequence of a switch by a held upload; 0 for none.
    pub(crate) handover_seq: u32,
    /// No command is queued and not yet applied. A freed slot counts as closed: its command is
    /// never applied.
    pub(crate) no_slot_open: bool,
}

/// An update hold in force. Dropping it clears the cell, but only if the cell still holds this
/// token's own number (compare and clear in one critical section), so a late drop never clears a
/// newer upload's hold (design I3). Created only by `Slots::raise_hold`.
#[derive(Debug)]
#[must_use = "dropping it releases the update hold"]
pub struct HoldToken<'a> {
    slots: &'a Slots,
    number: u32,
}

impl HoldToken<'_> {
    /// Keeps the hold in force until the restart: the switch is done (design D4).
    pub(crate) fn keep(self) {
        // Nothing to free: the token borrows the table and owns a number.
        core::mem::forget(self);
    }
}

impl Drop for HoldToken<'_> {
    fn drop(&mut self) {
        self.slots.with_table(|t| {
            if t.update_hold == self.number {
                t.update_hold = 0;
            }
        });
    }
}

fn take(slots: &mut [Slot; SLOTS], command: Command, exclusive: bool) -> Option<Ticket> {
    let mut free = slots
        .iter_mut()
        .enumerate()
        .filter(|(_, s)| s.state.is_free());
    let (index, slot) = free.next()?;
    // The last free slot is kept for a stop.
    if free.next().is_none() && !is_stop(command) {
        return None;
    }
    slot.generation = slot.generation.wrapping_add(1);
    slot.state = State::Open;
    slot.exclusive = exclusive;
    Some(Ticket {
        index,
        generation: slot.generation,
    })
}

fn current(slots: &mut [Slot; SLOTS], ticket: Ticket) -> Option<&mut Slot> {
    slots
        .get_mut(ticket.index)
        .filter(|s| s.generation == ticket.generation)
}

/// A factory reset's hold on the command path while it pauses the charger. Dropping it releases
/// the latch: the reset ended without erasing (an error, the timeout, the client gone).
#[derive(Debug)]
#[must_use = "dropping it releases the latch"]
pub struct Exclusive<'a> {
    slots: &'a Slots,
}

impl<'a> Exclusive<'a> {
    /// The pause is confirmed: from now on the latch is held until the restart. The erase is
    /// ordered when the returned [`EraseOrder`] is dropped.
    pub fn accept_erase(self) -> EraseOrder<'a> {
        self.slots.move_latch(Latch::Pausing, Latch::EraseAccepted);
        // `Drop` then finds the latch past `Pausing`: it does nothing.
        EraseOrder { slots: self.slots }
    }
}

impl Drop for Exclusive<'_> {
    fn drop(&mut self) {
        self.slots.move_latch(Latch::Pausing, Latch::Open);
    }
}

/// The accepted erase. The glue writes the 202 while holding it, then drops it, which orders
/// the erase ([`Slots::erase_ordered`]). A handler cancelled during the write (client gone)
/// drops it too, so the latch never stays held without an erase that ends in a restart. Never
/// leak it (`mem::forget`): the erase would never be ordered.
#[derive(Debug)]
#[must_use = "drop it once the 202 is written: that orders the erase"]
pub struct EraseOrder<'a> {
    slots: &'a Slots,
}

impl Drop for EraseOrder<'_> {
    fn drop(&mut self) {
        self.slots.move_latch(Latch::EraseAccepted, Latch::Erasing);
    }
}

/// The handler's claim on a slot. Dropping it, at any point and in any state, frees the slot, so
/// a cancelled handler cannot leak one; a command still queued is then dropped by [`Slots::run`].
#[derive(Debug)]
pub struct Pending<'a> {
    slots: &'a Slots,
    ticket: Ticket,
}

impl Pending<'_> {
    /// The answer is there: [`finish`](Self::finish) would return it. One short lock, for the
    /// glue to wake on instead of always waiting out the deadline.
    pub fn is_done(&self) -> bool {
        self.slots.with(|slots| {
            matches!(
                current(slots, self.ticket),
                Some(Slot {
                    state: State::Done(_) | State::Refused,
                    ..
                })
            )
        })
    }

    /// The wait is over: the charger's reply if it came, [`Outcome::QueueFull`] (503 `busy`) if
    /// the loop refused the command under the factory-reset latch, else [`Outcome::NoReply`]
    /// (504). In the last two cases the command was not applied and never will be. The answer
    /// is read and the slot freed in one critical section: were they two, the loop on the other
    /// core could apply the command between them, and the client would be told "not applied"
    /// about a command that was. Call it when the answer is signalled or at the deadline, and
    /// render the response only from its result (an outer timeout that drops the `Pending` must
    /// not answer 504 by itself).
    pub fn finish(self) -> Outcome {
        let outcome = self.slots.with(|slots| {
            let slot = current(slots, self.ticket)?;
            let outcome = match slot.state {
                State::Done(reply) => Some(Outcome::Replied(reply)),
                State::Refused => Some(Outcome::QueueFull),
                State::Open | State::Free => None,
            };
            slot.state = State::Free;
            outcome
        });
        // `Drop` runs after this and finds the slot free or reused: it does nothing.
        outcome.unwrap_or(Outcome::NoReply)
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
