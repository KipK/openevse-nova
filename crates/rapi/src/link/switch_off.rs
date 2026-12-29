//! The optional switch-off (`$FD`) before the `$FE` of a wake (change
//! `m3-disable-while-paused`, design D4 to D6).
//!
//! `$FD` opens a closed relay under load, so it leaves only as the frame right after a `$GS`
//! that shows the controller asleep with its relay open. Who owns a 0xFF is a level: the last
//! `$FD` decides, through link cuts and controller reboots (a restarting controller can run one
//! that it had buffered).
use super::ops::{Op, Poll};
use super::reconcile::Action;
use super::snapshot::VFLAG_EV_CONNECTED;
use super::{
    after, JustDone, Link, Start, SwitchOff, TargetKind, JUST_DONE_MS, STATE_DISABLED,
    STATE_READ_RETRY_MS, STATE_SLEEPING, VFLAG_BOOT_LOCK, VFLAG_RELAY_CLOSED,
};

/// Greatest age, from its `$GS`, of the reading behind a `$FD`. The age of the answer alone is not
/// enough: the UART keeps it during a stalled turn. A controller that wakes right after the reading
/// closes its relay 250 ms later at the earliest (F3), and a round trip takes 35 ms, 71 ms with a
/// flash write (`m0-foundations`, L3).
const READING_MAX_AGE_MS: u64 = 100;
/// `$GS` answers after which a wake goes on without its switch-off: a link whose turns always come
/// too late would otherwise keep the controller asleep.
const MAX_READS: u8 = 2;

#[derive(Debug, Default)]
pub(super) struct SwitchState {
    /// The last `$FD` was Nova's, or the first state after Nova's start was adopted (D6).
    ours: bool,
    /// The latest state reading is a `$GS` that allows a `$FD`.
    allowed: bool,
    /// `$GS` answered for the resume decision in force.
    pub(super) reads: u8,
    /// The resume decision in force has sent its `$FD`, or goes on without one.
    pub(super) checked: bool,
    /// The `$FE` of the resume decision in force left the controller disabled, and `$FS` followed:
    /// no other `$FE`.
    pub(super) stopped: bool,
    /// No `$FE` before. It runs from the `$FD`, answered or not, whatever the target does.
    pub(super) until_ms: u64,
}

impl Link {
    /// Whether a 0xFF that is the first state read after Nova's start is taken as Nova's (D6).
    /// Without effect later: a `$FD` typed on the console is not Nova's.
    pub fn recover_disabled_on_start(&mut self, enabled: bool) {
        if self.snapshot.state.is_none() {
            self.switch_off.ours = enabled;
        }
    }

    /// The controller sleeps, or Nova disabled it.
    pub(super) fn asleep(&self) -> bool {
        self.observed_state() == Some(STATE_SLEEPING) || self.snapshot.own_disabled
    }

    /// The controller is off, or sleeps again, and no `$FE` may leave before the time of the
    /// switch-off has passed, whatever the target did meanwhile.
    pub fn switch_off_runs(&self, now_ms: u64) -> bool {
        self.asleep() && now_ms < self.switch_off.until_ms
    }

    pub(super) fn disable_sent(&mut self, duration: SwitchOff) {
        self.switch_off.ours = true;
        self.switch_off.checked = true;
        self.switch_off.until_ms = after(self.now_ms, duration.ms());
        self.snapshot.switching_off = true;
        // The answer and its `$AT` can both be lost: only a reading tells whether it was run.
        self.status_now = true;
    }

    /// The frame just returned by [`Link::poll_transmit`] is Nova's `$FD`: the runtime calls
    /// [`Link::confirm_switch_off`] right before it writes it.
    pub fn switch_off_pending(&self) -> bool {
        self.in_flight
            .is_some_and(|f| matches!(f.op, Op::Disable(_)))
    }

    /// Whether the `$FD` just returned may still be written at `now_ms`: the runtime can stall
    /// after it took the frame. `false`: it must not be; its sequence id is unused, and another
    /// `$GS` comes first.
    pub fn confirm_switch_off(&mut self, now_ms: u64) -> bool {
        let Some(f) = self.in_flight else {
            return false;
        };
        let Op::Disable(duration) = f.op else {
            return false;
        };
        self.advance_clock(now_ms);
        if self.reading_recent() {
            self.switch_off.until_ms = after(self.now_ms, duration.ms());
            return true;
        }
        self.in_flight = None;
        self.next_seq = f.seq;
        // Asked for the outcome of a `$FD` that does not leave: the next `$GS` is spaced and counted.
        self.status_now = false;
        // `ours` can stay: the reading showed 0xFE, so no earlier `$FD` is left to run.
        self.snapshot.switching_off = false;
        self.switch_off.checked = false;
        self.switch_off.until_ms = 0;
        false
    }

    /// A console `$FD` makes 0xFF foreign. Returns what [`Link::console_disable_cancelled`] needs
    /// if the frame is not written after all.
    pub(super) fn console_disable_sent(&mut self) -> (bool, bool) {
        let previous = (self.switch_off.ours, self.snapshot.switching_off);
        self.switch_off.ours = false;
        self.snapshot.own_disabled = false;
        self.snapshot.switching_off = false;
        previous
    }

    pub(super) fn console_disable_cancelled(&mut self, (ours, switching_off): (bool, bool)) {
        self.switch_off.ours = ours;
        self.snapshot.own_disabled = ours && self.observed_state() == Some(STATE_DISABLED);
        self.snapshot.switching_off = switching_off;
    }

    /// Any state reading, before it is stored in the snapshot.
    pub(super) fn switch_state_read(&mut self, state: u8) {
        if self.snapshot.state.is_none() && state != STATE_DISABLED {
            self.switch_off.ours = false;
        }
        self.switch_off.allowed = false;
        self.snapshot.own_disabled = state == STATE_DISABLED && self.switch_off.ours;
        // An `$AT fe` may have left the controller before it ran the `$FD`.
        if !matches!(state, STATE_SLEEPING | STATE_DISABLED) {
            self.snapshot.switching_off = false;
        }
    }

    /// The same reading, if it is the answer to a `$GS`.
    pub(super) fn switch_status_read(&mut self, state: u8, vflags: u16) {
        if self.snapshot.switching_off && state == STATE_SLEEPING {
            // Asked after the `$FD`: it was refused or lost.
            self.snapshot.switching_off = false;
            self.switch_off.until_ms = 0;
        }
        self.switch_off.allowed = state == STATE_SLEEPING
            && vflags & (VFLAG_BOOT_LOCK | VFLAG_EV_CONNECTED | VFLAG_RELAY_CLOSED)
                == VFLAG_EV_CONNECTED;
        let wanted = matches!(
            self.current_target(),
            Some(TargetKind::Run {
                start: Start::WakeAfter(_),
                ..
            })
        );
        if wanted {
            self.switch_off.reads = self.switch_off.reads.saturating_add(1);
            self.switch_off.checked |= !self.switch_off.allowed;
        }
    }

    /// The step before a `$FE` that is due: `$FD` right after a `$GS` that allows it, else that
    /// `$GS`. `None`: no switch-off, or no longer.
    pub(super) fn before_enable(&self, start: Start) -> Option<Action> {
        let Start::WakeAfter(duration) = start else {
            return None;
        };
        if self.switch_off.checked || self.snapshot.own_disabled {
            return None;
        }
        let action = |op, ready_at_ms| {
            Some(Action {
                op,
                decrease: false,
                ready_at_ms,
            })
        };
        let recent = self.reading_recent();
        if recent && self.switch_off.allowed && self.just_done(JustDone::StateRead) {
            return action(Op::Disable(duration), 0);
        }
        if self.switch_off.reads >= MAX_READS {
            return None;
        }
        // Late once, the next turns may be late too: not back to back.
        let spaced_ms = match self.snapshot.status_sent_at_ms {
            Some(sent_ms) if self.switch_off.reads > 0 && !recent => {
                after(sent_ms, STATE_READ_RETRY_MS)
            }
            _ => 0,
        };
        action(
            Op::Poll(Poll::Status),
            spaced_ms.max(self.state_read_retry_at_ms),
        )
    }

    /// The last `$GS` was sent and answered recently enough for a `$FD` to leave now.
    fn reading_recent(&self) -> bool {
        let within = |at_ms: Option<u64>, max_ms: u64| {
            at_ms.is_some_and(|at_ms| self.now_ms <= after(at_ms, max_ms))
        };
        let answered_ms = self.snapshot.state.map(|s| s.observed_at_ms);
        within(answered_ms, JUST_DONE_MS)
            && within(self.snapshot.status_sent_at_ms, READING_MAX_AGE_MS)
    }
}
