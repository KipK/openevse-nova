//! Level-triggered reconciliation of the controller with the target (design D3).
//!
//! Current:
//! - a new target value (or generation) is sent once, at once;
//! - observed capacity **above** the target (`$AT` field 3, `$GC` field 3, `$GE` field 1)
//!   is always corrected, whatever earlier clamp replies said, at most once per
//!   `resend_min_interval_ms` for the same value: the controller raises current on its
//!   own after a temperature throttle, a service-level change or a reboot (D3); with a
//!   stale target the bound is `min(target, 6)`: any capacity above it is lowered with
//!   `$SC min(target, 6) V` (D7);
//! - observed capacity **below** the target is re-sent only after the controller maximum
//!   or the state changed, so a clamp or an over-temperature refusal (`$NK n`) never
//!   becomes a 1 Hz loop.
//!
//! Run state (change `m1-charge-control`, design D3/D4):
//! - `$FS` once per target change, re-sent (rate-limited) when a state observed after the
//!   last `$FS`/`$FE` reply shows the controller active again. Before it, a state reading
//!   older than `status_ms + reply_timeout_ms` is refreshed with `$GS`, since a pause sent
//!   into a fault would clear the fault.
//! - `$FE` only for a run target marked wake ([`Start::wakes`]), right after its current is set
//!   again (`Link::start_action`) and with the boot lock released, while the controller
//!   sleeps or was paused by Nova in this generation, or was running in this generation
//!   and then seen sleeping. One `$FE` per resume decision: after a final answer (`$OK` or
//!   `$NK`) and no active state since, no other `$FE` until the core sets a target not marked
//!   wake (a new decision), across resyncs too. The link never resumes on its own: not at a new generation, not on a
//!   pause → run change, not when the controller goes to sleep by itself (local button,
//!   delay timer, its own limits). Ending a stop is the core's decision (safety finding
//!   F3).
//! - `$FD` only before a wake that asks for it (`Link::before_enable`). Nothing to a controller
//!   that someone else disabled (0xFF), nor while it reports a fault state: `$FS` would move it
//!   out of the fault into sleeping, which is a fault clear by RAPI.
use super::ops::{Op, Poll};
use super::types::{RunOp, RunOutcome};
use super::{
    after, JustDone, Link, RunState, Start, TargetKind, HEARTBEAT_FALLBACK_A, STATE_BOOT,
    STATE_DISABLED, STATE_READ_RETRY_MS, VFLAG_BOOT_LOCK,
};

/// The next control command a target needs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Action {
    pub(crate) op: Op,
    /// D4 class: current decrease or run → pause (priority 3), else priority 5.
    pub(crate) decrease: bool,
    /// Rate limit of corrective re-sends; 0 when not limited.
    pub(crate) ready_at_ms: u64,
}

/// Controller fault range `EVSE_FAULT_STATE_BEGIN..=EVSE_FAULT_STATE_END` (v9
/// `J1772EvseController.h` l.30, l.44), including the reserved 0x0C/0x0D so an unknown state
/// in the range is a fault. The one definition shared with the charger core.
pub fn is_fault_state(state: u8) -> bool {
    matches!(state, 0x04..=0x11)
}

/// States in which the controller is not paused: A, B, C.
pub(crate) fn is_active(state: u8) -> bool {
    matches!(state, 0x01..=0x03)
}

impl Link {
    pub(super) fn reconcile(&self, kind: TargetKind) -> Option<Action> {
        match kind {
            // Both are decreases: the one ready first, `$FS` on a tie (it stops a charge).
            TargetKind::Pause | TargetKind::PauseUnlock => {
                match (self.reconcile_pause(), self.reconcile_pause_cap()) {
                    (Some(sleep), Some(cap))
                        if cap.ready_at_ms.max(self.now_ms)
                            < sleep.ready_at_ms.max(self.now_ms) =>
                    {
                        Some(cap)
                    }
                    (sleep, cap) => sleep.or(cap),
                }
            }
            // A current command pending or rate-limited holds `$FE` back: never resume
            // with the capacity above the target.
            TargetKind::Run { current_a, start } => {
                if let Some(sleep) = self.end_switch_off(start) {
                    return Some(sleep);
                }
                self.reconcile_current(current_a).or_else(|| {
                    let enable = self.reconcile_enable(start)?;
                    // No `$SC` for a `$FE` that still waits for its own rate limit.
                    let waits = self.now_ms < enable.ready_at_ms;
                    Some(if waits {
                        enable
                    } else {
                        self.before_enable(start)
                            .unwrap_or_else(|| self.start_action(enable.op, current_a))
                    })
                })
            }
        }
    }

    /// Under a run target, `$FS` for a controller that Nova disabled and that no `$FE` will wake:
    /// the target is no wake, or its `$FE` was answered and left 0xFF. Not for the comms-loss
    /// value, which is no target of the core.
    fn end_switch_off(&self, start: Start) -> Option<Action> {
        let no_enable = !start.wakes() || self.enable_spent() || self.switch_off.stopped;
        let ends = no_enable
            && self.snapshot.own_disabled
            && self.boot.state_since_run_cmd.is_some()
            && self.current_target().is_some();
        ends.then(|| self.reconcile_pause()).flatten()
    }

    pub(super) fn reconcile_current(&self, target_a: u8) -> Option<Action> {
        let b = &self.boot;
        // A stale target never raises the current (D7): every `$SC` it causes carries the
        // comms-loss value, so a correction that goes out after the controller's heartbeat
        // fallback cannot undo it (`SetCurrentCapacity` ignores the fallback flag).
        let send_a = if self.target_fresh() {
            target_a
        } else {
            target_a.min(HEARTBEAT_FALLBACK_A)
        };
        let set = |decrease, ready_at_ms| {
            Some(Action {
                op: Op::SetCurrent(send_a),
                decrease,
                ready_at_ms,
            })
        };
        // While stale, a capped `$SC` counts as applied, so a refused one is re-sent under
        // the rate limit below; once fresh again, the target value is sent at once.
        let applied = b.current_applied_for;
        // Every comparison is against `send_a`, the most the link may send now: with a
        // stale target a capacity between 6 A and the target (an unseen controller reboot
        // to its EEPROM value, a raise just before the core stalled) is lowered at once
        // instead of waiting up to one heartbeat interval for the controller's fallback.
        if applied != Some(target_a) && applied != Some(send_a) {
            // A value the controller refused without printing its current is re-sent under
            // the rate limit, so a controller that keeps refusing it gets no loop.
            let ready = match (b.current_refused_a, self.last_current_cmd) {
                (Some(refused_a), Some((a, sent_ms))) if refused_a == send_a && a == send_a => {
                    after(sent_ms, self.resend_interval_ms())
                }
                _ => 0,
            };
            // An unknown capacity counts as a decrease (safety first).
            return set(b.capacity_a.is_none_or(|c| send_a < c), ready);
        }
        let capacity = b.capacity_a?;
        if capacity > send_a {
            return set(true, self.current_resend_ready_at(send_a));
        }
        if capacity < send_a && b.recheck_below {
            return set(false, 0);
        }
        None
    }

    /// Under a pause the controller keeps its current, and a wake by itself (button, delay
    /// timer) or a console `$FE` closes the relay at it: a cap lowered during the pause is
    /// applied as a decrease, `$SC max(cap, 6) V` while the capacity is above it or unknown.
    /// It never raises a known capacity; an unknown one is set to the cap (round 5
    /// decision; design D3). A stale target caps it at the
    /// comms-loss value, as a run target's (D7).
    pub(super) fn reconcile_pause_cap(&self) -> Option<Action> {
        let cap_a = self.effective_cap_a()?.max(HEARTBEAT_FALLBACK_A);
        let send_a = if self.target_fresh() {
            cap_a
        } else {
            cap_a.min(HEARTBEAT_FALLBACK_A)
        };
        if self.boot.capacity_a.is_some_and(|c| c <= send_a) {
            return None;
        }
        Some(Action {
            op: Op::SetCurrent(send_a),
            decrease: true,
            ready_at_ms: self.current_resend_ready_at(send_a),
        })
    }

    /// `start` (`$SB` or `$FE`) as the frame right after a `$SC` applied, otherwise that `$SC`
    /// first: the controller may have reset unseen, to its stored maximum (spec "The current is set
    /// again right before a start", change `m2-session-limits`, design D4c). Rate-limited: a runtime
    /// whose turns always come later than [`JUST_DONE_MS`](super::JUST_DONE_MS) would send nothing
    /// else.
    pub(super) fn start_action(&self, start: Op, current_a: u8) -> Action {
        let action = |op, ready_at_ms| Action {
            op,
            decrease: false,
            ready_at_ms,
        };
        if self.just_done(JustDone::CurrentSet) {
            return action(start, 0);
        }
        let ready_at_ms = self.current_resend_ready_at(current_a);
        action(Op::SetCurrent(current_a), ready_at_ms)
    }

    fn reconcile_pause(&self) -> Option<Action> {
        if self.untouchable() {
            return None;
        }
        let sleep = |ready_at_ms| {
            Some(Action {
                op: Op::Sleep,
                decrease: true,
                ready_at_ms,
            })
        };
        // Disabled by Nova, read since its last `$FS` or `$FE` was answered.
        if self.snapshot.own_disabled && self.boot.state_since_run_cmd.is_some() {
            return sleep(self.run_resend_ready_at());
        }
        if self.boot.run_applied != Some(RunState::Pause) {
            return sleep(0);
        }
        match self.boot.state_since_run_cmd {
            Some(state) if is_active(state) => sleep(self.run_resend_ready_at()),
            // Not asleep: 0x00 is the way out of sleep (`Enable()`, e.g. a console `$FE`),
            // so read again once it has lasted the retry spacing, then `$FS` if it still
            // shows 0x00 (or an active state, above).
            Some(STATE_BOOT) => {
                let ready_at_ms = self.run_resend_ready_at().max(self.zero_settled_at_ms());
                if !self.zero_unsettled() {
                    return sleep(ready_at_ms);
                }
                Some(Action {
                    op: Op::Poll(Poll::Status),
                    decrease: true,
                    ready_at_ms: ready_at_ms.max(self.state_read_retry_at_ms),
                })
            }
            _ => None,
        }
    }

    /// When a run of 0x00 readings has lasted long enough to be taken as such.
    fn zero_settled_at_ms(&self) -> u64 {
        self.zero_since_ms
            .map_or(0, |since| after(since, STATE_READ_RETRY_MS))
    }

    /// The latest reading is a 0x00 taken before the run of 0x00 settled: re-read it.
    fn zero_unsettled(&self) -> bool {
        self.snapshot
            .state
            .is_some_and(|s| s.value == STATE_BOOT && s.observed_at_ms < self.zero_settled_at_ms())
    }

    fn reconcile_enable(&self, start: Start) -> Option<Action> {
        if !start.wakes() || self.switch_off.stopped {
            return None;
        }
        let state = self.observed_state();
        // State 0x00 is the boot state (locked until `$SB`): a pause of the previous boot
        // does not carry over, and `$FE` could bypass the lock. A resume decision already
        // answered is not repeated, by any branch below (a controller that answers `$OK`
        // but stays asleep would otherwise get a `$FE` per `$GS` poll, and a `$NK` one per
        // resync).
        if self.untouchable()
            || state == Some(STATE_BOOT)
            || self.boot_locked()
            || self.enable_spent()
        {
            return None;
        }
        let enable = |ready_at_ms| {
            Some(Action {
                op: Op::Enable,
                decrease: false,
                ready_at_ms: self.switch_off.until_ms.max(ready_at_ms),
            })
        };
        match self.boot.run_applied {
            // Paused by Nova in this generation.
            Some(RunState::Pause) => enable(0),
            // Not answered in this generation: only a sleeping controller.
            None if self.asleep() => enable(0),
            // Running in this generation, then seen sleeping (it slept by itself): the
            // wake target resumes it, rate-limited.
            Some(RunState::Run) if self.boot.state_since_run_cmd.is_some() && self.asleep() => {
                enable(self.run_resend_ready_at())
            }
            _ => None,
        }
    }

    /// The latest vflags show the boot lock and `$SB` was not accepted in this generation,
    /// or a reading after the accepted `$SB` showed it again: `$FE` waits.
    pub(super) fn boot_locked(&self) -> bool {
        let shown = self
            .snapshot
            .vflags
            .is_some_and(|v| v.value & VFLAG_BOOT_LOCK != 0);
        (shown && !self.boot.lock_release_done) || self.boot.relock_seen
    }

    /// The last state reading (`$GS` or `$AT`) is too old to send `$FS` on (design D3), or from
    /// before a restart that the installer asked for.
    fn state_reading_stale(&self) -> bool {
        let max_age_ms = after(
            u64::from(self.cfg.polls.status_ms),
            self.cfg.reply_timeout_ms,
        );
        self.snapshot
            .state
            .is_none_or(|s| self.now_ms.saturating_sub(s.observed_at_ms) >= max_age_ms)
            || self.state_unread_since_restart()
    }

    /// The latest run command of this controller boot is a `$FE` with a final answer
    /// (accepted or refused) and no active state was seen after it, and no target other
    /// than wake was set since it was sent.
    fn enable_spent(&self) -> bool {
        !self.wake_rearmed
            && self.snapshot.run_command.is_some_and(|rc| {
                rc.op == RunOp::Enable
                    && matches!(rc.outcome, RunOutcome::Accepted | RunOutcome::Refused)
                    && !rc.active_after_outcome
            })
    }

    /// When `$SC current_a V` may leave again: at once after another value.
    fn current_resend_ready_at(&self, current_a: u8) -> u64 {
        match self.last_current_cmd {
            Some((a, sent_ms)) if a == current_a => after(sent_ms, self.resend_interval_ms()),
            _ => 0,
        }
    }

    fn run_resend_ready_at(&self) -> u64 {
        self.last_run_cmd_ms
            .map_or(0, |sent_ms| after(sent_ms, self.resend_interval_ms()))
    }

    fn resend_interval_ms(&self) -> u64 {
        u64::from(self.cfg.resend_min_interval_ms)
    }

    pub(super) fn observed_state(&self) -> Option<u8> {
        self.snapshot.state.map(|s| s.value)
    }

    pub(super) fn due_op(&self, action: Action) -> Option<Op> {
        (self.now_ms >= action.ready_at_ms).then_some(action.op)
    }

    /// Control command of class `decrease` that may be sent now. A `$FS` on a stale state
    /// reading becomes a `$GS` re-read first, at most once per retry spacing; meanwhile no
    /// `$FS` (spec "Pause only on a current state reading").
    pub(super) fn control_op(&self, kind: TargetKind, decrease: bool) -> Option<Op> {
        let op = self
            .reconcile(kind)
            .filter(|a| a.decrease == decrease)
            .and_then(|a| self.due_op(a))?;
        if op == Op::Sleep && self.state_reading_stale() {
            return (self.now_ms >= self.state_read_retry_at_ms).then_some(Op::Poll(Poll::Status));
        }
        Some(op)
    }

    /// Remember when control commands left, for the rate limits above.
    pub(super) fn control_sent(&mut self, op: Op) {
        match op {
            Op::SetCurrent(a)
            | Op::PutBack(a)
            | Op::RebootResend(TargetKind::Run { current_a: a, .. }) => {
                self.last_current_cmd = Some((a, self.now_ms));
            }
            Op::Disable(duration) => self.disable_sent(duration),
            Op::Sleep | Op::RebootResend(TargetKind::Pause | TargetKind::PauseUnlock) => {
                self.snapshot.switching_off = false;
                self.switch_off.stopped |= self.snapshot.own_disabled && self.enable_spent();
                self.last_run_cmd_ms = Some(self.now_ms);
                self.run_command_sent(RunOp::Sleep);
            }
            Op::Enable => {
                self.snapshot.switching_off = false;
                self.switch_off.checked = true;
                self.last_run_cmd_ms = Some(self.now_ms);
                self.wake_rearmed = false;
                self.run_command_sent(RunOp::Enable);
            }
            Op::SetVoltage { .. } => self.voltage_sent(),
            Op::InstallerRead(_) => self.installer_read_sent(),
            Op::Poll(Poll::Status) | Op::Resync(super::ops::Step::Gs) => {
                self.status_now = false;
                self.status_soon = None;
                self.console_status_sent();
                self.status_sends = self.status_sends.wrapping_add(1);
            }
            Op::Poll(Poll::FaultCounters) => {
                // One sent before that time may not count the fault yet.
                self.fault_read_at_ms = self.fault_read_at_ms.filter(|at| *at > self.now_ms);
            }
            _ => {}
        }
    }

    /// States Nova sends no `$FS`/`$FE` to: faults, and disabled (0xFF) by someone else.
    fn untouchable(&self) -> bool {
        self.observed_state().is_some_and(|state| {
            is_fault_state(state) || (state == STATE_DISABLED && !self.snapshot.own_disabled)
        })
    }
}
