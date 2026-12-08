//! Level-triggered reconciliation of the controller with the target (design D3).
//!
//! Current:
//! - a new target value (or generation) is sent once, at once;
//! - observed capacity **above** the target (`$AT` field 3, `$GC` field 3, `$GE` field 1)
//!   is always corrected, whatever earlier clamp replies said, at most once per
//!   `resend_min_interval_ms` for the same value: the controller raises current on its
//!   own after a temperature throttle, a service-level change or a reboot (D3); with a
//!   stale target the correction is `$SC min(target, 6) V` (D7);
//! - observed capacity **below** the target is re-sent only after the controller maximum
//!   or the state changed, so a clamp or an over-temperature refusal (`$NK n`) never
//!   becomes a 1 Hz loop.
//!
//! Run state: `$FS`/`$FE` once per target change. `$FS` is re-sent (rate-limited) when a
//! state observed after the last `$FS`/`$FE` reply shows the controller active again.
//! `$FE` is not re-sent when the controller goes to sleep by itself (local button, its
//! own limits): resuming against a local stop is the core's decision, made through a
//! target change, not the link's. Never `$FD`, and nothing while the controller reports a
//! fault state: `$FS` would move it out of the fault into sleeping, which is a fault clear
//! by RAPI.
use super::ops::Op;
use super::{Link, RunState, TargetKind, HEARTBEAT_FALLBACK_A, STATE_SLEEPING};

/// The next control command a target needs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Action {
    pub(crate) op: Op,
    /// D4 class: current decrease or run → pause (priority 3), else priority 5.
    pub(crate) decrease: bool,
    /// Rate limit of corrective re-sends; 0 when not limited.
    pub(crate) ready_at_ms: u64,
}

/// Controller fault range `EVSE_FAULT_STATE_BEGIN..=EVSE_FAULT_STATE_END` (v9 `J1772EvseController.h`
/// l.30, l.44), including the reserved 0x0C/0x0D so an unknown state in the range is a fault.
pub(crate) fn is_fault_state(state: u8) -> bool {
    matches!(state, 0x04..=0x11)
}

/// States in which the controller is not paused: A, B, C.
fn is_active(state: u8) -> bool {
    matches!(state, 0x01..=0x03)
}

impl Link {
    pub(super) fn reconcile(&self, kind: TargetKind) -> Option<Action> {
        match kind {
            TargetKind::Pause => self.reconcile_pause(),
            // A current command pending or rate-limited holds `$FE` back: never resume
            // with the capacity above the target.
            TargetKind::Run { current_a } => self
                .reconcile_current(current_a)
                .or_else(|| self.reconcile_enable()),
        }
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
        if applied != Some(target_a) && applied != Some(send_a) {
            // An unknown capacity counts as a decrease (safety first).
            return set(b.capacity_a.is_none_or(|c| target_a < c), 0);
        }
        let capacity = b.capacity_a?;
        if capacity > target_a {
            let ready = match self.last_current_cmd {
                Some((a, sent_ms)) if a == send_a => sent_ms + self.resend_interval_ms(),
                _ => 0,
            };
            return set(true, ready);
        }
        if capacity < target_a && b.recheck_below {
            return set(false, 0);
        }
        None
    }

    fn reconcile_pause(&self) -> Option<Action> {
        if self.observed_state().is_some_and(is_fault_state) {
            return None;
        }
        let sleep = |ready_at_ms| {
            Some(Action {
                op: Op::Sleep,
                decrease: true,
                ready_at_ms,
            })
        };
        if self.boot.run_applied != Some(RunState::Pause) {
            return sleep(0);
        }
        if self.boot.state_since_run_cmd.is_some_and(is_active) {
            return sleep(self.run_resend_ready_at());
        }
        None
    }

    fn reconcile_enable(&self) -> Option<Action> {
        let state = self.observed_state();
        if state.is_some_and(is_fault_state) {
            return None;
        }
        let enable = |ready_at_ms| {
            Some(Action {
                op: Op::Enable,
                decrease: false,
                ready_at_ms,
            })
        };
        match self.boot.run_applied {
            // Pause → run within this generation.
            Some(RunState::Pause) => enable(0),
            // First run target of the generation: resume only a sleeping controller. A
            // disabled one (0xFF, `$FD` by someone else) is left alone.
            None if state == Some(STATE_SLEEPING) => enable(0),
            _ => None,
        }
    }

    fn run_resend_ready_at(&self) -> u64 {
        self.last_run_cmd_ms
            .map_or(0, |sent_ms| sent_ms + self.resend_interval_ms())
    }

    fn resend_interval_ms(&self) -> u64 {
        u64::from(self.cfg.resend_min_interval_ms)
    }

    pub(super) fn observed_state(&self) -> Option<u8> {
        self.snapshot.state.map(|s| s.value)
    }

    /// Control command of class `decrease` that may be sent now.
    pub(super) fn control_op(&self, kind: TargetKind, decrease: bool) -> Option<Op> {
        self.reconcile(kind)
            .filter(|a| a.decrease == decrease && self.now_ms >= a.ready_at_ms)
            .map(|a| a.op)
    }

    /// Remember when control commands left, for the rate limits above.
    pub(super) fn control_sent(&mut self, op: Op) {
        match op {
            Op::SetCurrent(a) | Op::RebootResend(TargetKind::Run { current_a: a }) => {
                self.last_current_cmd = Some((a, self.now_ms));
            }
            Op::Sleep | Op::Enable | Op::RebootResend(TargetKind::Pause) => {
                self.last_run_cmd_ms = Some(self.now_ms);
            }
            _ => {}
        }
    }
}
