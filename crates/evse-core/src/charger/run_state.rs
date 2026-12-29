//! Run-state ownership (design D4, D5, D11).
//!
//! Owner: the [`Charger`](super::Charger), single task. The latches change only on
//! observations the charger feeds in wire order (one received line at a time), on
//! commands and on button presses. Nothing here reads a clock: times are passed in.
//!
//! - A transition into sleeping (0xFE) is Nova's when the latest `$FS` of the current
//!   controller boot is pending, or answered (accepted or unconfirmed) with no state other
//!   than sleeping (0x00 included) received after its outcome; otherwise it latches an
//!   external stop. An `$AT FE` received from the moment the link goes down until it is
//!   synced again or a controller reboot is handled latches one too, unless Nova's `$FS` was
//!   still unsettled when the link dropped (task 6.7, `m2-stop-while-resyncing`). The first
//!   observation after Nova starts, or after a controller reboot whose `$AT 00` boot marker
//!   was not seen (lost `$AB`, or a reboot during a link cut detected by the link), has no
//!   known previous state: a sleeping controller is then an external stop (owner decision
//!   Q1). A link cut alone keeps the previous state and the run command: the latches
//!   describe the controller, not the line (design D5, review B1).
//! - The minimum off time (D11, as amended by the safety reviews) starts at Nova start, at
//!   a `$FS` sent while the last known state was 0x01–0x03, at an observed 0x02/0x03 →
//!   0xFE transition, and at a controller reboot while last known in 0x02/0x03 (its
//!   `$AT 00`, or the reboot notice when that was not seen). A `$FS` to a controller last
//!   known in 0x00 or sleeping (post-`$AB` re-send after the boot report, per-generation
//!   `$FS` to a sleeping controller) does not restart it, except after an unseen wake: a
//!   `$FE` or `$SB` not yet followed by a reading that shows its outcome (0x01 to 0x03 or
//!   0xFE; not 0x00 nor a fault) counts as a last known 0x03, until a reboot (D5
//!   "Unconfirmed wake", change `m2-pause-across-restart` D7). So do a fault, which the
//!   controller ends by itself, and 0x00 read after 0xFE (a local wake). A 0xFE reading
//!   whose vflags show the relay closed starts it too, whatever was read before. Repeated
//!   0x00 readings do not restart it.
use rapi::link::{is_fault_state, RunCommand, RunOp, RunOutcome, Start};

use super::types::MIN_OFF_MS;

pub(crate) const STATE_BOOT: u8 = 0x00;
/// J1772 A.
pub(crate) const STATE_NO_VEHICLE: u8 = 0x01;
pub(crate) const STATE_SLEEPING: u8 = 0xFE;
pub(crate) const STATE_DISABLED: u8 = 0xFF;

/// `Sleep()` leaves the relay closed until the vehicle stops drawing, this long at most
/// (`J1772EvseController.cpp` l.748, l.1486-1512).
const SLEEP_RELAY_MAX_MS: u64 = 3000;

/// J1772 A, B, C: the controller is not paused.
pub(crate) fn is_active(state: u8) -> bool {
    matches!(state, 0x01..=0x03)
}

/// B or C: a vehicle is connected, so the relay may be (or may become) closed.
fn relay_may_close(state: u8) -> bool {
    matches!(state, 0x02 | 0x03)
}

/// The user's transient intent (design D5, D6): never persisted, at most one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UserIntent {
    None,
    /// Pause command or short press: hold until a resume.
    Pause,
    /// An explicit resume decision waiting for the controller.
    Resume,
}

/// The run command shows a `$FS` of Nova that can explain a transition into sleeping.
fn nova_stop(rc: Option<RunCommand>) -> bool {
    rc.is_some_and(|rc| {
        rc.op == RunOp::Sleep
            && match rc.outcome {
                RunOutcome::Pending => true,
                // Safe reading of "unconfirmed": a state other than sleeping seen after
                // the failed attempt shows the controller did not sleep from it. After an
                // accepted one (0x00 included: a press under the boot lock wakes into
                // 0x00), it left that sleep, so a later one is not Nova's (task 6.7).
                RunOutcome::Accepted | RunOutcome::Unconfirmed => !rc.not_asleep_after_outcome,
                RunOutcome::Refused => false,
            }
    })
}

/// A console `$FE` and the readings that may show its wake (change `m1-debug-console`
/// design D6, regression of the L3 run on a v8.2.3 controller, 2026-12-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConsoleWake {
    None,
    /// The frame was taken and its exchange has not ended (no reply, timeout or take-back
    /// yet).
    InFlight,
    /// The exchange ended and no state was read since.
    Ended,
}

/// What an explicit resume replaces, kept to take the decision back before its `$FE` or
/// `$SB` is sent (`Charger::hold_local_resume`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct BeforeResume {
    external_stop: bool,
    intent: UserIntent,
}

impl BeforeResume {
    /// The resume ended a user pause or an external stop.
    pub(crate) fn was_stopped(self) -> bool {
        self.external_stop || self.intent == UserIntent::Pause
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RunLatches {
    pub(crate) nova_paused: bool,
    pub(crate) external_stop: bool,
    pub(crate) intent: UserIntent,
    /// 0xFE was read since the latest user pause was accepted. Until then the wake that a
    /// reading shows may be older than the pause (its `$AT` lost or not sent yet) and does
    /// not end it.
    asleep_since_pause: bool,
    /// Last state used for transitions; `None`: the next observation has no known
    /// previous state.
    prev_state: Option<u8>,
    /// The last observation was the `$AT 00` boot marker (a change into 0x00 from a known
    /// state, not explained by Nova's `$FE`): the reboot notice that follows keeps the
    /// previous state known.
    boot_marker: bool,
    /// Start of the minimum off time window.
    off_since_ms: u64,
    /// Nova's `$FE` got `$OK` and no state was read since: the status stays "resuming"
    /// until the controller shows whether it woke (safety review 6.6 item 4).
    wake_reply_pending: bool,
    /// Nova's `$FE` got a final answer (`$OK` or `$NK`) and no state was read since.
    wake_answered: bool,
    /// The link went down and no state was read since: a wake first seen after the cut may
    /// be a reboot Nova did not detect (boot lock disabled, D5 residual risk) as well as a
    /// local press, so it is not a local resume (safe side: the user pause stays).
    after_cut: bool,
    /// The link went down, and since then it was not synced and no controller reboot was
    /// handled: a 0xFE reading goes to [`RunLatches::sleep_reported_while_down`] (change
    /// `m2-stop-while-resyncing`, D1). Unlike `after_cut`, a reading does not end it.
    pub(crate) in_cut: bool,
    /// Nova's `$FE` (or the `$SB` releasing the boot lock) was taken and no state was read
    /// after its reply: the relay may have closed, so a reboot now (e.g. a supply dip at
    /// the closure, its `$AT 03` not read yet) starts the minimum off time like a reboot
    /// from B or C. A reading before the reply (a late `$AT` of an earlier command) may
    /// predate the wake and does not count.
    wake_unconfirmed: bool,
    /// The relay may have closed since the last reading that showed it open, by a wake whose
    /// outcome was not read (change `m2-pause-across-restart`, design D7): a `$FS`, or a sleep
    /// read next, may open it. Set by a `$FE`; by a `$SB`, unless the last reading was 0xFE
    /// (it wakes no sleeping controller and comes right before the `$FE` that resumes a
    /// locked one, which 0xFE read before and after it must not hold back; for a `$FS` before
    /// the next reading, `wake_unconfirmed` is enough); by a fault reading and by 0x00 read
    /// after 0xFE (the button or the delay timer): the controller then closes the relay with
    /// no command of Nova's. Ended by 0x01 to 0x03 and 0xFE, not by 0x00 nor a fault: the
    /// relay closes up to 250 ms after a 0x00 reading and the `$AT 03` can be lost. Neither
    /// used nor cleared by a reading taken while a `$FE` is pending. Not used for a 0x00
    /// reading: a controller that stays in 0x00 after its `$SB` would restart the off time at
    /// each one and be held for ever. A closure of which no reading tells, not even 0x00, is
    /// left to [`RunLatches::asleep_with_the_relay`].
    closure_unseen: bool,
    /// First of the latest 0xFE readings in a row that show the relay still closed (see
    /// [`RunLatches::asleep_with_the_relay`]).
    asleep_closed_since_ms: Option<u64>,
    /// The pending resume decision ended an external stop and its `$FE` has no final
    /// answer yet (not taken, in flight, timed out or answered by a bare `$NK`): a decision
    /// dropped before that (closing gate, Off, a pause) latches the stop again, so a
    /// cancelled resume cannot leave a sleeping controller with nothing holding it, whose
    /// boot lock a later reboot would see released (safety review of the Off → Normal
    /// change, 2026-12-13), or whose sleep the gate's `$FS` would make Nova's (change
    /// `m2-cancelled-wake-keeps-external-stop`). A `$FE` that woke the controller is shown
    /// by the next reading, whose active state ends the stop again. Kept across `$SB`: a
    /// released lock is not a wake of a sleeping controller.
    resume_ends_stop: bool,
    /// A console `$FE` was taken: a wake read from then until the first reading after its
    /// exchange ended is the console's, not a local resume (see [`RunLatches::on_state`]).
    console_wake: ConsoleWake,
}

impl RunLatches {
    /// Nova starts at `now_ms`: the window starts too, so a Nova restart cannot shorten
    /// the bound (D11 amendment B).
    pub(crate) fn new(now_ms: u64) -> RunLatches {
        RunLatches {
            nova_paused: false,
            external_stop: false,
            intent: UserIntent::None,
            asleep_since_pause: false,
            prev_state: None,
            boot_marker: false,
            off_since_ms: now_ms,
            wake_reply_pending: false,
            wake_answered: false,
            wake_unconfirmed: false,
            closure_unseen: false,
            asleep_closed_since_ms: None,
            after_cut: false,
            in_cut: false,
            resume_ends_stop: false,
            console_wake: ConsoleWake::None,
        }
    }

    /// `$AB` or a lost reboot detected by the link, at `now_ms`. A reboot of a controller
    /// last known in B or C opened its relay: the minimum off time starts (D11, owner
    /// decision Q5), so a supply that dips at every relay closure cannot cycle the
    /// contactor faster than once a minute. So does one last known in 0x00: that may be
    /// `Enable()`'s 0x00 phase, 250 ms before the relay closes (e.g. a `$FE` of a previous
    /// Nova run), and the closure can go unseen before the reboot (D11).
    pub(crate) fn controller_rebooted(&mut self, now_ms: u64) {
        if !self.boot_marker {
            let relay_may_have_closed = self
                .prev_state
                .is_some_and(|s| relay_may_close(s) || s == STATE_BOOT);
            if relay_may_have_closed || self.wake_unconfirmed {
                self.start_off_window(now_ms);
            }
            self.prev_state = None;
        }
        self.wake_unconfirmed = false;
        self.closure_unseen = false;
        self.asleep_closed_since_ms = None;
        self.boot_marker = false;
        // The link sends `$SC` and Nova's `$FS` again: their `$AT FE` is no local stop.
        self.in_cut = false;
    }

    /// The link is synced. Called before the reading of the same line is judged: the `$GS`
    /// that ends a resync only repeats Nova's own pause.
    pub(crate) fn link_synced(&mut self) {
        self.in_cut = false;
    }

    /// A 0xFE reading received while the link is down or resyncs after that (`in_cut`), after
    /// [`RunLatches::on_state`]. Only an unsolicited `$AT` arrives then (no command of a
    /// resync changes what it tells, and the `$GS` comes with the link synced or a reboot
    /// handled), and a controller sends one only for a change of its own: it slept by itself
    /// during the cut, even when Nova's last reading was 0xFE already, e.g. a press after a
    /// reboot Nova cannot detect (task 6.7). It latches an external stop and cancels a pending
    /// resume, unless Nova's `$FS` was still unsettled when the link dropped (pending, or
    /// unconfirmed with no other state read since): that is the `$AT` of its own pause.
    /// The other source of such an `$AT`, a vehicle plugged or unplugged while asleep
    /// (v9 `Update()`), also latches one: the conservative side. Without such a reading, a
    /// resume accepted during a cut stands until a gate closes; the gate the cut closes
    /// then cancels it, its `$FE` unanswered, and latches the stop again
    /// (`resume_ends_stop`).
    pub(crate) fn sleep_reported_while_down(&mut self, rc: Option<RunCommand>) {
        let own_pause_unsettled = rc.is_some_and(|rc| {
            rc.op == RunOp::Sleep
                && matches!(rc.outcome, RunOutcome::Pending | RunOutcome::Unconfirmed)
                && !rc.not_asleep_after_outcome
        });
        if !own_pause_unsettled {
            self.external_stop = true;
            self.cancel_resume();
        }
    }

    /// A new state observation, in wire order. `rc`: the run command of the current
    /// controller boot that Nova can vouch for.
    pub(crate) fn on_state(
        &mut self,
        now_ms: u64,
        state: u8,
        rc: Option<RunCommand>,
        no_local_press: bool,
    ) {
        let prev = self.prev_state;
        self.prev_state = Some(state);
        self.wake_reply_pending = false;
        let wake_answered = core::mem::replace(&mut self.wake_answered, false);
        let after_cut = core::mem::replace(&mut self.after_cut, false);
        let console_wake = self.console_wake != ConsoleWake::None;
        let console_pending = self.console_wake == ConsoleWake::InFlight;
        if self.console_wake == ConsoleWake::Ended {
            self.console_wake = ConsoleWake::None;
        }
        // The relay may have been closed: last known in B or C, or a wake not confirmed.
        let relay_maybe_closed = prev.is_some_and(relay_may_close) || self.wake_unconfirmed;
        let wake_outcome = rc.filter(|rc| rc.op == RunOp::Enable).map(|rc| rc.outcome);
        let wake_pending = wake_outcome == Some(RunOutcome::Pending);
        if !wake_pending {
            self.wake_unconfirmed = false;
        }
        // A reading taken while a `$FE` is pending may predate the wake.
        let closure_unseen = if wake_pending || console_pending {
            false
        } else {
            let unseen = self.closure_unseen;
            // Neither 0x00 nor a fault shows the outcome: a controller that recovers passes
            // through 0x00 again before the relay closes.
            if is_active(state) || state == STATE_SLEEPING {
                self.closure_unseen = false;
            }
            unseen
        };
        // The controller may close the relay next with no command of Nova's.
        let local_wake = state == STATE_BOOT && prev == Some(STATE_SLEEPING);
        self.closure_unseen |= is_fault_state(state) || local_wake;
        if state == STATE_BOOT {
            // A new `$AT 00` after an unconfirmed `$SB` is a new boot too.
            if prev != Some(STATE_BOOT) || relay_maybe_closed {
                // The link clears the run command on an `$AT 00`: with Nova's `$FE` still
                // the run command of this boot, the 0x00 is that wake's `Enable()` phase,
                // 250 ms before the relay closes, not a boot report. A reboot notice that
                // follows must then start the minimum off time (proptest seed 1e01bd9d,
                // "SB at 60000 within the minimum off time from 30250").
                let nova_wake = rc.is_some_and(|rc| rc.op == RunOp::Enable);
                self.boot_marker = prev.is_some() && !nova_wake;
                // The `$AT 00` of a reboot from B or C: the relay opened.
                if relay_maybe_closed {
                    self.start_off_window(now_ms);
                }
            }
        } else {
            self.boot_marker = false;
        }
        if state == STATE_SLEEPING {
            self.asleep_since_pause = true;
            // The relay may have closed and opened again between two readings: from B or C,
            // or after a wake whose outcome was not seen, even if the reading before it was
            // 0xFE too. A `$FE` the controller refused closed nothing; that outcome is not a
            // console wake's.
            let may_have_opened = if prev == Some(STATE_SLEEPING) {
                closure_unseen && (console_wake || wake_outcome != Some(RunOutcome::Refused))
            } else {
                relay_maybe_closed || closure_unseen
            };
            if may_have_opened {
                self.start_off_window(now_ms);
            }
        }
        if state == STATE_SLEEPING && prev != Some(STATE_SLEEPING) {
            if prev.is_some() && nova_stop(rc) {
                self.nova_paused = true;
            } else {
                self.external_stop = true;
                self.cancel_resume();
            }
        }
        // The first reading after Nova's answered `$FE` shows the controller asleep: nothing
        // of Nova's holds it (status "paused externally", D9), so it is latched as an
        // external stop that only a new resume decision ends (a resume command or press, or
        // Off → Normal since the owner reversed Q1 on 2026-12-13), not a later Nova pause on
        // top of it nor its dwell (proptest seed of the 6.6 verification: a wake and a local
        // sleep, both unseen during a cut).
        if state == STATE_SLEEPING && wake_answered {
            self.external_stop = true;
        }
        if is_active(state) {
            self.external_stop = false;
            self.resume_ends_stop = false;
            self.cancel_resume();
            let pause_pending =
                rc.is_some_and(|rc| rc.op == RunOp::Sleep && rc.outcome == RunOutcome::Pending);
            if !pause_pending {
                self.nova_paused = false;
            }
            // A local resume after Nova's accepted pause: a transient user pause yields to
            // it, unless no press can act on the controller (then the wake is the delay timer's). Only the
            // wake itself counts, seen while the link was up: a pause taken after it (e.g.
            // during a link cut, when no new `$FS` replaces the run command) must survive
            // later active readings, and a wake first seen after a cut may be a reboot. So must
            // a pause taken after a wake that Nova had not read yet: only 0xFE read after the
            // pause shows that the wake is the later one. A press in between is undone (safe
            // side).
            // Nor does a wake read while a console `$FE` may explain it: the installer's
            // command is not the user's resume, so the pause stays and the link re-pauses
            // (debug-console D6 `restored`). Without a vehicle `Enable()` leaves 0x00 after
            // 25 ms (`DELAY_STATE_TRANSITION_A`), so the first reading after the `$FE` is
            // already A (L3 on v8.2.3, 2026-12-16); a reading during its exchange counts
            // too (safe side: a local press then is undone, the pause holds).
            let local_resume = prev == Some(STATE_SLEEPING)
                && !after_cut
                && !console_wake
                && self.asleep_since_pause
                && rc.is_some_and(|rc| {
                    rc.op == RunOp::Sleep
                        && rc.outcome == RunOutcome::Accepted
                        && rc.active_after_outcome
                });
            if local_resume && !no_local_press && self.intent == UserIntent::Pause {
                self.intent = UserIntent::None;
            }
        }
    }

    /// Called after [`RunLatches::on_state`] for the same reading; `closed`: it is a 0xFE whose
    /// vflags show the relay closed. The controller just stopped a charge, whatever Nova read
    /// of it before: the off time starts. The `$AT fe` of a sleep carries that flag, and so
    /// does a poll until the vehicle stops drawing, so the start moves for
    /// [`SLEEP_RELAY_MAX_MS`] from the first such reading and no longer: a flag that stays
    /// set cannot hold the controller for ever. Another reading, a link cut or a
    /// controller reboot ends the row; after a `$FE`, `closure_unseen` starts the off time
    /// whatever the row.
    pub(crate) fn asleep_with_the_relay(&mut self, now_ms: u64, closed: bool) {
        if !closed {
            self.asleep_closed_since_ms = None;
            return;
        }
        let since_ms = *self.asleep_closed_since_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(since_ms) <= SLEEP_RELAY_MAX_MS {
            self.start_off_window(now_ms);
        }
    }

    /// The first observation after Nova's start showed the controller sleeping and the
    /// hand-over hint holds (change `m2-pause-across-restart`, design D2): the
    /// sleep is Nova's own gate pause, ended only by the resume rules (the dwell, and the
    /// minimum off time that runs from Nova's start), not an external stop. Called right
    /// after [`RunLatches::on_state`] for that observation.
    pub(crate) fn handed_over(&mut self) {
        debug_assert!(
            self.prev_state == Some(STATE_SLEEPING),
            "hand-over on a reading that is not a sleep"
        );
        self.external_stop = false;
        self.nova_paused = true;
    }

    /// Nova's `$FS` accepted while the controller already sleeps.
    pub(crate) fn pause_accepted_while_sleeping(&mut self) {
        if !self.external_stop {
            self.nova_paused = true;
        }
    }

    /// Nova's `$FE` got a final answer (`$OK` or `$NK`): the resume decision is consumed,
    /// whether or not the controller woke up. Nova does not repeat it on its own (review
    /// S2); a new decision (command, button, a new Nova pause and its dwell) does.
    pub(crate) fn resume_answered(&mut self, accepted: bool) {
        // The answer settles the decision: from here the next reading decides
        // (`wake_answered`), so its end does not latch the stop again.
        self.resume_ends_stop = false;
        self.cancel_resume();
        self.nova_paused = false;
        self.wake_reply_pending = accepted;
        self.wake_answered = true;
    }

    /// A console `$FE` was taken by the runtime (whether or not it is written: one not
    /// written ends at the next reading, the safe side).
    pub(crate) fn console_wake_sent(&mut self) {
        self.console_wake = ConsoleWake::InFlight;
    }

    /// The link holds no console frame in flight: a console `$FE` exchange, if any, has
    /// ended, so the next state reading is the last one that may show its wake.
    pub(crate) fn console_exchange_ended(&mut self) {
        if self.console_wake == ConsoleWake::InFlight {
            self.console_wake = ConsoleWake::Ended;
        }
    }

    /// `$FE` was accepted and no state was read since.
    pub(crate) fn wake_reply_pending(&self) -> bool {
        self.wake_reply_pending
    }

    /// The link went down (the previous state and run command are kept, D5). A 0xFE with the
    /// relay shown closed after the cut may end another charge than the one before it.
    pub(crate) fn link_cut(&mut self) {
        self.after_cut = true;
        self.in_cut = true;
        self.asleep_closed_since_ms = None;
    }

    /// The link resyncs after an installer command (change `m3-cable-current-detection`, D3). As
    /// after a cut, a wake first read then may be a reboot that nobody saw. Unlike a cut
    /// (`in_cut`), the line never dropped: a 0xFE reported meanwhile, e.g. for a vehicle
    /// plugged in, is no stop at the charger.
    pub(crate) fn installer_resync(&mut self) {
        self.after_cut = true;
        self.asleep_closed_since_ms = None;
    }

    /// Nova's `$FE`, or the `$SB` that releases the boot lock, was taken by the runtime.
    /// A reboot notice after it is not that of the last 0x00 reading (which may also be a
    /// press waking a boot-locked controller): the wake may have closed the relay since, so
    /// the boot marker must not let the notice skip the minimum off time (D5 "Unconfirmed
    /// wake"; proptest seed "SB at 67000 within the minimum off time from 66000").
    /// Nova's `$FE` leaves the resume decision as it is: until the `$FE` gets a final
    /// answer, a dropped decision still latches the stop it ended (see `resume_ends_stop`);
    /// after it, a controller still asleep at the next reading is an external stop again
    /// (one `$FE` per decision, D4).
    pub(crate) fn wake_sent(&mut self) {
        self.wake_unconfirmed = true;
        self.closure_unseen |= self.prev_state != Some(STATE_SLEEPING);
        self.boot_marker = false;
    }

    /// The frame of [`RunLatches::wake_sent`] is a `$FE`, Nova's or the console's.
    pub(crate) fn enable_sent(&mut self) {
        self.wake_sent();
        self.closure_unseen = true;
    }

    fn start_off_window(&mut self, now_ms: u64) {
        self.off_since_ms = self.off_since_ms.max(now_ms);
    }

    /// `$FS` taken by the runtime, the post-`$AB` re-send included (D11 as decided after
    /// the code review: with the `$AT 00` boot marker lost, the last known state is the
    /// previous boot's and may be active); `last_state`: the last state observed. Any
    /// active state counts (safety review 6.6 item 3): from A the vehicle may have been
    /// plugged in since the last reading. So does a wake (`$FE`, `$SB`) whose outcome was not
    /// read after its reply: the controller may be charging already.
    pub(crate) fn pause_sent(&mut self, now_ms: u64, last_state: Option<u8>) {
        if last_state.is_some_and(is_active) || self.wake_unread() {
            self.start_off_window(now_ms);
        }
    }

    pub(crate) fn min_off_end_ms(&self) -> u64 {
        self.off_since_ms.saturating_add(MIN_OFF_MS)
    }

    /// Seconds until the minimum off time ends, rounded up; 0 when it has.
    pub(crate) fn too_soon_s(&self, now_ms: u64) -> u32 {
        let left_ms = self.min_off_end_ms().saturating_sub(now_ms);
        u32::try_from(left_ms.div_ceil(1000)).unwrap_or(u32::MAX)
    }

    /// A pause (or a resume decision) is held: neither `$SB` nor `$FE` without a resume.
    pub(crate) fn held(&self) -> bool {
        self.external_stop || self.nova_paused || self.intent != UserIntent::None
    }

    pub(crate) fn user_pause(&self) -> bool {
        self.intent == UserIntent::Pause
    }

    pub(crate) fn user_resume(&self) -> bool {
        self.intent == UserIntent::Resume
    }

    /// A closing gate, Off, a new external stop or an observed active state cancels a
    /// pending resume decision; a user pause stays. An external stop the decision ended
    /// is latched again unless its `$FE` got a final answer.
    pub(crate) fn cancel_resume(&mut self) {
        if self.intent == UserIntent::Resume {
            self.intent = UserIntent::None;
            self.restore_stop();
        }
    }

    /// Nova only waits, for the sun or for the schedule: a pending resume decision is not cancelled,
    /// it becomes Nova's own pause for that gate, which ends by the resume rules (changes
    /// `m2-solar-divert` D6b, `m2-schedule-boost` D5). The user pause and the external stop that
    /// the decision ended stay ended. Returns whether there was one.
    pub(crate) fn wait(&mut self) -> bool {
        let pending = self.intent == UserIntent::Resume;
        if pending {
            self.intent = UserIntent::None;
            self.resume_ends_stop = false;
            self.nova_paused = true;
        }
        pending
    }

    /// A wake was sent, or seen to begin, and no reading tells its outcome: the relay may be closed or
    /// close by itself, whatever state was read last.
    pub(crate) fn wake_unread(&self) -> bool {
        self.wake_unconfirmed || self.closure_unseen
    }

    fn restore_stop(&mut self) {
        if core::mem::take(&mut self.resume_ends_stop) {
            self.external_stop = true;
        }
    }

    /// The resume decision (D5), before the gates and the minimum off time.
    pub(crate) fn resume_wanted(&self, dwell_ok: bool) -> bool {
        !self.external_stop
            && match self.intent {
                UserIntent::Pause => false,
                UserIntent::Resume => true,
                UserIntent::None => self.nova_paused && dwell_ok,
            }
    }

    /// Start policy of the run target (D5, D11): `may_resume` = mode Normal and every gate
    /// open (fresh state included). Inside the minimum off time `Unlock` becomes `Hold`
    /// (D11 amendment B), since a pause may be held without a latch yet.
    pub(crate) fn start(&self, now_ms: u64, may_resume: bool, dwell_ok: bool) -> Start {
        let window_open = now_ms < self.min_off_end_ms();
        if may_resume && !window_open && self.resume_wanted(dwell_ok) {
            Start::Wake
        } else if self.held() || window_open {
            Start::Hold
        } else {
            Start::Unlock
        }
    }

    /// Accept an explicit resume (command, short press, Off → Normal with every gate
    /// open): it ends an external stop too, for good once its `$FE` is taken.
    pub(crate) fn resume(&mut self) {
        self.resume_ends_stop |= self.external_stop;
        self.external_stop = false;
        self.intent = UserIntent::Resume;
    }

    /// `Some` when [`RunLatches::resume`] would change the decision: nothing to take back
    /// when a resume is already decided.
    pub(crate) fn before_resume(&self) -> Option<BeforeResume> {
        (self.intent != UserIntent::Resume).then_some(BeforeResume {
            external_stop: self.external_stop,
            intent: self.intent,
        })
    }

    /// Take back the resume decision made after `before` was read, whether it still stands
    /// or was cancelled since (closing gate, reboot, new external stop). It only adds
    /// holds: an external stop latched since stays, and it is called only while no user
    /// pause is held (`intent` is `Resume` or `None`).
    pub(crate) fn undo_resume(&mut self, before: BeforeResume) {
        self.restore_stop();
        self.external_stop |= before.external_stop;
        self.intent = before.intent;
    }

    /// A pause replacing a resume decision whose `$FE` got no final answer leaves the
    /// external stop it ended latched (see `resume_ends_stop`).
    pub(crate) fn pause(&mut self) {
        if self.intent == UserIntent::Resume {
            self.restore_stop();
        }
        self.intent = UserIntent::Pause;
        self.asleep_since_pause = false;
    }

    /// Off → Normal with a gate closed: it ends a user pause but resumes nothing (with every
    /// gate open it is [`RunLatches::resume`]).
    pub(crate) fn leave_off(&mut self) {
        // The ModeOff gate cancels any resume (and re-latches its stop) before this runs.
        debug_assert!(self.intent != UserIntent::Resume, "resume pending in Off");
        self.intent = UserIntent::None;
    }

    /// Mode Solar or Scheduled chosen during a user pause: Nova's own pause goes on by its rules.
    /// An external stop stays.
    pub(crate) fn end_user_pause(&mut self) {
        debug_assert!(self.user_pause());
        self.intent = UserIntent::None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs(outcome: RunOutcome, active_after_outcome: bool) -> Option<RunCommand> {
        Some(RunCommand {
            op: RunOp::Sleep,
            sent_at_ms: 0,
            outcome,
            active_after_outcome,
            not_asleep_after_outcome: active_after_outcome,
        })
    }

    fn charging() -> RunLatches {
        let mut r = RunLatches::new(0);
        r.on_state(0, 0x03, None, true);
        r
    }

    #[test]
    fn attribution_of_a_transition_into_sleeping() {
        for (rc, nova) in [
            (fs(RunOutcome::Pending, false), true),
            (fs(RunOutcome::Accepted, false), true),
            (fs(RunOutcome::Unconfirmed, false), true),
            (fs(RunOutcome::Accepted, true), false),
            (fs(RunOutcome::Unconfirmed, true), false),
            (fs(RunOutcome::Refused, false), false),
            (None, false),
        ] {
            let mut r = charging();
            r.on_state(10, STATE_SLEEPING, rc, true);
            assert_eq!((r.nova_paused, r.external_stop), (nova, !nova), "{rc:?}");
        }
    }

    #[test]
    fn first_observation_asleep_is_external_whatever_the_run_command() {
        let mut r = RunLatches::new(0);
        r.on_state(10, STATE_SLEEPING, fs(RunOutcome::Accepted, false), true);
        assert!(r.external_stop && !r.nova_paused);
    }

    /// Change `m3-cable-current-detection`, D3: read again, but not cut.
    #[test]
    fn installer_resync_judges_the_next_reading_as_after_a_cut_and_opens_none() {
        let mut r = charging();
        r.asleep_with_the_relay(20, true);
        assert!(r.asleep_closed_since_ms.is_some());
        r.installer_resync();
        assert!(r.after_cut && !r.in_cut);
        assert_eq!(r.asleep_closed_since_ms, None);
        // One that goes on from a real cut stays one.
        r.link_cut();
        r.installer_resync();
        assert!(r.in_cut);
    }

    #[test]
    fn a_resume_that_waits_brings_no_stop_back() {
        let mut r = charging();
        r.on_state(10, STATE_SLEEPING, None, true);
        assert!(r.external_stop);
        assert!(!r.wait(), "no resume was decided");
        r.resume();
        assert!(r.resume_ends_stop);
        assert!(r.wait());
        assert!(!r.resume_ends_stop && r.nova_paused);
        r.cancel_resume();
        assert!(!r.external_stop);
    }

    #[test]
    fn boot_marker_keeps_the_previous_state_across_the_reboot_notice() {
        let mut r = charging();
        r.on_state(10, STATE_BOOT, None, true);
        r.controller_rebooted(20);
        r.on_state(20, STATE_SLEEPING, fs(RunOutcome::Pending, false), true);
        assert!(
            r.nova_paused && !r.external_stop,
            "post-$AB re-send of Nova's pause"
        );
        let mut r = charging();
        r.controller_rebooted(20);
        r.on_state(20, STATE_SLEEPING, fs(RunOutcome::Pending, false), true);
        assert!(r.external_stop, "boot marker lost: unknown previous state");
    }

    #[test]
    fn window_starts_only_when_the_relay_may_open() {
        let mut r = RunLatches::new(1000);
        assert_eq!(r.min_off_end_ms(), 1000 + MIN_OFF_MS);
        r.pause_sent(5000, Some(STATE_SLEEPING));
        r.pause_sent(5000, None);
        r.pause_sent(5000, Some(STATE_BOOT));
        assert_eq!(r.min_off_end_ms(), 1000 + MIN_OFF_MS);
        r.pause_sent(4000, Some(0x01));
        assert_eq!(
            r.min_off_end_ms(),
            4000 + MIN_OFF_MS,
            "a $FS from state A counts (6.6 item 3)"
        );
        r.pause_sent(5000, Some(0x02));
        assert_eq!(r.min_off_end_ms(), 5000 + MIN_OFF_MS);
        r.on_state(6000, 0x03, None, true);
        r.on_state(7000, STATE_SLEEPING, None, true);
        assert_eq!(r.min_off_end_ms(), 7000 + MIN_OFF_MS);
        assert_eq!(r.too_soon_s(6001 + MIN_OFF_MS), 1);
        assert_eq!(r.too_soon_s(7000 + MIN_OFF_MS), 0);
    }

    #[test]
    fn reboot_from_b_or_c_starts_the_window() {
        // `$AT 00` seen.
        let mut r = charging();
        r.on_state(70_000, STATE_BOOT, None, true);
        r.controller_rebooted(70_010);
        assert_eq!(r.min_off_end_ms(), 70_000 + MIN_OFF_MS);
        // Boot report lost: the notice starts it.
        let mut r = charging();
        r.controller_rebooted(70_010);
        assert_eq!(r.min_off_end_ms(), 70_010 + MIN_OFF_MS);
        // `$FE` taken, its `$AT 03` not read yet: the relay may have closed.
        let mut r = charging();
        r.on_state(1000, STATE_SLEEPING, fs(RunOutcome::Accepted, false), true);
        r.wake_sent();
        r.controller_rebooted(70_010);
        assert_eq!(r.min_off_end_ms(), 70_010 + MIN_OFF_MS);
        // From A or sleeping: the relay was open already.
        let mut r = RunLatches::new(0);
        r.on_state(0, 0x01, None, true);
        r.on_state(70_000, STATE_BOOT, None, true);
        r.controller_rebooted(70_010);
        assert_eq!(r.min_off_end_ms(), MIN_OFF_MS);
    }

    /// D11: 0x00 may be `Enable()`'s phase before the relay closes. Repeated 0x00 readings
    /// do not restart the window; a reboot detected from 0x00 does.
    #[test]
    fn reboot_detected_from_0x00_starts_the_window() {
        let mut r = RunLatches::new(0);
        r.on_state(0, STATE_BOOT, None, true);
        r.on_state(5000, STATE_BOOT, None, true);
        assert_eq!(r.min_off_end_ms(), MIN_OFF_MS);
        r.controller_rebooted(1000);
        assert_eq!(r.min_off_end_ms(), 1000 + MIN_OFF_MS);
    }

    /// Proptest seeds of the 6.6 verification: `$SB` taken from 0x00, the `$AT 03` not
    /// read, then a reboot. Its `$AT 00` repeats the last known state, or the first reading
    /// is the delay timer's sleep: either starts the window.
    #[test]
    fn reboot_after_an_unconfirmed_boot_lock_release_starts_the_window() {
        let locked = || {
            let mut r = RunLatches::new(0);
            r.on_state(1000, STATE_BOOT, None, true);
            r.wake_sent();
            r
        };
        let mut r = locked();
        r.on_state(66_000, STATE_BOOT, None, true);
        r.controller_rebooted(66_000);
        assert_eq!(r.min_off_end_ms(), 66_000 + MIN_OFF_MS);
        let mut r = locked();
        r.on_state(66_000, STATE_SLEEPING, None, true);
        r.controller_rebooted(66_000);
        assert_eq!(r.min_off_end_ms(), 66_000 + MIN_OFF_MS);
        // Confirmed by a reading first (state A, no vehicle): the relay stayed open.
        let mut r = locked();
        r.on_state(2000, 0x01, None, true);
        r.on_state(66_000, STATE_SLEEPING, None, true);
        assert_eq!(r.min_off_end_ms(), MIN_OFF_MS);
    }

    /// Proptest seed (L1 run, "SB at 67000 within the minimum off time from 66000"): a
    /// press wakes a boot-locked sleeping controller into 0x00, read by `$GS`, which sets
    /// the boot marker. Nova's `$SB` then closes the relay and the controller reboots
    /// unseen; the link detects it. The notice must not be paired with the stale 0x00.
    #[test]
    fn reboot_after_a_boot_lock_release_from_a_pressed_0x00_starts_the_window() {
        let mut r = RunLatches::new(0);
        r.on_state(0, STATE_SLEEPING, None, true);
        r.on_state(65_000, STATE_BOOT, None, true);
        r.wake_sent();
        r.controller_rebooted(67_000);
        assert_eq!(r.min_off_end_ms(), 67_000 + MIN_OFF_MS);
        assert_eq!(r.start(67_000, true, true), Start::Hold);
    }

    fn fe(outcome: RunOutcome) -> Option<RunCommand> {
        Some(RunCommand {
            op: RunOp::Enable,
            ..fs(outcome, false).expect("a run command")
        })
    }

    /// Change `m2-pause-across-restart` D7: after a wake, a 0x00 reading does not show whether
    /// the relay closes. `rc`: `$FE` accepted, or `None` for `$SB` and a console `$FE`.
    #[test]
    fn unseen_closure_counts_as_charging_for_a_pause_and_a_sleep() {
        for rc in [fe(RunOutcome::Accepted), None] {
            let woken = || {
                let mut r = RunLatches::new(0);
                r.on_state(1000, STATE_SLEEPING, None, true);
                r.wake_sent();
                r.on_state(40_000, STATE_BOOT, rc, true);
                r
            };
            let mut r = woken();
            r.pause_sent(44_900, Some(STATE_BOOT));
            assert_eq!(r.min_off_end_ms(), 44_900 + MIN_OFF_MS, "$FS, {rc:?}");
            let mut r = woken();
            r.on_state(44_900, STATE_SLEEPING, rc, true);
            assert_eq!(r.min_off_end_ms(), 44_900 + MIN_OFF_MS, "0xFE, {rc:?}");
            // The sleep was the outcome: a `$FS` to it does not restart the window.
            r.pause_sent(50_000, Some(STATE_SLEEPING));
            assert_eq!(r.min_off_end_ms(), 44_900 + MIN_OFF_MS, "asleep, {rc:?}");
        }
    }

    /// A `$SB` to a controller last read in 0xFE, which a press may have woken unseen: a `$FS`
    /// before the next reading starts the window.
    #[test]
    fn pause_right_after_a_boot_lock_release_from_0xfe_starts_the_window() {
        let mut r = RunLatches::new(0);
        r.on_state(1000, STATE_SLEEPING, None, true);
        r.wake_sent();
        r.pause_sent(40_000, Some(STATE_SLEEPING));
        assert_eq!(r.min_off_end_ms(), 40_000 + MIN_OFF_MS);
    }

    /// P10: only the first 0x00 reading after a `$SB` starts the window.
    #[test]
    fn repeated_0x00_readings_after_a_boot_lock_release_do_not_restart_the_window() {
        let mut r = RunLatches::new(0);
        r.on_state(0, STATE_BOOT, None, true);
        r.wake_sent();
        for now_ms in (40_000..=70_000).step_by(5000) {
            r.on_state(now_ms, STATE_BOOT, None, true);
            assert_eq!(r.min_off_end_ms(), 40_000 + MIN_OFF_MS);
        }
        assert_eq!(r.start(70_000, true, true), Start::Unlock);
    }

    #[test]
    fn unseen_closure_ends_at_a_reboot() {
        let mut r = RunLatches::new(0);
        r.on_state(1000, STATE_SLEEPING, None, true);
        r.wake_sent();
        r.on_state(40_000, STATE_BOOT, fe(RunOutcome::Accepted), true);
        // The relay may have closed: the reboot starts the window.
        r.controller_rebooted(43_000);
        assert_eq!(r.min_off_end_ms(), 43_000 + MIN_OFF_MS);
        // The new boot's 0x00 is not the wake's: a `$FS` to it opens nothing.
        r.on_state(43_100, STATE_BOOT, None, true);
        r.pause_sent(44_000, Some(STATE_BOOT));
        assert_eq!(r.min_off_end_ms(), 43_000 + MIN_OFF_MS);
    }

    /// A reading taken while the `$FE` is pending may predate the wake: it settles nothing,
    /// whatever it shows. One after the answer does, unless it is 0x00.
    #[test]
    fn readings_before_the_wake_reply_do_not_end_an_unseen_closure() {
        for early in [STATE_BOOT, STATE_SLEEPING] {
            let mut r = RunLatches::new(0);
            r.on_state(1000, STATE_SLEEPING, None, true);
            r.wake_sent();
            r.on_state(40_000, early, fe(RunOutcome::Pending), true);
            r.on_state(40_100, STATE_BOOT, fe(RunOutcome::Accepted), true);
            r.pause_sent(44_900, Some(STATE_BOOT));
            assert_eq!(r.min_off_end_ms(), 44_900 + MIN_OFF_MS, "{early:#04x}");
        }
    }

    /// A fault does not show the outcome (review of D7, hole b); states A to C do.
    #[test]
    fn only_an_awake_state_or_a_sleep_ends_an_unseen_closure() {
        for (state, ends) in [(0x06, false), (0x01, true), (0x03, true)] {
            let mut r = RunLatches::new(0);
            r.on_state(1000, STATE_SLEEPING, None, true);
            r.wake_sent();
            r.on_state(40_000, state, fe(RunOutcome::Accepted), true);
            r.pause_sent(44_900, Some(STATE_BOOT));
            let from = if ends { 0 } else { 44_900 };
            assert_eq!(r.min_off_end_ms(), from + MIN_OFF_MS, "{state:#04x}");
        }
    }

    /// The controller ends a fault by itself and may close the relay unseen: a `$FS` or a sleep
    /// after it starts the window, 0x00 readings do not, and state A to C ends the watch.
    #[test]
    fn a_fault_is_watched_like_a_wake() {
        for zeros in [0, 1, 5] {
            let recovered = || {
                let mut r = charging();
                r.on_state(40_000, 0x06, None, true);
                for i in 0..zeros {
                    r.on_state(41_000 + i, STATE_BOOT, None, true);
                }
                assert_eq!(r.min_off_end_ms(), MIN_OFF_MS, "{zeros} readings of 0x00");
                r
            };
            let mut r = recovered();
            r.pause_sent(45_000, Some(STATE_BOOT));
            assert_eq!(r.min_off_end_ms(), 45_000 + MIN_OFF_MS, "$FS, {zeros}");
            let mut r = recovered();
            r.on_state(45_000, STATE_SLEEPING, None, true);
            assert_eq!(r.min_off_end_ms(), 45_000 + MIN_OFF_MS, "0xFE, {zeros}");
            let mut r = recovered();
            r.on_state(44_000, 0x01, None, true);
            r.pause_sent(45_000, Some(STATE_BOOT));
            assert_eq!(r.min_off_end_ms(), MIN_OFF_MS, "0x01 seen, {zeros}");
        }
    }

    /// 0x00 read after 0xFE, with no wake of Nova's: the button or the delay timer woke the
    /// controller. A reboot reads the same until its notice, which ends the watch: the pause
    /// re-sent then does not restart the window.
    #[test]
    fn a_local_wake_is_watched_until_a_reboot_notice() {
        let woken = || {
            let mut r = RunLatches::new(0);
            r.on_state(1000, STATE_SLEEPING, None, true);
            for now_ms in (40_000..=60_000).step_by(5000) {
                r.on_state(now_ms, STATE_BOOT, None, true);
            }
            assert_eq!(r.min_off_end_ms(), MIN_OFF_MS, "0x00 starts nothing");
            r
        };
        let mut r = woken();
        r.pause_sent(61_000, Some(STATE_BOOT));
        assert_eq!(r.min_off_end_ms(), 61_000 + MIN_OFF_MS);
        let mut r = woken();
        r.on_state(61_000, STATE_SLEEPING, None, true);
        assert_eq!(r.min_off_end_ms(), 61_000 + MIN_OFF_MS);
        let mut r = woken();
        r.controller_rebooted(60_500);
        let before = r.min_off_end_ms();
        r.pause_sent(61_000, Some(STATE_BOOT));
        assert_eq!(r.min_off_end_ms(), before);
    }

    /// The latest run command of Nova's is a refused `$FE`; a console `$FE` then wakes the
    /// controller, unseen. The old refusal says nothing of that wake.
    #[test]
    fn a_console_wake_is_watched_after_a_refused_enable() {
        let mut r = RunLatches::new(0);
        r.on_state(1000, STATE_SLEEPING, None, true);
        r.enable_sent();
        r.on_state(40_000, STATE_SLEEPING, fe(RunOutcome::Refused), true);
        assert_eq!(r.min_off_end_ms(), MIN_OFF_MS, "refused");
        r.enable_sent();
        r.console_wake_sent();
        r.console_exchange_ended();
        r.on_state(50_000, STATE_SLEEPING, fe(RunOutcome::Refused), true);
        assert_eq!(r.min_off_end_ms(), 50_000 + MIN_OFF_MS, "console");
    }

    /// A flag that stays set moves the start by 3 s at most. A new `$FE` starts the off time
    /// again by the watch on the wake, once; a link cut and a controller reboot, by a new row.
    #[test]
    fn asleep_with_the_relay_closed_starts_the_window_for_3_s() {
        let mut r = RunLatches::new(0);
        let read = |r: &mut RunLatches, now_ms, closed| {
            r.on_state(now_ms, STATE_SLEEPING, None, true);
            r.asleep_with_the_relay(now_ms, closed);
            r.min_off_end_ms() - MIN_OFF_MS
        };
        assert_eq!(read(&mut r, 40_000, false), 0);
        assert_eq!(read(&mut r, 41_000, true), 41_000);
        assert_eq!(read(&mut r, 44_000, true), 44_000);
        for now_ms in (44_001..200_000).step_by(1777) {
            assert_eq!(read(&mut r, now_ms, true), 44_000, "stuck at {now_ms}");
        }
        r.enable_sent();
        assert_eq!(read(&mut r, 201_000, true), 201_000, "the watch on a wake");
        assert_eq!(read(&mut r, 210_000, true), 201_000);
        // Seen open, then a sleep from a new closure.
        assert_eq!(read(&mut r, 215_000, false), 201_000);
        assert_eq!(read(&mut r, 240_000, true), 240_000);
        for (at_ms, event) in [
            (300_000, RunLatches::link_cut as fn(&mut RunLatches)),
            (400_000, |r| r.controller_rebooted(0)),
        ] {
            event(&mut r);
            assert_eq!(read(&mut r, at_ms, true), at_ms);
            for later_ms in (3001..90_000).step_by(1777) {
                assert_eq!(read(&mut r, at_ms + later_ms, true), at_ms, "stuck");
            }
        }
    }

    /// 0xFE read before and after a wake (review of D7, hole a): it starts the window once if
    /// a `$FE` may have woken the controller.
    #[test]
    fn asleep_before_and_after_a_wake_starts_the_window_once() {
        let asleep = || {
            let mut r = RunLatches::new(0);
            r.on_state(1000, STATE_SLEEPING, None, true);
            r.enable_sent();
            r
        };
        for (rc, from) in [
            (fe(RunOutcome::Accepted), 40_000),
            (fe(RunOutcome::Unconfirmed), 40_000),
            (fe(RunOutcome::Refused), 0),
            // It may predate the wake: the next reading counts.
            (fe(RunOutcome::Pending), 45_000),
        ] {
            let mut r = asleep();
            r.on_state(40_000, STATE_SLEEPING, rc, true);
            r.on_state(45_000, STATE_SLEEPING, None, true);
            r.on_state(50_000, STATE_SLEEPING, None, true);
            assert_eq!(r.min_off_end_ms(), from + MIN_OFF_MS, "{rc:?}");
        }
        // `$SB`: it wakes no sleeping controller.
        let mut r = RunLatches::new(0);
        r.on_state(1000, STATE_SLEEPING, None, true);
        r.wake_sent();
        r.on_state(40_000, STATE_SLEEPING, None, true);
        assert_eq!(r.min_off_end_ms(), MIN_OFF_MS);
        // A console `$FE`, once its exchange ended: a reading during it may predate the wake.
        let mut r = asleep();
        r.console_wake_sent();
        r.on_state(39_000, STATE_SLEEPING, None, true);
        assert_eq!(r.min_off_end_ms(), MIN_OFF_MS);
        r.console_exchange_ended();
        r.on_state(40_000, STATE_SLEEPING, None, true);
        assert_eq!(r.min_off_end_ms(), 40_000 + MIN_OFF_MS);
        // A `$FS` does not end the watch: it may be lost, and the controller sleep later.
        for outcome in [RunOutcome::Pending, RunOutcome::Unconfirmed] {
            let mut r = asleep();
            r.pause_sent(40_000, Some(STATE_SLEEPING));
            r.on_state(41_000, STATE_SLEEPING, fs(outcome, false), true);
            assert_eq!(r.min_off_end_ms(), 41_000 + MIN_OFF_MS, "{outcome:?}");
        }
    }

    #[test]
    fn accepted_wake_stays_resuming_until_the_next_reading() {
        let mut r = charging();
        r.resume_answered(true);
        assert!(r.wake_reply_pending());
        r.on_state(10, STATE_SLEEPING, None, true);
        assert!(!r.wake_reply_pending());
        assert!(
            r.external_stop,
            "still asleep after the answer: only a resume ends it"
        );
        let mut r = charging();
        r.resume_answered(false);
        assert!(!r.wake_reply_pending(), "refused: nothing pending");
        r.on_state(10, 0x03, None, true);
        assert!(!r.external_stop, "woke after all");
    }

    /// Debug-console D6: a wake read while a console `$FE` may explain it (during its
    /// exchange, or as the first reading after it) is not a local resume; the reading after
    /// that is judged as usual again.
    #[test]
    fn console_wake_is_not_a_local_resume() {
        let accepted_then_active = fs(RunOutcome::Accepted, true);
        for read_during_exchange in [false, true] {
            let mut r = charging();
            r.pause();
            r.on_state(10, STATE_SLEEPING, fs(RunOutcome::Accepted, false), false);
            r.console_wake_sent();
            if !read_during_exchange {
                r.console_exchange_ended();
            }
            r.on_state(20, 0x01, accepted_then_active, false);
            assert!(r.user_pause(), "during: {read_during_exchange}");
        }
        // The claim ends with the first reading after the exchange: a later local wake
        // ends the pause.
        let mut r = charging();
        r.pause();
        r.on_state(10, STATE_SLEEPING, fs(RunOutcome::Accepted, false), false);
        r.console_wake_sent();
        r.console_exchange_ended();
        r.on_state(20, STATE_SLEEPING, fs(RunOutcome::Accepted, false), false);
        r.on_state(30, 0x01, accepted_then_active, false);
        assert!(!r.user_pause());
    }

    #[test]
    fn user_pause_after_a_local_wake_is_kept() {
        let accepted_then_active = fs(RunOutcome::Accepted, true);
        let mut r = charging();
        r.on_state(10, STATE_SLEEPING, fs(RunOutcome::Accepted, false), false);
        r.on_state(20, 0x03, accepted_then_active, false);
        r.pause();
        // Later readings of the same active state (e.g. after a link cut) are not a wake.
        r.on_state(30, 0x03, accepted_then_active, false);
        assert!(
            r.user_pause(),
            "regression: proptest seed of the 6.6 verification"
        );
        // The wake itself still ends a pause taken before it.
        r.on_state(40, STATE_SLEEPING, fs(RunOutcome::Accepted, false), false);
        r.on_state(50, 0x03, accepted_then_active, false);
        assert!(!r.user_pause());
    }

    #[test]
    fn sleep_reported_while_down_is_external_unless_the_own_pause_is_unsettled() {
        for (rc, external) in [
            (None, true),
            (fs(RunOutcome::Accepted, false), true),
            (fs(RunOutcome::Refused, false), true),
            (fs(RunOutcome::Pending, false), false),
            (fs(RunOutcome::Unconfirmed, false), false),
            (fs(RunOutcome::Unconfirmed, true), true),
        ] {
            let mut r = RunLatches::new(0);
            r.on_state(10, STATE_SLEEPING, rc, true);
            r.resume();
            r.sleep_reported_while_down(rc);
            assert_eq!(r.external_stop, external, "{rc:?}");
            assert_eq!(r.user_resume(), !external, "{rc:?}");
        }
    }

    /// Safety review of the Off → Normal change: a resume that ended an external stop and
    /// is dropped before its `$FE` got a final answer leaves the stop latched; once the
    /// `$FE` is answered, or the controller is seen active, it does not.
    #[test]
    fn dropped_resume_latches_the_external_stop_again() {
        let asleep = || {
            let mut r = RunLatches::new(0);
            r.on_state(10, STATE_SLEEPING, None, true);
            assert!(r.external_stop);
            r.resume();
            assert!(!r.external_stop && r.user_resume());
            r
        };
        let mut r = asleep();
        r.cancel_resume();
        assert!(r.external_stop, "closing gate or Off");
        let mut r = asleep();
        r.pause();
        assert!(r.external_stop && r.user_pause(), "pause");
        let mut r = asleep();
        r.wake_sent();
        r.cancel_resume();
        assert!(r.external_stop, "`$SB` alone wakes no sleeping controller");
        // `$FE` taken with no final answer (in flight, timed out, bare `$NK`): change
        // `m2-cancelled-wake-keeps-external-stop`.
        let mut r = asleep();
        r.wake_sent();
        r.cancel_resume();
        assert!(
            r.external_stop,
            "`$FE` unanswered: a dropped decision latches it"
        );
        r.pause_accepted_while_sleeping();
        assert!(
            !r.nova_paused,
            "the gate's `$FS` does not make the sleep Nova's"
        );
        let mut r = asleep();
        r.wake_sent();
        r.pause();
        assert!(
            r.external_stop && r.user_pause(),
            "pause over an unanswered `$FE`"
        );
        // The unanswered `$FE` did wake the controller: the next reading ends the stop.
        let mut r = asleep();
        r.wake_sent();
        r.cancel_resume();
        r.on_state(20, 0x03, None, true);
        assert!(!r.external_stop, "seen active after the cancel");
        // A final answer settles the decision: the next reading decides.
        for accepted in [true, false] {
            let mut r = asleep();
            r.wake_sent();
            r.resume_answered(accepted);
            assert!(
                !r.external_stop,
                "answered {accepted}: no latch on the answer"
            );
            r.on_state(20, STATE_SLEEPING, None, true);
            assert!(r.external_stop, "answered {accepted}, still asleep");
        }
        let mut r = asleep();
        r.on_state(20, 0x03, None, true);
        r.cancel_resume();
        assert!(!r.external_stop, "seen active");
        // Nothing to restore when no stop was ended.
        let mut r = RunLatches::new(0);
        r.resume();
        r.cancel_resume();
        assert!(!r.external_stop);
    }

    #[test]
    fn unlock_inside_the_window_is_hold() {
        let r = RunLatches::new(0);
        assert_eq!(r.start(MIN_OFF_MS - 1, true, true), Start::Hold);
        assert_eq!(r.start(MIN_OFF_MS, true, true), Start::Unlock);
    }
}
