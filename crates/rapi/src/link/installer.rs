//! The installer command (changes `m3-cable-current-detection`, D2, D3, D7, and
//! `m3-controller-installer-tools`, D2, D9, D12, D13): one frame, sent once, on a state read for it,
//! and judged on what is read back.
//!
//! Ownership: the link holds at most one command, from [`Link::submit_installer`] until it ends, and
//! the grant with it. A command ends with exactly one [`InstallerOutcome`]: returned by
//! `submit_installer` when it ends there, else left for [`Link::take_installer_outcome`].
//!
//! Before the frame: the command waits behind every control, heartbeat, boot-lock and `$FF` frame. If
//! the last reading shows the value asked for, it asks for a new one, and ends there if it still
//! does. Then it asks for a `$GS`, and leaves as the frame right after the answer, or never: any
//! other frame in between, or a stalled turn, asks for a new `$GS`. That answer and every `$AT` after
//! it must allow it ([`Link::installer_check`]), and the check runs once more as the frame is taken.
//! It is given up at its send deadline, at the end of its grant, when a reading of its own fails, on
//! a controller reboot and when the link is lost.
//!
//! After a write, whatever its end: no second write, a resync at once, and the value then read
//! decides. A write that changes the current is followed by Nova's own current first
//! ([`Link::installer_put_back`]). A value that no resync reads takes one more reading. A reboot or
//! another resync meanwhile changes nothing to that; a lost link ends it as unknown. The slot stays
//! taken until then. A Nova restart forgets the command: the next sync reads the value.
//!
//! After `$FR`: no resync and no failed attempt, since it has no reply. The link goes on, up or down,
//! and the command ends with the next start of the controller or [`INSTALLER_RESTART_WAIT_MS`] later.
use super::console::seconds_until;
use super::ops::{Op, Poll};
use super::reconcile::is_fault_state;
use super::snapshot::{vehicle_presence, VFLAG_EV_CONNECTED};
use super::variant::{self, SafetyCheck};
use super::{
    after, JustDone, Link, Phase, TargetKind, HEARTBEAT_FALLBACK_A, JUST_DONE_MS, STATE_BOOT,
    STATE_CHARGING, STATE_DISABLED, STATE_SLEEPING, STATE_VENT_REQUIRED, VFLAG_BOOT_LOCK,
    VFLAG_DELAY_TIMER, VFLAG_HARD_FAULT, VFLAG_RELAY_CLOSED,
};
use crate::frame::{EncodeError, Frame, SeqId};
use crate::installer::{InstallerCommand, InstallerGrant, HARDWARE_MAX_UNSET_A, MIN_CURRENT_A};

/// An installer command leaves within this time of its request, or never.
pub const INSTALLER_SEND_WINDOW_MS: u64 = 3000;
/// The restart is done when the controller starts within this time of its frame. It takes 12.4 s with
/// every check off (D13, F32).
pub const INSTALLER_RESTART_WAIT_MS: u64 = 20_000;
/// Minimum time between two restarts sent this way. Those of the console do not count.
pub const INSTALLER_RESTART_SPACING_MS: u64 = 60_000;

/// `ECVF_GFI_TRIPPED`: the ground-fault circuit tripped at least once since the start.
const VFLAG_GFI_TRIPPED: u16 = 0x0080;
/// State and `$AB` postcode: stuck relay.
const STATE_STUCK_RELAY: u8 = 0x08;

/// How an installer command ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerOutcome {
    /// A reading sent for the command shows the value asked for: nothing was written.
    AlreadySet,
    /// Written, and the value read back is the one asked for. For a restart: the controller started,
    /// perhaps with a fault.
    Applied,
    /// The controller answered the write with its sequence id, and the value read back is not the
    /// one asked for.
    Refused,
    /// Written, perhaps: no answer that shows that the controller read it, and the value read back
    /// is not the one asked for, or could not be read. For a restart: no start was seen in time.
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
    /// It cannot be encoded: a value that the controller cannot store.
    Invalid,
    /// This controller cannot take it, or not any more (the hardware maximum).
    NotOffered,
    /// The link is not synced.
    LinkNotReady,
    /// A maximum current outside these bounds.
    OutOfRange {
        min_a: u8,
        max_a: u8,
    },
    /// A maximum current needs the installer maximum of Nova.
    LimitsNotSet,
    VehicleConnected,
    /// The state read for it does not tell, was not read, or the controller rebooted before; or the
    /// heartbeat that the command needs is not verified.
    StateUnknown,
    /// A restart during a charge.
    ChargeInProgress,
    /// A restart that would hide a relay that may be stuck.
    StuckRelay,
    /// A restart less than [`INSTALLER_RESTART_SPACING_MS`] after the last one.
    TooSoon {
        retry_after_s: u32,
    },
}

#[derive(Debug)]
enum Stage {
    Waiting {
        grant: InstallerGrant,
        send_by_ms: u64,
        /// [`Link::status_sends`] at the submission: only a `$GS` sent after it counts.
        status_sends: u64,
        /// [`InstallerCommand::reading`] was sent for this command: an answer before that is to
        /// an earlier one.
        asked: bool,
        /// And answered.
        read: bool,
    },
    /// The frame is the one in flight.
    Sent {
        /// The last current read before it.
        capacity_a: Option<u8>,
    },
    /// The write ended; the next completed sync shows the value.
    ReadBack {
        /// The controller answered it with its sequence id.
        answered: bool,
    },
    /// Synced since; the reading of the value, still to come, decides.
    LastReading { answered: bool },
    /// `$FR` was sent.
    Restarting {
        sent_at_ms: u64,
        /// [`Link::status_sends`] then: only a `$GS` sent after it tells the state.
        status_sends: u64,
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
    /// The current goes back before any other frame, at this much at most: the last one read before
    /// the write. Ended by an answer that gives the current in force, a controller reboot (whose own
    /// re-send takes over) or the end of the link.
    put_back_max_a: Option<u8>,
    last_restart_ms: Option<u64>,
    /// A stuck relay was reported, and since then neither a start with another result nor a state A
    /// or B. Not a fact of one controller boot: a restart that was only inferred does not tell.
    relay_stuck_seen: bool,
    /// An `$AB` was received since Nova started.
    boot_heard: bool,
}

#[cfg(test)]
impl InstallerState {
    pub(super) fn pending_none(&self) -> bool {
        self.pending.is_none()
    }

    /// As if the start of the controller had been heard, or not.
    pub(super) fn boot_heard_for_test(&mut self, heard: bool) {
        self.boot_heard = heard;
    }
}

impl Link {
    /// Accept an installer command, or end it at once. After `Ok` the outcome comes from
    /// [`Link::take_installer_outcome`]. `send_by_ms`: [`INSTALLER_SEND_WINDOW_MS`] after the
    /// request; a later time counts as that long from now. The limits of
    /// [`Link::set_console_limits`] say whether the charger is held, and Nova's installer maximum.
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
        } else if !command.is_valid() {
            Some(Invalid)
        } else if self.phase != Phase::Synced {
            Some(LinkNotReady)
        } else if self.now_ms >= grant.expires_ms() {
            Some(GrantExpired)
        } else if self.now_ms >= send_by_ms {
            Some(Expired)
        } else {
            self.installer_conditions(command).err()
        };
        if let Some(reason) = refused {
            return Err(InstallerOutcome::NotSent(reason));
        }
        self.installer.pending = Some(Pending {
            command,
            stage: Stage::Waiting {
                grant,
                send_by_ms,
                status_sends: self.status_sends,
                asked: false,
                read: false,
            },
        });
        Ok(())
    }

    /// The outcome of the last accepted installer command, once.
    pub fn take_installer_outcome(&mut self) -> Option<InstallerOutcome> {
        self.installer.outcome.take()
    }

    /// An installer restart was sent, and neither the start of the controller nor the end of the
    /// wait was seen. A controller that wakes meanwhile starts: nobody pressed its button.
    pub fn controller_restarting(&self) -> bool {
        self.installer
            .pending
            .as_ref()
            .is_some_and(|p| matches!(p.stage, Stage::Restarting { .. }))
    }

    /// The bounds in A of the maximum that `command` sets, whatever the value it asks for, or why it
    /// cannot be set now. For the hardware maximum, this is also whether a page offers it.
    pub fn installer_maximum_bounds(
        &self,
        command: InstallerCommand,
    ) -> Result<(u8, u8), InstallerNotSent> {
        use InstallerNotSent::*;
        if !command.offered_by(&self.snapshot) {
            return Err(NotOffered);
        }
        let (installer_max_a, installer_max_up_a) = self.installer_max_a();
        if installer_max_a < MIN_CURRENT_A {
            return Err(LimitsNotSet);
        }
        match command {
            InstallerCommand::SetCurrentPersistent(_) => {
                let range = self.snapshot.current_range.ok_or(StateUnknown)?.value;
                Ok((MIN_CURRENT_A, installer_max_a.min(range.hw_max_a)))
            }
            // Set too low, it could never be put right (D11).
            InstallerCommand::SetHardwareMax(_) if installer_max_up_a < HARDWARE_MAX_UNSET_A => {
                Ok((installer_max_up_a, HARDWARE_MAX_UNSET_A - 1))
            }
            _ => Err(NotOffered),
        }
    }

    // ---- crate-internal hooks ---------------------------------------------------------

    /// The controller was told to restart, and no `$GS` sent since was answered. It keeps the frames
    /// that it receives while it starts: a `$FS` sent then would run after a start that failed, and
    /// write 0xFE over its fault (D13). `$FE` does nothing to a fault.
    pub(super) fn state_unread_since_restart(&self) -> bool {
        self.installer.pending.as_ref().is_some_and(|p| {
            matches!(p.stage, Stage::Restarting { status_sends, .. }
                if self.snapshot.status_reply_to.is_none_or(|n| n <= status_sends))
        })
    }

    /// The slot after the feature requests: the command once its reading is there, else the reading
    /// that it needs next.
    pub(super) fn installer_pick(&self) -> Option<Op> {
        let p = self.installer.pending.as_ref()?;
        match p.stage {
            Stage::Waiting { .. } if self.installer_needs_reading(p) => {}
            Stage::Waiting { .. } if self.installer_just_read() => {
                // Refused as it is taken if it may not leave any more.
                return Some(Op::Installer);
            }
            Stage::Waiting { .. } => {
                return (self.now_ms >= self.state_read_retry_at_ms)
                    .then_some(Op::Poll(Poll::Status));
            }
            Stage::LastReading { .. } => {}
            Stage::Sent { .. } | Stage::ReadBack { .. } | Stage::Restarting { .. } => return None,
        }
        Some(Op::InstallerRead(p.command.reading()))
    }

    /// `schedule` picked [`Op::Installer`]: the check once more, at the moment of sending.
    /// `Some(frame)` to send; `None` when the command ended without a frame.
    pub(super) fn installer_take(&mut self, seq: SeqId) -> Option<Frame> {
        let command = self.installer.pending.as_ref()?.command;
        if let Err(reason) = self.installer_check(command) {
            self.installer_end(InstallerOutcome::NotSent(reason));
            return None;
        }
        let stage = self.installer.pending.take()?.stage;
        let Stage::Waiting { grant, .. } = stage else {
            debug_assert!(false, "installer command picked twice");
            self.installer.pending = Some(Pending { command, stage });
            return None;
        };
        let encoded = command.encode(seq, grant, self.now_ms);
        let stage = if command == InstallerCommand::RestartController {
            Stage::Restarting {
                sent_at_ms: self.now_ms,
                status_sends: self.status_sends,
            }
        } else {
            Stage::Sent {
                capacity_a: self.boot.capacity_a,
            }
        };
        self.installer.pending = Some(Pending { command, stage });
        match encoded {
            Ok(frame) => {
                if command == InstallerCommand::RestartController {
                    self.installer.last_restart_ms = Some(self.now_ms);
                }
                Some(frame)
            }
            // Neither can be: its timers ran on this turn, and it was encoded at the submission.
            Err(e) => {
                self.installer_end(InstallerOutcome::NotSent(match e {
                    EncodeError::GrantExpired => InstallerNotSent::GrantExpired,
                    _ => InstallerNotSent::Invalid,
                }));
                None
            }
        }
    }

    /// An answered `$GS` that shows no reboot, once observed.
    pub(super) fn installer_reading(&mut self) {
        let judged = self.installer.pending.as_ref().filter(|p| {
            matches!(p.stage, Stage::Waiting { .. })
                && !self.installer_needs_reading(p)
                && self.installer_just_read()
        });
        let Some(command) = judged.map(|p| p.command) else {
            return;
        };
        if let Err(reason) = self.installer_check(command) {
            self.installer_end(InstallerOutcome::NotSent(reason));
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

    /// A state of any reading, before it is judged.
    pub(super) fn installer_note_state(&mut self, state: u8) {
        match state {
            STATE_STUCK_RELAY => self.installer.relay_stuck_seen = true,
            // Its main loop, which a stuck relay never reaches.
            0x01 | 0x02 => self.installer.relay_stuck_seen = false,
            _ => {}
        }
    }

    /// `$AB`.
    pub(super) fn installer_boot_heard(&mut self, postcode: u8) {
        self.installer.boot_heard = true;
        self.installer.relay_stuck_seen = postcode == STATE_STUCK_RELAY;
    }

    /// A polled `$GS` got no usable answer.
    pub(super) fn installer_reading_failed(&mut self) {
        // One sent before the submission was not for the command.
        let sends = self.status_sends;
        if self.installer_status_sends().is_some_and(|n| sends > n) {
            self.installer_never_sent(InstallerNotSent::StateUnknown);
        }
    }

    /// [`Op::InstallerRead`] was sent.
    pub(super) fn installer_read_sent(&mut self) {
        let stage = self.installer.pending.as_mut().map(|p| &mut p.stage);
        if let Some(Stage::Waiting { asked, .. }) = stage {
            *asked = true;
        }
    }

    /// [`Op::InstallerRead`] ended, its answer observed, or not (`answered`).
    pub(super) fn installer_read_ended(&mut self, answered: bool) {
        let Some(p) = self.installer.pending.as_mut() else {
            return;
        };
        let shown = p.command.shown_by(&self.snapshot);
        let outcome = match &mut p.stage {
            Stage::Waiting { asked: true, .. } if !answered => {
                InstallerOutcome::NotSent(InstallerNotSent::StateUnknown)
            }
            Stage::Waiting { asked: true, .. } if shown == Some(true) => {
                InstallerOutcome::AlreadySet
            }
            Stage::Waiting {
                asked: true, read, ..
            } => {
                *read = true;
                return;
            }
            Stage::LastReading { .. } if !answered => InstallerOutcome::Unknown,
            Stage::LastReading { answered } => judged(shown, *answered),
            _ => return,
        };
        self.installer_end(outcome);
    }

    /// The frame was answered with its sequence id (`answered`), refused without it, or timed out.
    pub(super) fn installer_write_ended(&mut self, answered: bool) {
        let Some(Pending { command, stage }) = self.installer.pending.as_mut() else {
            return;
        };
        let Stage::Sent { capacity_a } = *stage else {
            // `$FR` has no reply: its end is the start of the controller.
            return;
        };
        *stage = Stage::ReadBack { answered };
        if command.changes_current() {
            // It may have lowered it because of heat.
            let read_a = capacity_a.unwrap_or(HEARTBEAT_FALLBACK_A);
            // From 9.4.3 on `$SC <n> V` may go above the maximum just lowered.
            self.installer.put_back_max_a = Some(match command {
                InstallerCommand::SetCurrentPersistent(maximum_a) => read_a.min(*maximum_a),
                _ => read_a,
            });
        }
        self.resync_after_installer();
    }

    /// What goes before any other frame: the controller applies the maximum that was just written,
    /// and a vehicle plugged in would draw it until the end of the resync (D2). The current of the
    /// target, or the permitted one during a pause, never above the last one read nor the maximum
    /// just written. Never `$FS`.
    pub(super) fn installer_put_back(&self) -> Option<Op> {
        let max_a = self.installer.put_back_max_a?;
        // The one in force at the write: the resync has started, and takes no new target.
        let target = self
            .target
            .filter(|t| t.generation == self.generation && self.target_fresh());
        let wanted_a = match target.map(|t| t.kind) {
            Some(TargetKind::Run { current_a, .. }) => current_a,
            Some(TargetKind::Pause | TargetKind::PauseUnlock)
                if self.effective_cap_a().is_some() =>
            {
                max_a
            }
            _ => HEARTBEAT_FALLBACK_A,
        };
        let current_a = self.within_permitted(wanted_a.min(max_a));
        Some(Op::PutBack(current_a.max(HEARTBEAT_FALLBACK_A)))
    }

    /// An answer to [`Op::PutBack`] gave the current in force.
    pub(super) fn installer_put_back_done(&mut self) {
        self.installer.put_back_max_a = None;
    }

    /// [`Op::PutBack`] got no usable answer: again, at the least current.
    pub(super) fn installer_put_back_failed(&mut self) {
        self.installer.put_back_max_a = Some(HEARTBEAT_FALLBACK_A);
    }

    /// The controller rebooted. A write in flight may have been run before.
    pub(super) fn installer_rebooted(&mut self) {
        self.installer.put_back_max_a = None;
        self.installer_never_sent(InstallerNotSent::StateUnknown);
        let restart_ends_ms = self.restart_ends_ms();
        match self.installer.pending.as_mut().map(|p| &mut p.stage) {
            Some(stage @ Stage::Sent { .. }) => *stage = Stage::ReadBack { answered: false },
            Some(Stage::Restarting { .. }) => {
                let in_time = restart_ends_ms.is_some_and(|end| self.now_ms <= end);
                self.installer_end(if in_time {
                    InstallerOutcome::Applied
                } else {
                    InstallerOutcome::Unknown
                });
            }
            _ => {}
        }
    }

    /// The link went down, or found the controller unsupported.
    pub(super) fn installer_link_lost(&mut self) {
        self.installer.put_back_max_a = None;
        self.installer_never_sent(InstallerNotSent::StateUnknown);
        // A controller that restarts does not answer for longer than the link waits.
        if !self.controller_restarting() {
            self.installer_end(InstallerOutcome::Unknown);
        }
    }

    /// Synced: the snapshot was read again after the write.
    pub(super) fn installer_read_back(&mut self) {
        let Some(Pending { command, stage }) = self.installer.pending.as_mut() else {
            return;
        };
        let Stage::ReadBack { answered } = *stage else {
            return;
        };
        if command.judged_after_the_resync() {
            *stage = Stage::LastReading { answered };
            return;
        }
        let shown = command.shown_by(&self.snapshot);
        self.installer_end(judged(shown, answered));
    }

    pub(super) fn installer_timers(&mut self) {
        if let Some((send_by_ms, expires_ms)) = self.installer_bounds() {
            if self.now_ms >= expires_ms {
                self.installer_never_sent(InstallerNotSent::GrantExpired);
            } else if self.now_ms >= send_by_ms {
                self.installer_never_sent(InstallerNotSent::Expired);
            }
        }
        if self.restart_ends_ms().is_some_and(|end| self.now_ms >= end) {
            self.installer_end(InstallerOutcome::Unknown);
        }
    }

    /// When a waiting command must be given up.
    pub(super) fn installer_deadline(&self) -> Option<u64> {
        self.installer_bounds()
            .map(|(send_by_ms, expires_ms)| send_by_ms.min(expires_ms))
            .or(self.restart_ends_ms())
    }

    // ---- private ----------------------------------------------------------------------

    /// What a command needs besides the state read for it. Asked at the submission, and again as the
    /// frame is taken: the holds, the limits and the heartbeat may have changed since.
    fn installer_conditions(&self, command: InstallerCommand) -> Result<(), InstallerNotSent> {
        use InstallerNotSent::*;
        if self.installer_held() {
            return Err(Busy);
        }
        if !command.offered_by(&self.snapshot) {
            return Err(NotOffered);
        }
        // The one bound of a current that Nova could not put back (D2).
        if command.changes_current() && !self.boot.heartbeat_available {
            return Err(StateUnknown);
        }
        match command {
            InstallerCommand::SetCurrentPersistent(a) | InstallerCommand::SetHardwareMax(a) => {
                let (min_a, max_a) = self.installer_maximum_bounds(command)?;
                let inside = (min_a..=max_a).contains(&a);
                inside.then_some(()).ok_or(OutOfRange { min_a, max_a })
            }
            InstallerCommand::RestartController => {
                let last_ms = self.installer.last_restart_ms;
                let end_ms = last_ms.map(|t| after(t, INSTALLER_RESTART_SPACING_MS));
                match end_ms.filter(|end| self.now_ms < *end) {
                    Some(end) => Err(TooSoon {
                        retry_after_s: seconds_until(self.now_ms, end),
                    }),
                    None => Ok(()),
                }
            }
            _ => Ok(()),
        }
    }

    /// Whether `command` may leave now. A fault that its own setting causes is judged first (D9): the
    /// pilot is then not read, so only the flag 0x0100, which must be clear, is asked. Everywhere
    /// else, [`vehicle_presence`] and the boot lock released: before that the controller does not
    /// read the pilot either.
    fn installer_check(&self, command: InstallerCommand) -> Result<(), InstallerNotSent> {
        use InstallerNotSent::*;
        self.installer_conditions(command)?;
        let fresh = |at_ms| self.now_ms <= after(at_ms, JUST_DONE_MS);
        let (Some(state), Some(vflags)) = (
            self.snapshot.state.filter(|s| fresh(s.observed_at_ms)),
            self.snapshot.vflags.filter(|v| fresh(v.observed_at_ms)),
        ) else {
            return Err(StateUnknown);
        };
        if self.boot.boot_reported {
            return Err(StateUnknown);
        }
        let (state, vflags) = (state.value, vflags.value);
        if command == InstallerCommand::RestartController {
            return self.restart_check(state, vflags);
        }
        let refused = match command {
            // It would hide a relay that may be closed (D9).
            InstallerCommand::SetSafetyCheck(SafetyCheck::StuckRelay, false) => {
                let seen = self.installer.relay_stuck_seen || vflags & VFLAG_HARD_FAULT != 0;
                seen && state != STATE_STUCK_RELAY
            }
            // The timer may wake the controller, at a maximum that nothing bounds (D3, D8).
            InstallerCommand::SetSafetyCheck(SafetyCheck::BootLock, false)
            | InstallerCommand::SetServiceLevel(_) => vflags & VFLAG_DELAY_TIMER != 0,
            _ => false,
        };
        if refused {
            return Err(StateUnknown);
        }
        let boot_locked = vflags & VFLAG_BOOT_LOCK != 0;
        let flagged = vflags & VFLAG_EV_CONNECTED != 0;
        if !flagged && command.ends_own_fault(state, boot_locked) {
            return Ok(());
        }
        // The level brings a current that nothing bounds: only where no charge can start (D3).
        let awake = state != STATE_SLEEPING;
        if boot_locked || (awake && matches!(command, InstallerCommand::SetServiceLevel(_))) {
            return Err(StateUnknown);
        }
        match vehicle_presence(&self.snapshot, self.health(), self.now_ms, JUST_DONE_MS) {
            Some(false) => Ok(()),
            Some(true) => Err(VehicleConnected),
            None => Err(StateUnknown),
        }
    }

    /// The table of D13; the first line that fits decides. The settings are those of the `$GE` sent
    /// for the restart.
    fn restart_check(&self, state: u8, vflags: u16) -> Result<(), InstallerNotSent> {
        use InstallerNotSent::*;
        let flags = self.snapshot.settings.ok_or(StateUnknown)?.value.flags;
        let relay_check = SafetyCheck::StuckRelay.feature();
        let relay_checked =
            variant::feature_enabled(self.snapshot.family(), flags, relay_check) == Some(true);
        let vehicle = vflags & VFLAG_EV_CONNECTED != 0;
        let faulted = vflags & (VFLAG_HARD_FAULT | VFLAG_GFI_TRIPPED) != 0;
        if state == STATE_CHARGING || vflags & VFLAG_RELAY_CLOSED != 0 {
            return Err(ChargeInProgress);
        }
        // Only unplugging ends its request, or a fault that a restart would clear from afar.
        if state == STATE_VENT_REQUIRED || (vehicle && (is_fault_state(state) || faulted)) {
            return Err(VehicleConnected);
        }
        if state == STATE_STUCK_RELAY || self.installer.relay_stuck_seen {
            // With its check on, the controller reports it again after the restart.
            return match (vehicle, relay_checked) {
                (true, _) => Err(VehicleConnected),
                (false, true) => Ok(()),
                (false, false) => Err(StuckRelay),
            };
        }
        match state {
            // `$FS`, `$FE` and `$FD` write these over a stuck relay.
            STATE_BOOT | STATE_SLEEPING | STATE_DISABLED => {
                let started_well = self.installer.boot_heard && vflags & VFLAG_HARD_FAULT == 0;
                (relay_checked || started_well)
                    .then_some(())
                    .ok_or(StuckRelay)
            }
            0x01 | 0x02 => Ok(()),
            // Reserved by the controller: Nova does not know them.
            0x0C | 0x0D => Err(StateUnknown),
            _ if is_fault_state(state) => Ok(()),
            _ => Err(StateUnknown),
        }
    }

    /// The command waits for a reading of its own: the setting that a restart is judged on, or the
    /// value that the last reading already shows (D12).
    fn installer_needs_reading(&self, p: &Pending) -> bool {
        match p.stage {
            Stage::Waiting { read, .. } if p.command == InstallerCommand::RestartController => {
                !read
            }
            _ => p.command.shown_by(&self.snapshot) == Some(true),
        }
    }

    /// The last exchange is a `$GS` sent after the submission, just answered.
    fn installer_just_read(&self) -> bool {
        self.just_done(JustDone::StateRead)
            && self
                .installer_status_sends()
                .is_some_and(|n| self.snapshot.status_reply_to.is_some_and(|r| r > n))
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

    fn restart_ends_ms(&self) -> Option<u64> {
        match self.installer.pending.as_ref()?.stage {
            Stage::Restarting { sent_at_ms, .. } => {
                Some(after(sent_at_ms, INSTALLER_RESTART_WAIT_MS))
            }
            _ => None,
        }
    }

    /// Ends the command if it still waits: a frame sent is judged on the value read back only.
    fn installer_never_sent(&mut self, reason: InstallerNotSent) {
        if self.installer_bounds().is_some() {
            self.installer_end(InstallerOutcome::NotSent(reason));
        }
    }

    fn installer_end(&mut self, outcome: InstallerOutcome) {
        if self.installer.pending.take().is_some() {
            self.installer.outcome = Some(outcome);
        }
    }
}

/// The end of a write by the value read back; `answered`: with its sequence id.
fn judged(shown: Option<bool>, answered: bool) -> InstallerOutcome {
    match shown {
        Some(true) => InstallerOutcome::Applied,
        Some(false) if answered => InstallerOutcome::Refused,
        _ => InstallerOutcome::Unknown,
    }
}
