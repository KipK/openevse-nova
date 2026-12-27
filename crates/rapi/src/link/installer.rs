//! The installer command (change `m3-cable-current-detection`, D2, D3, D7): one write to the
//! controller's own memory, sent once, on a state read for it, and judged on what is read back.
//!
//! Ownership: the link holds at most one command, from [`Link::submit_installer`] until it ends, and
//! the grant with it. A command ends with exactly one [`InstallerOutcome`]: returned by
//! `submit_installer` when it ends there, else left for [`Link::take_installer_outcome`].
//!
//! Before the write: the command waits behind every control, heartbeat, boot-lock and `$FF` frame.
//! It asks for a `$GS`, and leaves as the frame right after the answer, or never: any other frame in
//! between, or a stalled turn, asks for a new `$GS`. That answer and every `$AT` after it must allow
//! it ([`Link::installer_check`]), and the check runs once more as the frame is taken. It is given up
//! at its send deadline, at the end of its grant, when its `$GS` fails, on a controller reboot and
//! when the link is lost.
//!
//! After the write, whatever its end: no second write, a resync at once, and the value then read
//! decides. A reboot or another resync meanwhile changes nothing to that; a lost link ends it as
//! unknown. The slot stays taken until then. A Nova restart forgets the command: the next sync reads
//! the value.
use super::ops::{Op, Poll};
use super::snapshot::{vehicle_presence, VFLAG_EV_CONNECTED};
use super::{after, JustDone, Link, Phase, JUST_DONE_MS, STATE_BOOT, VFLAG_BOOT_LOCK};
use crate::frame::{Frame, SeqId};
use crate::installer::{InstallerCommand, InstallerGrant};

/// An installer command leaves within this time of its request, or never.
pub const INSTALLER_SEND_WINDOW_MS: u64 = 3000;

/// How an installer command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerOutcome {
    /// The controller already had the value asked for: nothing was written.
    AlreadySet,
    /// Written, and the value read back is the one asked for.
    Applied,
    /// The controller answered the write with its sequence id, and the value read back is not the
    /// one asked for.
    Refused,
    /// Written, perhaps: no answer that shows that the controller read it, and the value read back
    /// is not the one asked for, or could not be read.
    Unknown,
    /// Never written.
    NotSent(InstallerNotSent),
}

/// Why an installer command was never written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerNotSent {
    /// Another one has not ended, or a factory reset or a firmware update holds the charger.
    Busy,
    /// It did not get its turn before its send deadline.
    Expired,
    GrantExpired,
    /// The link does not carry this command.
    NotCarried,
    /// This controller cannot take it.
    NotOffered,
    /// The link is not synced.
    LinkNotReady,
    VehicleConnected,
    /// The state read for it does not tell, was not read, or the controller rebooted before.
    StateUnknown,
}

#[derive(Debug)]
enum Stage {
    Waiting {
        grant: InstallerGrant,
        send_by_ms: u64,
        /// [`Link::status_sends`] at the submission: only a `$GS` sent after it counts.
        status_sends: u64,
    },
    /// The frame is the one in flight.
    Sent,
    /// The write ended; the next completed sync shows the value.
    ReadBack {
        /// The controller answered it with its sequence id.
        answered: bool,
    },
}

#[derive(Debug)]
struct Pending {
    command: InstallerCommand,
    stage: Stage,
}

#[derive(Debug, Default)]
pub(crate) struct InstallerState {
    pending: Option<Pending>,
    outcome: Option<InstallerOutcome>,
}

#[cfg(test)]
impl InstallerState {
    pub(super) fn pending_none(&self) -> bool {
        self.pending.is_none()
    }
}

impl Link {
    /// Accept an installer command, or end it at once. After `Ok` the outcome comes from
    /// [`Link::take_installer_outcome`]. `send_by_ms`: [`INSTALLER_SEND_WINDOW_MS`] after the
    /// request; a later time counts as that long from now. The limits of
    /// [`Link::set_console_limits`] say whether the charger is held.
    pub fn submit_installer(
        &mut self,
        now_ms: u64,
        command: InstallerCommand,
        grant: InstallerGrant,
        send_by_ms: u64,
    ) -> Result<(), InstallerOutcome> {
        use InstallerNotSent::*;
        self.advance_clock(now_ms);
        self.check_timers();
        // One left by a caller that gave up is not the answer to this command, refused or not.
        self.installer.outcome = None;
        let send_by_ms = send_by_ms.min(after(self.now_ms, INSTALLER_SEND_WINDOW_MS));
        let refused = if self.installer.pending.is_some() || self.installer_held() {
            Some(Busy)
        } else if !command.carried() {
            Some(NotCarried)
        } else if self.phase != Phase::Synced {
            Some(LinkNotReady)
        } else if !command.offered_on(&self.snapshot.variant()) {
            Some(NotOffered)
        } else if self.now_ms >= grant.expires_ms() {
            Some(GrantExpired)
        } else if self.now_ms >= send_by_ms {
            Some(Expired)
        } else {
            None
        };
        if let Some(reason) = refused {
            return Err(InstallerOutcome::NotSent(reason));
        }
        if command.shown_by(&self.snapshot) == Some(true) {
            return Err(InstallerOutcome::AlreadySet);
        }
        self.installer.pending = Some(Pending {
            command,
            stage: Stage::Waiting {
                grant,
                send_by_ms,
                status_sends: self.status_sends,
            },
        });
        Ok(())
    }

    /// The outcome of the last accepted installer command, once.
    pub fn take_installer_outcome(&mut self) -> Option<InstallerOutcome> {
        self.installer.outcome.take()
    }

    // ---- crate-internal hooks ---------------------------------------------------------

    /// The slot after the feature requests: the command once its reading is there, else the `$GS`
    /// that brings it.
    pub(super) fn installer_pick(&self) -> Option<Op> {
        self.installer_waiting()?;
        if self.installer_just_read() {
            // Refused as it is taken if it may not leave any more.
            return Some(Op::Installer);
        }
        (self.now_ms >= self.state_read_retry_at_ms).then_some(Op::Poll(Poll::Status))
    }

    /// `schedule` picked [`Op::Installer`]: the check once more, at the moment of sending.
    /// `Some(frame)` to send; `None` when the command ended without a frame.
    pub(super) fn installer_take(&mut self, seq: SeqId) -> Option<Frame> {
        let command = self.installer.pending.as_ref()?.command;
        if let Err(outcome) = self.installer_check(command) {
            self.installer_end(outcome);
            return None;
        }
        let stage = self.installer.pending.take()?.stage;
        let Stage::Waiting { grant, .. } = stage else {
            debug_assert!(false, "installer command picked twice");
            self.installer.pending = Some(Pending { command, stage });
            return None;
        };
        match command.encode(seq, grant, self.now_ms) {
            Ok(frame) => {
                self.installer.pending = Some(Pending {
                    command,
                    stage: Stage::Sent,
                });
                Some(frame)
            }
            // Its timers ran on this turn, so an expired grant ended it before.
            Err(_) => {
                self.installer_end(InstallerOutcome::NotSent(InstallerNotSent::GrantExpired));
                None
            }
        }
    }

    /// An answered `$GS` that shows no reboot, once observed.
    pub(super) fn installer_reading(&mut self) {
        let Some(command) = self
            .installer_waiting()
            .filter(|_| self.installer_just_read())
        else {
            return;
        };
        if let Err(outcome) = self.installer_check(command) {
            self.installer_end(outcome);
        }
    }

    /// An `$AT`, once observed.
    pub(super) fn installer_event(&mut self, state: u8) {
        if state == STATE_BOOT {
            // Only the start of the controller reports this state (see `handle_event`), with or
            // without a boot lock.
            self.installer_never_sent(InstallerNotSent::StateUnknown);
        }
        self.installer_reading();
    }

    /// A polled `$GS` got no usable answer.
    pub(super) fn installer_reading_failed(&mut self) {
        // One sent before the submission was not for the command.
        let sends = self.status_sends;
        if self.installer_status_sends().is_some_and(|n| sends > n) {
            self.installer_never_sent(InstallerNotSent::StateUnknown);
        }
    }

    /// The write was answered with its sequence id (`answered`), refused without it, or timed out.
    pub(super) fn installer_write_ended(&mut self, answered: bool) {
        if let Some(p) = self.installer.pending.as_mut() {
            p.stage = Stage::ReadBack { answered };
        }
        self.resync_after_installer();
    }

    /// The controller rebooted. A write in flight may have been run before.
    pub(super) fn installer_rebooted(&mut self) {
        self.installer_never_sent(InstallerNotSent::StateUnknown);
        if let Some(stage @ Stage::Sent) = self.installer.pending.as_mut().map(|p| &mut p.stage) {
            *stage = Stage::ReadBack { answered: false };
        }
    }

    /// The link went down, or found the controller unsupported.
    pub(super) fn installer_link_lost(&mut self) {
        self.installer_never_sent(InstallerNotSent::StateUnknown);
        self.installer_end(InstallerOutcome::Unknown);
    }

    /// Synced: the snapshot was read again after the write.
    pub(super) fn installer_read_back(&mut self) {
        let Some(Pending {
            command,
            stage: Stage::ReadBack { answered },
        }) = self.installer.pending
        else {
            return;
        };
        self.installer_end(match command.shown_by(&self.snapshot) {
            Some(true) => InstallerOutcome::Applied,
            Some(false) if answered => InstallerOutcome::Refused,
            _ => InstallerOutcome::Unknown,
        });
    }

    pub(super) fn installer_timers(&mut self) {
        let Some((send_by_ms, expires_ms)) = self.installer_bounds() else {
            return;
        };
        if self.now_ms >= expires_ms {
            self.installer_never_sent(InstallerNotSent::GrantExpired);
        } else if self.now_ms >= send_by_ms {
            self.installer_never_sent(InstallerNotSent::Expired);
        }
    }

    /// When a waiting command must be given up.
    pub(super) fn installer_deadline(&self) -> Option<u64> {
        self.installer_bounds()
            .map(|(send_by_ms, expires_ms)| send_by_ms.min(expires_ms))
    }

    // ---- private ----------------------------------------------------------------------

    /// Whether `command` may be written now. A fault that its own setting causes is judged first
    /// (D7): the pilot is then not read, so only the flag 0x0100, which must be clear, is asked.
    /// Everywhere else, [`vehicle_presence`] and the boot lock released: before that the controller
    /// does not read the pilot either (F8).
    fn installer_check(&self, command: InstallerCommand) -> Result<(), InstallerOutcome> {
        let not_sent = |reason| Err(InstallerOutcome::NotSent(reason));
        if self.installer_held() {
            return not_sent(InstallerNotSent::Busy);
        }
        if command.shown_by(&self.snapshot) == Some(true) {
            return Err(InstallerOutcome::AlreadySet);
        }
        let fresh = |at_ms| self.now_ms <= after(at_ms, JUST_DONE_MS);
        let (Some(state), Some(vflags)) = (
            self.snapshot.state.filter(|s| fresh(s.observed_at_ms)),
            self.snapshot.vflags.filter(|v| fresh(v.observed_at_ms)),
        ) else {
            return not_sent(InstallerNotSent::StateUnknown);
        };
        if self.boot.boot_reported {
            return not_sent(InstallerNotSent::StateUnknown);
        }
        let boot_locked = vflags.value & VFLAG_BOOT_LOCK != 0;
        let flagged = vflags.value & VFLAG_EV_CONNECTED != 0;
        if !flagged && command.ends_own_fault(state.value, boot_locked) {
            return Ok(());
        }
        if boot_locked {
            return not_sent(InstallerNotSent::StateUnknown);
        }
        match vehicle_presence(&self.snapshot, self.health(), self.now_ms, JUST_DONE_MS) {
            Some(false) => Ok(()),
            Some(true) => not_sent(InstallerNotSent::VehicleConnected),
            None => not_sent(InstallerNotSent::StateUnknown),
        }
    }

    /// The last exchange is a `$GS` sent after the submission, just answered.
    fn installer_just_read(&self) -> bool {
        self.just_done(JustDone::StateRead)
            && self
                .installer_status_sends()
                .is_some_and(|n| self.snapshot.status_reply_to.is_some_and(|r| r > n))
    }

    /// The command, while it is not sent.
    fn installer_waiting(&self) -> Option<InstallerCommand> {
        let p = self.installer.pending.as_ref()?;
        matches!(p.stage, Stage::Waiting { .. }).then_some(p.command)
    }

    fn installer_status_sends(&self) -> Option<u64> {
        match &self.installer.pending.as_ref()?.stage {
            Stage::Waiting { status_sends, .. } => Some(*status_sends),
            _ => None,
        }
    }

    /// The send deadline of a waiting command, and the end of its grant.
    fn installer_bounds(&self) -> Option<(u64, u64)> {
        match &self.installer.pending.as_ref()?.stage {
            Stage::Waiting {
                grant, send_by_ms, ..
            } => Some((*send_by_ms, grant.expires_ms())),
            _ => None,
        }
    }

    /// Ends the command if it still waits: a frame sent is judged on the value read back only.
    fn installer_never_sent(&mut self, reason: InstallerNotSent) {
        if self.installer_waiting().is_some() {
            self.installer_end(InstallerOutcome::NotSent(reason));
        }
    }

    fn installer_end(&mut self, outcome: InstallerOutcome) {
        if self.installer.pending.take().is_some() {
            self.installer.outcome = Some(outcome);
        }
    }
}
