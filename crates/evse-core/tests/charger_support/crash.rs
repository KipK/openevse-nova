//! Oracles across a Nova crash and for the relay (change `m2-pause-across-restart`, task 1.2:
//! P6, P7, P9), switched on by [`ChargerHarness::judge_crashes`]. They use the fake
//! controller's transitions, the lines that reached Nova and the commands accepted, never the
//! core's latches.
//!
//! P9 asks for one off time only if a line or a frame told this Nova run of the relay closure.
//! [`ChargerHarness::judge_opening`] says so for one opening, or names the accepted limit
//! (design D7, "What remains") that excuses it. What a case reached is in [`Crashes::hits`].
use std::collections::BTreeSet;

use super::{ChargerHarness, RunFrame};
use crate::link_support::{Cause, FrontButton};
use evse_core::charger::{Mode, MIN_OFF_MS};
use rapi::link::Health;

const VFLAG_RELAY_CLOSED: u16 = 0x0040;
/// `Sleep()` leaves the relay closed this long at most (design D7).
const SLEEP_RELAY_MAX_MS: u64 = 3_000;

const FAULT_READ: &str = "opening: only the fault read";
const LOCAL_WAKE_READ: &str = "opening: only the 0x00 of a local wake read";

/// Accepted limits of P9 (design D7, "What remains").
pub const BOTH_LOST: &str = "excluded: closure and sleep both unreported";
pub const REBOOT: &str = "excluded: reboot after a fault or a local wake";
pub const FLAG_BOUND: &str = "excluded: relay flag, 3 s bound";
pub const PREVIOUS_RUN: &str = "excluded: wake of the previous run";
/// P6: the controller was woken and slept by itself, and every reading of Nova says 0xFE.
pub const UNSEEN_STOP: &str = "excluded: stop with no reading other than 0xFE since the wake";
/// P6: the report of the sleep was lost and Nova's `$FS` came before the next reading, which
/// then shows the sleep that Nova asked for (`m1-charge-control` D5 "Attribution").
pub const STOP_BEFORE_PAUSE: &str = "excluded: stop unreported when Nova's $FS came";
/// P6: the report of the sleep was lost and the controller rebooted awake before the next
/// reading. The sleep was RAM state (design A21): no stop is left.
pub const STOP_BEFORE_REBOOT: &str = "excluded: stop unreported when the controller rebooted";

/// P6 (design R8): Nova's `$FE` gets no answer, no reading shows the controller awake, and a
/// press or its delay timer puts it to sleep before the reply timeout.
pub const STOP_DURING_WAKE: &str = "excluded: stop while Nova's $FE waits for a lost answer";
/// P9 (design R8, third case): the relay closed by that `$FE` opened before the reply timeout
/// and no reading came since, so Nova sends the `$FE` again at that timeout.
pub const WAKE_SENT_AGAIN: &str = "excluded: $FE sent again after an unreported charge";

/// What happens to the controller while Nova is down.
#[derive(Clone, Copy, Debug)]
pub enum Blind {
    Nothing,
    /// The delay timer, or a press where it acts on the controller.
    Wake,
    /// Two presses, only where they act on the controller (design A20).
    WakeAndStop,
    /// With the boot lock; `timer`: the delay timer is on, so the controller sleeps, and
    /// whether it is valid.
    Reboot {
        timer: Option<bool>,
    },
}

/// A state reading that reached Nova.
#[derive(Clone, Copy, Debug)]
struct Reading {
    at_ms: u64,
    /// Transitions of the controller before it.
    after: usize,
    /// Transitions before the state it shows: fewer for an `$AT` that comes late.
    shows: usize,
    /// Frames of Nova's sent before it.
    sent: usize,
    state: u8,
    /// A 0xFE that shows the relay closed: when the row of such readings began.
    closed_since_ms: Option<u64>,
}

/// A stop in force at the crash that is not Nova's gate pause.
#[derive(Clone, Copy, Debug)]
struct Carried {
    resumes_from: usize,
    transitions_from: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Crashes {
    /// Of the current Nova run, in wire order.
    readings: Vec<Reading>,
    /// The link went down, or a `$AB` came, since the last reading: the next one that shows the
    /// relay closed begins a new row.
    row_ended: bool,
    was_down: bool,
    /// Transitions before each `$FE` and `$SB` of the current run.
    wakes: Vec<usize>,
    carried: Option<Carried>,
    /// What this case reached.
    pub hits: BTreeSet<&'static str>,
}

impl Reading {
    /// It shows a state between the transitions `from` (`None`: any) and `to`.
    fn shows_between(&self, from: Option<usize>, to: usize) -> bool {
        from.is_none_or(|from| self.shows > from) && self.shows <= to
    }
}

impl ChargerHarness {
    pub fn judge_crashes(&mut self) {
        self.crashes = Some(Crashes::default());
    }

    fn hit(&mut self, what: &'static str) {
        if let Some(c) = self.crashes.as_mut() {
            c.hits.insert(what);
        }
    }

    /// Nova crashes now and starts again `before_ms + after_ms` later, `event` in between. The
    /// new run gets the stored settings, and the hint only if the pause was offered at the
    /// crash, as the hand-over note does. `off_not_stored`: mode Off was accepted but the crash
    /// came before it was stored. Returns whether the pause was offered.
    pub fn crash_nova_blind(
        &mut self,
        before_ms: u64,
        event: Blind,
        after_ms: u64,
        off_not_stored: bool,
    ) -> bool {
        let offered = self.ch.own_pause_to_hand_over();
        let mut settings = self.ch.settings();
        if off_not_stored {
            settings.mode = Mode::Normal;
        }
        let stopped = self.not_only_novas_pause();
        let transitions_from = self.ctl.transitions.len();
        self.wait_without_nova(before_ms);
        self.blind_event(event);
        self.wait_without_nova(after_ms);
        let moved = self.ctl.transitions.len() > transitions_from;
        let asleep = self.ctl.state == 0xFE;
        // A sleep entered while Nova is down is nobody's but the controller's or a user's.
        let carried = asleep && (moved || stopped);
        self.note_crash(offered, carried, moved, asleep);
        // A decision whose `$FE` was not answered dies with the run that took it.
        self.pending_stop_resumes = 0;
        if let Some(c) = self.crashes.as_mut() {
            c.readings.clear();
            c.wakes.clear();
            c.carried = carried.then_some(Carried {
                resumes_from: self.stop_resumes.len(),
                transitions_from: self.ctl.transitions.len(),
            });
        }
        if offered {
            self.restart_nova_handover(settings, self.now);
        } else {
            self.restart_nova(settings);
        }
        offered
    }

    fn note_crash(&mut self, offered: bool, carried: bool, moved: bool, asleep: bool) {
        self.hit(match (offered, carried, moved, asleep) {
            (true, false, false, _) => "crash: pause offered, nothing while down",
            (true, true, _, _) => "crash: pause offered, then a stop while down",
            (true, false, true, _) => "crash: pause offered, awake at the start",
            (false, true, _, _) => "crash: stopped by a user or the controller",
            (false, false, _, true) => "crash: Nova's pause, not offered",
            (false, false, _, false) => "crash: awake",
        });
        if offered && self.ctl.button == FrontButton::Absent {
            self.hit("crash: pause offered, no button");
        }
    }

    fn wait_without_nova(&mut self, ms: u64) {
        let end = self.now.saturating_add(ms).min(super::CLOCK_END_MS);
        while self.now < end {
            let next = self.ctl.next_event_ms().unwrap_or(end);
            self.now = next.max(self.now + 1).min(end);
            self.ctl.tick(self.now);
        }
        self.ctl.lose_pending_reports();
    }

    fn blind_event(&mut self, event: Blind) {
        let button_local = self.button_is_local();
        match event {
            Blind::Nothing => {}
            Blind::Wake => {
                let cause = if button_local {
                    Cause::Button
                } else {
                    Cause::Own
                };
                self.ctl.wake_locally(self.now, cause);
            }
            Blind::WakeAndStop => {
                if button_local && !self.ctl.boot_locked && self.ctl.state == 0xFE {
                    for _ in 0..2 {
                        let _lost = self.ctl.press_button(self.now, false);
                    }
                }
            }
            Blind::Reboot { timer } => {
                self.ctl.boot_lock_enabled = true;
                self.ctl.delay_timer_valid = timer == Some(true);
                let _lost = self.ctl.boot(self.now, timer.is_some());
            }
        }
    }

    pub fn button_is_novas(&self) -> bool {
        self.ctl.ge_flags & super::GE_BUTTON_DISABLED != 0
    }

    /// A press acts on the controller.
    pub fn button_is_local(&self) -> bool {
        self.ctl.button != FrontButton::Absent && !self.button_is_novas()
    }

    /// Ground truth: mode Off, a user pause or an external stop is in force, one from before the
    /// latest crash included.
    fn not_only_novas_pause(&self) -> bool {
        self.mode_off
            || self.user_pause_truth().is_some()
            || self.external_stop_held()
            || self.carried_stop_held()
    }

    /// The stop in force at the latest crash still is: no resume and no wake of the controller
    /// since. Before this run's first reading, a reboot into an awake controller ends it too,
    /// as a power cut does, and so does a press under the boot lock: it leaves 0x00, and
    /// nothing tells Nova of the sleep that the user ended.
    fn carried_stop_held(&self) -> bool {
        let Some(c) = self.crashes.as_ref().and_then(|c| c.carried) else {
            return false;
        };
        let transitions = &self.ctl.transitions;
        let unread = |i: usize| self.first_seen_state.is_none() || i < self.first_seen_transition;
        let woken = (c.transitions_from..transitions.len()).any(|i| {
            let boots_awake = transitions[i].cause == Cause::Boot
                && transitions
                    .get(i + 1)
                    .is_none_or(|t| t.cause != Cause::DelayTimer);
            let pressed = transitions[i].cause == Cause::Button && transitions[i].to == 0x00;
            matches!(transitions[i].to, 0x01..=0x03) || ((boots_awake || pressed) && unread(i))
        });
        self.stop_resumes.len() <= c.resumes_from && !woken
    }

    /// After each exchange: a pause is offered only where no press can have made it, and an offered
    /// pause is only Nova's. Not "and the boot lock is released": a reboot not read yet leaves the
    /// offer, and the takeover judges it.
    pub(super) fn check_offer(&mut self) {
        // Its `debug_assert` on the latches holds after every input, whatever the test.
        let offered = self.ch.own_pause_to_hand_over();
        assert!(
            !offered || self.no_press_acts(),
            "pause offered at {} with {:?}",
            self.now,
            self.ctl.button
        );
        let down = self.health() == Health::Down;
        let Some(c) = self.crashes.as_mut() else {
            return;
        };
        c.row_ended |= down && !c.was_down;
        c.was_down = down;
        if !offered {
            return;
        }
        assert!(
            !self.not_only_novas_pause(),
            "pause offered at {}: off {}, user pause {:?}, external stop {}, from before the \
             crash {}",
            self.now,
            self.mode_off,
            self.user_pause_truth(),
            self.external_stop_held(),
            self.carried_stop_held()
        );
        self.note_unseen_stop();
    }

    /// Notes the state readings of the lines in `bytes`; `gs`: the `$OK` among them answers a
    /// `$GS`.
    pub(super) fn note_readings(&mut self, bytes: &[u8], gs: bool) {
        let (at_ms, sent) = (self.now, self.sent.len());
        let transitions = &self.ctl.transitions;
        let after = transitions.len();
        let Some(c) = self.crashes.as_mut() else {
            return;
        };
        for line in bytes.split(|b| *b == b'\r') {
            let line = String::from_utf8_lossy(line);
            let body = line.trim_start().split('^').next().unwrap_or_default();
            // `$AT ss pp amps vvvv`, `$OK ss elapsed pp vvvv`.
            let tokens: Vec<&str> = body.split(' ').collect();
            let reading = match tokens[..] {
                ["$AB", ..] => {
                    c.row_ended = true;
                    continue;
                }
                ["$AT", state, _, _, vflags] => (state, vflags),
                ["$OK", state, _, _, vflags, ..] if gs => (state, vflags),
                _ => continue,
            };
            let (Ok(state), Ok(vflags)) = (
                u8::from_str_radix(reading.0, 16),
                u16::from_str_radix(reading.1, 16),
            ) else {
                continue;
            };
            let shows = (1..=after)
                .rev()
                .find(|n| transitions[n - 1].to == state)
                .unwrap_or(0);
            let closed = state == 0xFE && vflags & VFLAG_RELAY_CLOSED != 0;
            let row_ended = std::mem::take(&mut c.row_ended);
            let row = c.readings.last().filter(|_| !row_ended);
            let since_ms = row.and_then(|r| r.closed_since_ms).unwrap_or(at_ms);
            c.readings.push(Reading {
                at_ms,
                after,
                shows,
                sent,
                state,
                closed_since_ms: closed.then_some(since_ms),
            });
        }
    }

    /// What told this Nova run that the relay had closed before the opening `i` (a transition
    /// from 0x03 into sleeping, or a reboot), or the accepted limit that applies.
    fn judge_opening(&self, i: usize) -> Result<&'static str, &'static str> {
        let Some(c) = self.crashes.as_ref() else {
            return Err(BOTH_LOST);
        };
        let transitions = &self.ctl.transitions;
        let closing = transitions[..i].iter().rposition(|t| t.to == 0x03);
        // The relay was open, or the controller asleep, from this transition on.
        let open_from = closing.and_then(|c| {
            transitions[..c]
                .iter()
                .rposition(|t| t.from == 0x03 || t.to == 0xFE)
        });
        let heard = |r: &Reading| r.shows_between(open_from, i);
        let read = |states: fn(u8) -> bool| c.readings.iter().any(|r| heard(r) && states(r.state));
        let local_wake_read = c
            .readings
            .windows(2)
            .any(|w| w[0].state == 0xFE && w[1].state == 0x00 && heard(&w[1]));
        let by_nova = closing.is_some_and(|c| transitions[c].cause == Cause::Nova);
        let own_wake = by_nova
            && c.wakes
                .iter()
                .any(|w| open_from.is_none_or(|k| *w > k) && *w <= i);
        let fault = |s: u8| matches!(s, 0x04..=0x11);

        if transitions[i].cause == Cause::Boot {
            let last = c.readings.iter().rev().find(|r| r.after <= i);
            return if last.is_some_and(|r| r.state == 0x03) {
                Ok("opening: closure read")
            } else if own_wake {
                Ok("opening: only Nova's own wake known")
            } else if by_nova {
                Err(PREVIOUS_RUN)
            } else if read(fault) || local_wake_read {
                Err(REBOOT)
            } else {
                Err(BOTH_LOST)
            };
        }
        if read(|s| matches!(s, 0x01..=0x03)) {
            return Ok("opening: closure read");
        }
        if own_wake {
            return Ok(if read(|s| s != 0xFE) {
                "opening: only Nova's own wake known"
            } else {
                "opening: Nova's own wake, 0xFE read before and after"
            });
        }
        if read(fault) {
            return Ok(FAULT_READ);
        }
        if local_wake_read {
            return Ok(LOCAL_WAKE_READ);
        }
        let mut shown = c
            .readings
            .iter()
            .filter(|r| r.after > i)
            .filter_map(|r| Some(r.at_ms - r.closed_since_ms?))
            .peekable();
        if shown.peek().is_none() {
            Err(if by_nova { PREVIOUS_RUN } else { BOTH_LOST })
        } else if shown.any(|row_ms| row_ms <= SLEEP_RELAY_MAX_MS) {
            Ok("opening: only the relay flag of the sleep read")
        } else {
            Err(FLAG_BOUND)
        }
    }

    /// A reading after the opening `i` showed the relay still closed: alone, it starts the off
    /// time.
    fn flag_read(&self, i: usize) -> bool {
        self.crashes.as_ref().is_some_and(|c| {
            c.readings
                .iter()
                .any(|r| r.after > i && r.closed_since_ms.is_some())
        })
    }

    /// The `$FE` about to be sent repeats one whose answer was lost and that closed the relay:
    /// it opened again (`i`) before the reply timeout, and nothing was read since.
    fn sent_again(&self, i: usize) -> bool {
        let transitions = &self.ctl.transitions;
        let (Some(c), Some(f)) = (self.crashes.as_ref(), self.run_frames.last()) else {
            return false;
        };
        let timeout_ms = u64::from(self.ch.link().config().reply_timeout_ms);
        let timeout_at_ms = self.sent[f.sent_idx].at_ms.saturating_add(timeout_ms);
        let closing = transitions[..i].iter().rposition(|t| t.to == 0x03);
        !f.fs
            && !f.answered
            && closing
                .is_some_and(|k| f.transitions_before <= k && transitions[k].cause == Cause::Nova)
            && transitions[i].at_ms < timeout_at_ms
            && self.now == timeout_at_ms
            && c.readings.iter().all(|r| r.after <= i)
    }

    /// Nova's `$FE` or `$SB` is about to reach the controller; `closes`: it may close the relay.
    pub(super) fn check_wake_after_crashes(&mut self, body: &str, closes: bool) {
        if self.crashes.is_none() {
            return;
        }
        assert!(
            body != "FE" || self.now >= self.nova_start_ms.saturating_add(MIN_OFF_MS),
            "$FE at {} within the minimum off time of the start at {}",
            self.now,
            self.nova_start_ms
        );
        assert!(
            !self.carried_stop_held(),
            "{body} at {} ends a stop from before the crash without a resume",
            self.now
        );
        if self.cov.handover_applied && body == "FE" {
            self.hit("$FE after a takeover");
        }
        self.note_unseen_stop();
        if closes {
            let run = self.run_transitions_from;
            for i in run..self.ctl.transitions.len() {
                let t = self.ctl.transitions[i];
                let opens =
                    t.from == 0x03 && (t.to == 0xFE || (t.to == 0x00 && t.cause == Cause::Boot));
                if !opens {
                    continue;
                }
                let late = self.now >= t.at_ms.saturating_add(MIN_OFF_MS);
                match self.judge_opening(i) {
                    Ok(_) if !late && body == "FE" && self.sent_again(i) => {
                        self.hit(WAKE_SENT_AGAIN);
                    }
                    Ok(told_by) => {
                        assert!(
                            late,
                            "{body} at {} within the minimum off time from {} ({told_by})",
                            self.now, t.at_ms
                        );
                        self.hit(told_by);
                        if matches!(told_by, FAULT_READ | LOCAL_WAKE_READ) && !self.flag_read(i) {
                            self.hit("opening: only the fault or the 0x00 read, and no relay flag");
                        }
                    }
                    Err(limit) if !late => self.hit(limit),
                    Err(_) => {}
                }
            }
        }
        let before = self.ctl.transitions.len();
        if let Some(c) = self.crashes.as_mut() {
            c.wakes.push(before);
        }
    }

    /// Counts a stop of the controller's that no resume ended and that Nova cannot tell from a
    /// sleep of its own, where it takes it for its own.
    fn note_unseen_stop(&mut self) {
        let transitions = &self.ctl.transitions;
        let Some(i) = transitions.iter().rposition(|t| t.to == 0xFE) else {
            return;
        };
        let at_ms = transitions[i].at_ms;
        if self.stop_resumes.iter().any(|r| *r >= at_ms) {
            return;
        }
        if let Some(why) = self.stop_unseen(i) {
            self.hit(why);
        }
    }

    /// Why Nova cannot tell the controller's own sleep `i` from a sleep of its own, if so.
    pub(super) fn stop_unseen(&self, i: usize) -> Option<&'static str> {
        let c = self.crashes.as_ref()?;
        let transitions = &self.ctl.transitions;
        if transitions[i].cause == Cause::Nova || i < self.run_transitions_from {
            return None;
        }
        let read = c.readings.iter().find(|r| r.after > i && r.state == 0xFE);
        let unread = |after: usize, sent: usize| {
            after > i && read.is_none_or(|r| after <= r.after && sent < r.sent)
        };
        if self
            .run_frames
            .iter()
            .any(|f| f.fs && unread(f.transitions_before, f.sent_idx))
        {
            return Some(STOP_BEFORE_PAUSE);
        }
        let rebooted =
            |k: &usize| transitions[*k].cause == Cause::Boot && read.is_none_or(|r| *k < r.after);
        if (i + 1..transitions.len()).any(|k| rebooted(&k)) {
            return Some(STOP_BEFORE_REBOOT);
        }
        let woken = transitions[..i].iter().rposition(|t| t.from == 0xFE)?;
        let read_awake = c
            .readings
            .iter()
            .any(|r| r.shows_between(Some(woken), i) && r.state != 0xFE);
        if read_awake {
            return None;
        }
        if !c.wakes.iter().any(|w| *w >= woken && *w <= i) {
            return Some(UNSEEN_STOP);
        }
        if transitions[woken..i].iter().any(|t| t.cause == Cause::Boot) {
            return None;
        }
        let timeout_ms = u64::from(self.ch.link().config().reply_timeout_ms);
        let waits_at_the_stop = |f: &RunFrame| {
            let sent_ms = self.sent[f.sent_idx].at_ms;
            !f.fs
                && !f.answered
                && (woken..=i).contains(&f.transitions_before)
                && transitions[i].at_ms < sent_ms.saturating_add(timeout_ms)
        };
        self.run_frames
            .iter()
            .any(waits_at_the_stop)
            .then_some(STOP_DURING_WAKE)
    }

    /// The controller refused Nova's `$FE` (`$NK`): the decision is spent and the stop stays
    /// (`m1-charge-control` D4).
    pub(super) fn note_refused_wake(&mut self) {
        if self.crashes.is_some() {
            self.drop_pending_stop_resumes();
        }
    }
}
