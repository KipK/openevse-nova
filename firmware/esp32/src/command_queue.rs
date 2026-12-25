//! The queue of user commands, 0 -> 1 (changes `m1-firmware-integration` D3 and
//! `m2-pause-across-restart` D4). The channel is private to this module, so that a command has one
//! way to the control loop, [`queue`], which first clears the hand-over note.

use api::queue::{QueuedCommand, SLOTS};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex as CS;
use embassy_sync::channel::Channel;

use crate::shared::CORE1_WAKE;

/// One place per reply slot: a command that has its slot finds room, unless the control loop has not
/// taken yet those whose senders are gone.
static CMD: Channel<CS, QueuedCommand, SLOTS> = Channel::new();

/// Network side: clears the hand-over note, then queues `queued` and wakes the control loop. False,
/// with nothing queued, when the queue is full: the caller then drops its `Pending`.
///
/// `queued` comes from `Slots::submit` or `submit_exclusive`, so its slot is open: the control loop
/// cannot set the note again before it has taken the command. Even hung, it leaves no note that
/// would end the pause or the Off a user just asked for.
#[must_use]
pub fn queue(queued: QueuedCommand) -> bool {
    crate::handover_note::clear();
    let sent = CMD.try_send(queued).is_ok();
    if sent {
        CORE1_WAKE.signal(());
    }
    sent
}

/// Control loop: the next queued command.
pub fn take() -> Option<QueuedCommand> {
    CMD.try_receive().ok()
}
