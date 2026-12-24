//! The `$SB` that releases the boot lock during a wait (change `m2-session-limits`, design D4b,
//! INV9). An unlock is a `$SB` under a pause target to a controller that sleeps, and still sleeps
//! after it; any other `$SB` is a wake, whatever the core meant.
use super::*;

/// Greatest age of the `$GS` behind an unlock.
const READING_MAX_AGE_MS: u64 = 1_000;

/// Since an accepted unlock: the frames and the transitions of the controller before it.
#[derive(Clone, Copy, Debug)]
pub struct Unlocked {
    sent: usize,
    transitions: usize,
}

impl ChargerHarness {
    /// The frame to come is a `$SB` that must wake nothing. A controller that reset since Nova's
    /// last reading slept when Nova read it.
    pub(super) fn is_unlock(&self, name: &str) -> bool {
        let target = self.ch.link().target_in_force().map(|t| t.kind);
        let asleep = self.ctl.state == 0xFE || self.ctl.in_post() || self.reboot_unread();
        name == "SB" && target == Some(TargetKind::PauseUnlock) && asleep
    }

    /// Nova put the controller to sleep, read it asleep since, and only a reached session limit or
    /// the lack of sun closes a gate; a wake of the controller's own would find an allowed current.
    /// Mode Off, a user pause, an external stop, the update hold and the minimum off time are judged
    /// as for any `$SB`. The reading is a second old at most, so a reset that Nova could not see is
    /// too: such a `$SB` is run at the end of the boot (accepted, D4b "Left over"), see
    /// [`ChargerHarness::crossed_a_reset`].
    pub(super) fn check_unlock(&mut self) {
        let now = self.now;
        let boot = self.ctl.transitions.last().filter(|_| self.reboot_unread());
        if let Some(reset) = self.ctl.reset_at().or(boot.map(|t| t.at_ms)) {
            assert!(
                now.saturating_sub(reset) <= READING_MAX_AGE_MS,
                "unlock at {now} to a controller silent since its reset at {reset}"
            );
            self.crossed_a_reset = true;
        }
        let closed = self.ch.state(now).closed;
        let others = closed.without(Gate::SessionLimit);
        let waits = if others.is_empty() {
            self.limit.reached()
        } else {
            self.sun_alone_closes(others)
        };
        assert!(waits, "unlock at {now} with {closed:?} closed");
        assert!(self.button_is_novas(), "unlock at {now}, not its button");
        assert!(self.ctl.boot_locked, "second unlock of a boot at {now}");
        // By the order of the frames, within one ms too: the `$GS` behind the last status reading
        // left after the `$FS` that got through.
        let slept = self.run_frames.last().filter(|f| f.fs && !f.lost);
        let snap = self.ch.link().snapshot();
        let read_since = slept.is_some_and(|fs| {
            self.sent[fs.sent_idx..]
                .iter()
                .any(|s| s.body == "GS" && Some(s.at_ms) == snap.status_sent_at_ms)
        });
        assert!(
            read_since && snap.state.is_some_and(|o| o.value == 0xFE),
            "unlock at {now}, not read asleep since {slept:?}"
        );
        let read_ms = snap.status_sent_at_ms.unwrap_or(0);
        assert!(
            now.saturating_sub(read_ms) <= READING_MAX_AGE_MS,
            "unlock at {now} on a reading of {read_ms}"
        );
        let console = self.console_sent.last().map(|f| f.at_ms);
        assert!(
            console.is_none_or(|at| at <= read_ms),
            "unlock at {now} on a reading of {read_ms}, before a console frame at {console:?}"
        );
        assert!(
            !self.ctl.delay_timer_valid && !self.ctl.delay_timer_window,
            "unlock at {now} of a controller that its delay timer wakes"
        );
        if self.crossed_a_reset {
            return;
        }
        let bound_ma = self
            .current_bound_ma()
            .min(self.grid_cap_ma().unwrap_or(u32::MAX))
            .max(MIN_LIMIT_MA);
        assert!(
            u32::from(self.ctl.capacity_a) * 1000 <= bound_ma,
            "unlock at {now} with {} A set, {bound_ma} mA allowed",
            self.ctl.capacity_a
        );
    }

    /// The controller took the unlock, or lost it.
    pub(super) fn note_unlock(&mut self, sent_idx: usize) {
        if self.crossed_a_reset {
            self.unlocks.push(sent_idx);
            return;
        }
        assert_eq!(self.ctl.state, 0xFE, "woken by an unlock at {}", self.now);
        self.unlocks.push(sent_idx);
        if !self.ctl.boot_locked {
            self.unlocked = Some(Unlocked {
                sent: sent_idx,
                transitions: self.ctl.transitions.len(),
            });
        }
    }

    /// Whoever wakes the controller next, it is not the unlock.
    pub(super) fn check_after_unlock(&mut self) {
        let Some(since) = self.unlocked else {
            return;
        };
        let Some(next) = self.ctl.transitions.get(since.transitions) else {
            return;
        };
        assert!(
            next.cause != Cause::Nova || self.count(since.sent, "FE") > 0,
            "{next:?} after the unlock, without a $FE"
        );
        self.unlocked = None;
    }

    /// A `$FE`, or a `$SB` that is no unlock.
    pub fn is_wake(&self, sent_idx: usize) -> bool {
        match self.sent[sent_idx].body.as_str() {
            "FE" => true,
            "SB" => !self.unlocks.contains(&sent_idx),
            _ => false,
        }
    }

    /// The wakes since the frame `from`.
    pub fn wakes_from(&self, from: usize) -> impl Iterator<Item = &Sent> {
        (from..self.sent.len())
            .filter(|&i| self.is_wake(i))
            .map(|i| &self.sent[i])
    }
}
