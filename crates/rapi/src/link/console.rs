//! The debug-console exchange (change `m1-debug-console`, design D5, D6).
//!
//! Ownership: the link holds at most one console command, from [`Link::submit_console`]
//! until its outcome, and owns the only copy of it. Every request ends with exactly one
//! [`ConsoleOutcome`]: returned by `submit_console` when it ends there (refused, expired),
//! else left for [`Link::take_console_outcome`] (take-once; a newer outcome replaces an
//! untaken one, which only happens if the caller stopped taking them).
//!
//! Scheduling: the command is picked last in `poll_transmit` (synced, no link work due,
//! [`CONSOLE_GAP_MS`] after the previous console exchange ended, before `send_by_ms`), sent
//! once with the link's own sequence id and checksum. Every guard is checked at submit and
//! again at that pick, from the link's freshest state; a guard that needs a controller
//! reading older than its bound asks for one read first (`$GS`, or `$GC` for `$FE`), at most
//! once per request, and is judged only on the refreshed reading.
//!
//! A console exchange never changes the target, the run command, the snapshot or the
//! feature state. One observation: the reply to a console `$SC a V` sets the observed
//! capacity to the value the controller printed, unless a capacity reading arrived after the
//! frame was sent; when it carries no value, or is ignored, or never comes, a `$GC` is due
//! at once.
//!
//! Cancellation: an `$AB`, a detected lost reboot, the link going down or the controller
//! found unsupported ends the command `link_lost` (sent or not), except an `$FR` already
//! sent, which waits [`CONSOLE_RESTART_WAIT_MS`] for its `$AB` across all of them. A frame
//! handed out by `poll_transmit` but not written by the runtime before `send_by_ms` is taken
//! back with [`Link::console_not_sent`]: it ends `expired` and its sequence id is reused.
use super::ops::{Op, Poll};
use super::reconcile::{is_active, is_fault_state};
use super::{after, Link, Phase, TargetKind, STATE_CHARGING};
use crate::console::ConsoleCommand;
use crate::decode::{Reply, ReplyKind};
use crate::frame::{Frame, SeqId};
use crate::typed::{self, CurrentResult};

/// A command must be sent within this time of its submission (design D5; the firmware's
/// network side computes `send_by_ms` with it).
pub const CONSOLE_SEND_WINDOW_MS: u64 = 3000;
/// Minimum time between the end of a console exchange and the next console frame.
pub const CONSOLE_GAP_MS: u64 = 1000;
/// Minimum time between two console `$FS`/`$FE`/`$FD`/`$FR` frames sent.
pub const CONSOLE_RUN_SPACING_MS: u64 = 60_000;
/// An `$FR` is `ok` when the controller's `$AB` arrives within this time of its send.
pub const CONSOLE_RESTART_WAIT_MS: u64 = 10_000;
/// The first reconcile frame within this time of a restored console set's end is its
/// re-apply (design D6).
const REAPPLY_WINDOW_MS: u64 = 10_000;
/// `$GS`/`$AT` vflag `ECVF_CHARGING_ON`: relay closed (v9 `J1772EvseController.h` l.108).
const VFLAG_RELAY_CLOSED: u16 = 0x0040;
/// J1772 state D, vent required (a fault state too).
const STATE_VENT_REQUIRED: u8 = 0x04;
/// `$SC` refuses less than 6 A; a resume needs an installer maximum of at least that.
const MIN_CURRENT_MA: u32 = 6000;

/// A console command as the control task hands it to the link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleRequest {
    /// Request number, chosen by the caller; outcomes carry it.
    pub id: u32,
    pub command: ConsoleCommand,
    /// Monotonic time from which the frame must not be sent any more.
    pub send_by_ms: u64,
}

/// What the charger knows and the link needs to judge a console set, refreshed on every
/// turn (design D5). The default refuses every current and resume: no installer maximum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsoleLimits {
    /// Installer maximum in force (mA).
    pub installer_max_ma: u32,
    /// The charger's effective cap in force (the minimum of every active cap, mA), whether
    /// its target runs or pauses; 0 when there is none.
    pub permitted_ma: u32,
    /// The factory-reset latch is held.
    pub reset_latch: bool,
    /// The end of the charger's minimum off time: no `$FE` before it, whatever the path.
    pub enable_not_before_ms: u64,
}

/// Why a console command is refused for the state it would act on (design D5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleRefused {
    /// The link is not synced.
    LinkNotReady,
    /// Another console command is pending, or a factory reset holds its latch.
    Busy,
    /// The target is not fresh or heartbeat pulses are not allowed (comms-loss path).
    Stale,
    /// `$SC a V` above the installer maximum (amps rounded down), or `$FE` without an
    /// installer maximum of at least 6 A.
    AboveInstallerMax,
    /// The controller reports a fault state.
    Fault,
    /// Within [`CONSOLE_RUN_SPACING_MS`] of the previous console run-state frame sent, or
    /// (`$FE`) within the charger's minimum off time.
    TooSoon { retry_after_s: u32 },
    /// `$FE` while the controller capacity, read within the last 5 s, is unknown or above
    /// min(the current Nova last applied, the effective cap in force).
    CapacityMismatch,
    /// `$FD` or `$FR` while the controller shows state C or D or a closed relay.
    Charging,
    /// A hand-built command that does not encode (a parsed one always does).
    Invalid,
}

/// How a console command ended (design D4 `outcome`, plus the refusals at submit or pick).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConsoleResult {
    /// `$OK` with its sequence id; the reply text after `OK`.
    Ok(heapless::String<64>),
    /// `$NK` with its sequence id; the reply text after `NK`.
    Nk(heapless::String<64>),
    /// No matching reply in time, or a bare `$NK`; for `$FR`, no `$AB` within 10 s.
    Unconfirmed,
    /// The controller rebooted or the link went down before an answer.
    LinkLost,
    /// Not sent by `send_by_ms`.
    Expired,
    Refused(ConsoleRefused),
}

/// What Nova does after a console command (design D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleEffect {
    /// Reads, `$FP`, `$FB`, and every command that was not sent.
    None,
    /// Nova undoes it (current lowered back, `$FS` re-sent, the `$AB` path after `$FR`).
    Restored,
    /// Nova keeps it.
    Kept,
    /// `$FD`: Nova never touches a disabled controller.
    NotUndone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleOutcome {
    pub id: u32,
    pub result: ConsoleResult,
    pub effect: ConsoleEffect,
}

/// The console frame last handed out by `poll_transmit`, while it awaits its answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsoleSending {
    pub id: u32,
    pub seq: SeqId,
    pub send_by_ms: u64,
    pub effect: ConsoleEffect,
}

#[derive(Clone, Copy, Debug)]
struct Sent {
    seq: SeqId,
    at_ms: u64,
    /// `last_run_sent_ms` before this frame, restored if it is not written after all.
    prev_run_sent_ms: Option<u64>,
    /// [`ConsoleState::capacity_readings`] when the frame was sent.
    capacity_readings: u32,
    /// The frame is the link's command in flight (an `$FR` past its reply timeout keeps
    /// waiting for `$AB` without it).
    in_flight: bool,
}

#[derive(Clone, Debug)]
struct Active {
    request: ConsoleRequest,
    effect: ConsoleEffect,
    /// A `$GS` was sent for this request while its state reading was too old.
    status_refreshed: bool,
    /// A `$GC` was sent for this request while its capacity reading was too old.
    capacity_refreshed: bool,
    sent: Option<Sent>,
}

/// Console part of the link state.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConsoleState {
    limits: ConsoleLimits,
    active: Option<Active>,
    outcome: Option<ConsoleOutcome>,
    last_end_ms: Option<u64>,
    last_run_sent_ms: Option<u64>,
    /// A restored console set: the first reconcile frame before the time is its re-apply.
    reapply_watch: Option<(u32, u64)>,
    /// The frame last returned by `poll_transmit` re-applies this request.
    reapplied: Option<u32>,
    /// Capacity observations so far (`$AT`, `$GC`, `$GE`, `$SC` replies): a reading newer
    /// than a console frame wins over its reply, whatever the clock says.
    capacity_readings: u32,
    /// State observations so far (`$GS`, `$AT`), counted like `capacity_readings`.
    state_readings: u32,
    /// `state_readings` when the last console `$FE` that was sent ended: a reading counted
    /// after it shows what that `$FE` did.
    enable_end_readings: Option<u32>,
}

/// Result of the guards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Check {
    Pass,
    Refuse(ConsoleRefused),
    /// Read this first (at the pick only).
    Refresh(Poll),
    /// The reading is too old and its one refresh is spent or spaced: not now.
    Wait,
}

/// `$SC a V`, `$FS`, `$FE`, `$FD`, `$FR`: refused while stale or under the reset latch.
fn is_set(cmd: &ConsoleCommand) -> bool {
    matches!(
        cmd,
        ConsoleCommand::SetCurrentVolatile(_)
            | ConsoleCommand::Sleep
            | ConsoleCommand::Enable
            | ConsoleCommand::Disable
            | ConsoleCommand::Restart
    )
}

fn is_run_state(cmd: &ConsoleCommand) -> bool {
    matches!(
        cmd,
        ConsoleCommand::Sleep
            | ConsoleCommand::Enable
            | ConsoleCommand::Disable
            | ConsoleCommand::Restart
    )
}

/// Whole seconds until `end_ms`, rounded up.
fn seconds_until(now_ms: u64, end_ms: u64) -> u32 {
    u32::try_from(end_ms.saturating_sub(now_ms).div_ceil(1000)).unwrap_or(u32::MAX)
}

impl Link {
    /// The charger's inputs to the console guards; call on every turn before the link may
    /// pick a frame.
    pub fn set_console_limits(&mut self, limits: ConsoleLimits) {
        self.console.limits = limits;
    }

    /// Accept a console command, or end it at once. `Err` carries its outcome (refused,
    /// expired); after `Ok` the outcome comes from [`Link::take_console_outcome`]. A
    /// command already pending past its `send_by_ms` is expired first.
    pub fn submit_console(
        &mut self,
        now_ms: u64,
        request: ConsoleRequest,
    ) -> Result<(), ConsoleOutcome> {
        self.advance_clock(now_ms);
        self.check_timers();
        let end = |result| ConsoleOutcome {
            id: request.id,
            result,
            effect: ConsoleEffect::None,
        };
        if self.now_ms >= request.send_by_ms {
            return Err(end(ConsoleResult::Expired));
        }
        if self.console.active.is_some() {
            return Err(end(ConsoleResult::Refused(ConsoleRefused::Busy)));
        }
        if request.command.encode(SeqId::FIRST).is_err() {
            return Err(end(ConsoleResult::Refused(ConsoleRefused::Invalid)));
        }
        if let Check::Refuse(reason) = self.console_check(&request.command, None) {
            return Err(end(ConsoleResult::Refused(reason)));
        }
        self.console.active = Some(Active {
            request,
            effect: ConsoleEffect::None,
            status_refreshed: false,
            capacity_refreshed: false,
            sent: None,
        });
        Ok(())
    }

    /// The outcome of the last accepted console command, once.
    pub fn take_console_outcome(&mut self) -> Option<ConsoleOutcome> {
        self.console.outcome.take()
    }

    /// `send_by_ms` of the console frame just returned by `poll_transmit`, `None` when that
    /// frame is the link's own. The runtime writes a console frame only while `now` is
    /// before it, else calls [`Link::console_not_sent`].
    pub fn console_send_by(&self) -> Option<u64> {
        self.console_sending().map(|c| c.send_by_ms)
    }

    /// The console frame awaiting its answer, if the command in flight is one.
    pub fn console_sending(&self) -> Option<ConsoleSending> {
        if self.in_flight.is_none_or(|f| f.op != Op::Console) {
            return None;
        }
        let a = self.console.active.as_ref()?;
        let sent = a.sent?;
        Some(ConsoleSending {
            id: a.request.id,
            seq: sent.seq,
            send_by_ms: a.request.send_by_ms,
            effect: a.effect,
        })
    }

    /// The console frame just returned by `poll_transmit` was not written (its send
    /// deadline passed first): it ends `expired`, its sequence id is reused and it does not
    /// count as sent for the run-state spacing. No effect on a frame of the link's own.
    pub fn console_not_sent(&mut self, now_ms: u64) {
        self.advance_clock(now_ms);
        let Some(f) = self.in_flight.filter(|f| f.op == Op::Console) else {
            return;
        };
        self.in_flight = None;
        self.next_seq = f.seq;
        if let Some(sent) = self.console.active.as_mut().and_then(|a| a.sent.take()) {
            self.console.last_run_sent_ms = sent.prev_run_sent_ms;
        }
        self.console_end(ConsoleResult::Expired);
    }

    /// The request that the frame last returned by `poll_transmit` re-applies Nova's state
    /// against (design D6), if it does.
    pub fn console_reapplied(&self) -> Option<u32> {
        self.console.reapplied
    }

    // ---- crate-internal hooks ---------------------------------------------------------

    pub(super) fn console_note_capacity(&mut self) {
        self.console.capacity_readings = self.console.capacity_readings.wrapping_add(1);
    }

    pub(super) fn console_note_state(&mut self) {
        self.console.state_readings = self.console.state_readings.wrapping_add(1);
    }

    /// Timers: a command not sent by its deadline expires, an `$FR` without `$AB` in time
    /// is unconfirmed.
    pub(super) fn console_timers(&mut self) {
        let Some(a) = self.console.active.as_ref() else {
            return;
        };
        match a.sent {
            None if self.now_ms >= a.request.send_by_ms => {
                self.console_end(ConsoleResult::Expired);
            }
            Some(s) if !s.in_flight && self.now_ms >= after(s.at_ms, CONSOLE_RESTART_WAIT_MS) => {
                self.console_end(ConsoleResult::Unconfirmed);
            }
            _ => {}
        }
    }

    /// Times the runtime must wake at for the console.
    pub(super) fn console_deadlines(&self, mut consider: impl FnMut(u64)) {
        let Some(a) = self.console.active.as_ref() else {
            return;
        };
        let now = self.now_ms;
        let mut consider = |t: u64| {
            if t > now {
                consider(t);
            }
        };
        match a.sent {
            None => {
                consider(a.request.send_by_ms);
                if let Some(end) = self.console.last_end_ms {
                    consider(after(end, CONSOLE_GAP_MS));
                }
            }
            Some(s) => consider(after(s.at_ms, CONSOLE_RESTART_WAIT_MS)),
        }
    }

    /// The console's place in the pick, after every link operation: the command, a refresh
    /// read it needs first, or nothing yet.
    pub(super) fn console_pick(&self) -> Option<Op> {
        let a = self.console.active.as_ref()?;
        if a.sent.is_some() || self.now_ms >= a.request.send_by_ms {
            return None;
        }
        if self
            .console
            .last_end_ms
            .is_some_and(|end| self.now_ms < after(end, CONSOLE_GAP_MS))
        {
            return None;
        }
        // A refusal is also picked: `schedule` ends the command there.
        match self.console_check(&a.request.command, Some(a)) {
            Check::Pass | Check::Refuse(_) => Some(Op::Console),
            Check::Refresh(poll) => Some(Op::Poll(poll)),
            Check::Wait => None,
        }
    }

    /// `schedule` picked [`Op::Console`]: the guards once more, at the moment of sending.
    /// `Err` when the command ended (refused); `Ok(frame)` to send.
    pub(super) fn console_take(&mut self, seq: SeqId) -> Result<Frame, ()> {
        let Some(a) = self.console.active.as_ref() else {
            return Err(());
        };
        let cmd = &a.request.command;
        match self.console_check(cmd, Some(a)) {
            Check::Pass => {}
            Check::Refuse(reason) => {
                self.console_end(ConsoleResult::Refused(reason));
                return Err(());
            }
            // `console_pick` returns these as a read or nothing, never as the command.
            Check::Refresh(_) | Check::Wait => return Err(()),
        }
        let Ok(frame) = cmd.encode(seq) else {
            // Checked at submit; unreachable.
            self.console_end(ConsoleResult::Refused(ConsoleRefused::Invalid));
            return Err(());
        };
        let effect = self.console_effect(cmd);
        let run_state = is_run_state(cmd);
        let prev_run_sent_ms = self.console.last_run_sent_ms;
        if run_state {
            self.console.last_run_sent_ms = Some(self.now_ms);
        }
        let sent = Sent {
            seq,
            at_ms: self.now_ms,
            prev_run_sent_ms,
            capacity_readings: self.console.capacity_readings,
            in_flight: true,
        };
        if let Some(a) = self.console.active.as_mut() {
            a.effect = effect;
            a.sent = Some(sent);
        }
        Ok(frame)
    }

    /// A read sent from any slot while the console's reading was too old counts as its
    /// refresh, so a failed refresh is not repeated.
    pub(super) fn console_read_sent(&mut self, poll: Poll) {
        let status_old = self.console_state_reading().is_none() || self.console_enable_unread();
        let capacity_old = self.console_capacity_reading().is_none();
        let Some(a) = self.console.active.as_mut().filter(|a| a.sent.is_none()) else {
            return;
        };
        match poll {
            Poll::Status if status_old => a.status_refreshed = true,
            Poll::CurrentRange if capacity_old => a.capacity_refreshed = true,
            _ => {}
        }
    }

    /// The frame just picked is a reconcile frame: tag it as the re-apply of a restored
    /// console set ended less than 10 s ago.
    pub(super) fn console_frame_picked(&mut self, op: Op) {
        self.console.reapplied = None;
        let reconcile = matches!(op, Op::SetCurrent(_) | Op::Sleep | Op::RebootResend(_));
        if !reconcile {
            return;
        }
        if let Some((id, until_ms)) = self.console.reapply_watch {
            self.console.reapply_watch = None;
            if self.now_ms < until_ms {
                self.console.reapplied = Some(id);
            }
        }
    }

    /// A console command is accepted and not ended.
    pub(super) fn console_pending(&self) -> bool {
        self.console.active.is_some()
    }

    /// Clears the re-apply tag when `poll_transmit` returns no frame.
    pub(super) fn console_no_frame(&mut self) {
        self.console.reapplied = None;
    }

    /// Matched reply to the console frame. Never touches the target, the run command, the
    /// snapshot or the feature state, apart from the `$SC` capacity observation.
    pub(super) fn console_replied(&mut self, reply: &Reply) {
        let Some(a) = self.console.active.as_mut() else {
            return;
        };
        let Some(sent) = a.sent.as_mut() else {
            return;
        };
        sent.in_flight = false;
        let sent = *sent;
        let cmd = a.request.command.clone();
        if let ConsoleCommand::SetCurrentVolatile(_) = cmd {
            self.console_current_observed(reply, sent);
        }
        if cmd == ConsoleCommand::Restart {
            // `$FR` has no reply; whatever came, its outcome is the `$AB`.
            return;
        }
        let data = reply.data.clone();
        self.console_end(match reply.kind {
            ReplyKind::Ok => ConsoleResult::Ok(data),
            ReplyKind::Nk => ConsoleResult::Nk(data),
        });
    }

    /// The console frame timed out or got a bare `$NK`. Returns `true` when the failure
    /// does not count toward `failures_for_down`: an `$FR` past its reply timeout, which
    /// keeps waiting for its `$AB` (the controller is rebooting).
    pub(super) fn console_attempt_failed(&mut self, timed_out: bool) -> bool {
        let Some(a) = self.console.active.as_mut() else {
            return false;
        };
        let restart = a.request.command == ConsoleCommand::Restart;
        let current = matches!(a.request.command, ConsoleCommand::SetCurrentVolatile(_));
        if let Some(s) = a.sent.as_mut() {
            s.in_flight = false;
        }
        if restart && timed_out {
            return true;
        }
        if current {
            // The controller may have applied it: read the capacity next.
            self.capacity_read_next();
        }
        self.console_end(ConsoleResult::Unconfirmed);
        false
    }

    /// `$AB` (`lost_notice` false) or a detected lost reboot.
    pub(super) fn console_rebooted(&mut self, lost_notice: bool) {
        if self.console.active.is_none() {
            return;
        }
        self.console_end(match (self.console_restart_sent(), lost_notice) {
            (true, false) => ConsoleResult::Ok(heapless::String::new()),
            // The reboot happened but its `$AB` was lost: the boot line will not come.
            (true, true) => ConsoleResult::Unconfirmed,
            (false, _) => ConsoleResult::LinkLost,
        });
    }

    /// The link went down or found the controller unsupported. An `$FR` already sent
    /// keeps waiting for its `$AB`.
    pub(super) fn console_link_lost(&mut self) {
        if self.console.active.is_some() && !self.console_restart_sent() {
            self.console_end(ConsoleResult::LinkLost);
        }
    }

    // ---- private ----------------------------------------------------------------------

    /// The pending command is an `$FR` already sent, waiting for its `$AB`.
    fn console_restart_sent(&self) -> bool {
        self.console
            .active
            .as_ref()
            .is_some_and(|a| a.sent.is_some() && a.request.command == ConsoleCommand::Restart)
    }

    /// A `$GC` as the next poll: due before any other (time 0 sorts first).
    fn capacity_read_next(&mut self) {
        self.poll_due_ms[Poll::CurrentRange.index()] = 0;
    }

    fn console_end(&mut self, result: ConsoleResult) {
        let Some(a) = self.console.active.take() else {
            return;
        };
        let sent = a.sent.is_some();
        if sent {
            self.console.last_end_ms = Some(self.now_ms);
            let answered = matches!(
                result,
                ConsoleResult::Ok(_) | ConsoleResult::Nk(_) | ConsoleResult::Unconfirmed
            );
            if answered && a.effect == ConsoleEffect::Restored {
                self.console.reapply_watch =
                    Some((a.request.id, after(self.now_ms, REAPPLY_WINDOW_MS)));
            }
            if a.request.command == ConsoleCommand::Enable {
                self.console.enable_end_readings = Some(self.console.state_readings);
                // Design D6 R2: the relay may have closed under a pause, Off or a closed
                // gate. Read the state at once rather than wait for an `$AT` (lost, or none
                // on v8.2) or the next `$GS`, so Nova's `$FS` follows within one exchange.
                if !self.run_target() {
                    self.status_now = true;
                }
            }
        }
        self.console.outcome = Some(ConsoleOutcome {
            id: a.request.id,
            result,
            effect: if sent { a.effect } else { ConsoleEffect::None },
        });
    }

    /// Design D5 observation: the capacity the controller printed in its reply (never the
    /// typed value), unless a newer reading arrived; otherwise a `$GC` at once.
    fn console_current_observed(&mut self, reply: &Reply, sent: Sent) {
        let printed = match typed::current_result(reply) {
            Ok(CurrentResult::Applied(a) | CurrentResult::Clamped(a)) => Some(a),
            Ok(CurrentResult::Rejected) | Err(_) => None,
        };
        let newer_reading = self.console.capacity_readings != sent.capacity_readings;
        match printed {
            Some(a) if !newer_reading => self.observe_capacity(a),
            // No value, or a reading arrived while the frame was in flight: the controller
            // sends its `$AT` after the reply (task 1.2), so that reading may predate the
            // console command. Read the capacity again rather than trust either.
            _ => self.capacity_read_next(),
        }
    }

    /// The guards of design D5, from the link's freshest state. `active`: `None` at
    /// submit (a guard that needs a reading too old to judge passes, to be judged at the
    /// pick), the pending command at the pick.
    fn console_check(&self, cmd: &ConsoleCommand, active: Option<&Active>) -> Check {
        use ConsoleRefused::*;
        let limits = &self.console.limits;
        if self.phase != Phase::Synced {
            return Check::Refuse(LinkNotReady);
        }
        if !is_set(cmd) {
            return Check::Pass;
        }
        if limits.reset_latch {
            return Check::Refuse(Busy);
        }
        // A stale target stops the pulses and caps the link's `$SC` at 6 A so the
        // controller's heartbeat fallback holds; a console set would lift it.
        if !(self.target_fresh() && self.heartbeat_allowed()) {
            return Check::Refuse(Stale);
        }
        if let ConsoleCommand::SetCurrentVolatile(a) = cmd {
            // `a > max / 1000` (amps rounded down) is `a × 1000 > max`.
            if u32::from(*a) * 1000 > limits.installer_max_ma {
                return Check::Refuse(AboveInstallerMax);
            }
            // Under a target other than run, after a console `$FE`: only once a reading
            // since shows the controller not active, so a raise cannot land on a relay
            // that `$FE` closed before Nova's `$FS` (design D5, D6 R2).
            if self.console_enable_unread() {
                return refresh(
                    active,
                    Poll::Status,
                    self.now_ms < self.state_read_retry_at_ms,
                );
            }
            if self.console_enable_left_active() {
                // Nova's `$FS` follows (D6); judged again on the next reading.
                return if active.is_some() {
                    Check::Wait
                } else {
                    Check::Pass
                };
            }
            return Check::Pass;
        }
        // `$FS $FE $FD $FR`.
        let state = self.console_state_reading();
        if state.is_some_and(|(s, _)| is_fault_state(s)) {
            return Check::Refuse(Fault);
        }
        if let Some(sent_ms) = self.console.last_run_sent_ms {
            let end = after(sent_ms, CONSOLE_RUN_SPACING_MS);
            if self.now_ms < end {
                return Check::Refuse(TooSoon {
                    retry_after_s: seconds_until(self.now_ms, end),
                });
            }
        }
        let enable = *cmd == ConsoleCommand::Enable;
        if enable {
            if self.now_ms < limits.enable_not_before_ms {
                return Check::Refuse(TooSoon {
                    retry_after_s: seconds_until(self.now_ms, limits.enable_not_before_ms),
                });
            }
            if limits.installer_max_ma < MIN_CURRENT_MA {
                return Check::Refuse(AboveInstallerMax);
            }
        }
        let Some((state, vflags)) = state else {
            return refresh(
                active,
                Poll::Status,
                self.now_ms < self.state_read_retry_at_ms,
            );
        };
        let charging = state == STATE_CHARGING
            || state == STATE_VENT_REQUIRED
            || vflags & VFLAG_RELAY_CLOSED != 0;
        if matches!(cmd, ConsoleCommand::Disable | ConsoleCommand::Restart) && charging {
            return Check::Refuse(Charging);
        }
        if enable {
            let Some(capacity_a) = self.console_capacity_reading() else {
                return refresh(active, Poll::CurrentRange, false);
            };
            // Whole amps against mA, never rounding the cap up (safety pass f741e9e).
            let applied_ma = self
                .boot
                .current_applied_for
                .map_or(0, |a| u32::from(a) * 1000);
            if u32::from(capacity_a) * 1000 > applied_ma.min(limits.permitted_ma) {
                return Check::Refuse(CapacityMismatch);
            }
        }
        Check::Pass
    }

    /// Nova's target is a run target (not a pause, Off or a closed gate).
    fn run_target(&self) -> bool {
        matches!(self.current_target(), Some(TargetKind::Run { .. }))
    }

    /// Under a target other than run, no state was read since the last console `$FE` ended.
    fn console_enable_unread(&self) -> bool {
        !self.run_target() && self.console.enable_end_readings == Some(self.console.state_readings)
    }

    /// Under a target other than run, the latest reading since the last console `$FE`
    /// shows the controller active.
    fn console_enable_left_active(&self) -> bool {
        !self.run_target()
            && self
                .console
                .enable_end_readings
                .is_some_and(|n| n != self.console.state_readings)
            && self.snapshot.state.is_some_and(|s| is_active(s.value))
    }

    /// The latest state and vflags if read less than `status_ms + reply_timeout_ms` ago
    /// (the bound the link applies before its own `$FS`). Unknown vflags count as a
    /// closed relay.
    fn console_state_reading(&self) -> Option<(u8, u16)> {
        let max_age_ms = after(
            u64::from(self.cfg.polls.status_ms),
            self.cfg.reply_timeout_ms,
        );
        let state = self
            .snapshot
            .state
            .filter(|s| self.now_ms.saturating_sub(s.observed_at_ms) < max_age_ms)?;
        let vflags = self.snapshot.vflags.map_or(VFLAG_RELAY_CLOSED, |v| v.value);
        Some((state.value, vflags))
    }

    /// The controller capacity of this boot if read within `current_range_active_ms`.
    fn console_capacity_reading(&self) -> Option<u8> {
        let max_age_ms = u64::from(self.cfg.polls.current_range_active_ms);
        self.boot.capacity_a?;
        self.snapshot
            .capacity_a
            .filter(|c| self.now_ms.saturating_sub(c.observed_at_ms) <= max_age_ms)
            .map(|c| c.value)
    }

    /// Design D6 `effect`, from the target in force when the frame is sent.
    fn console_effect(&self, cmd: &ConsoleCommand) -> ConsoleEffect {
        let target = self.current_target();
        match cmd {
            ConsoleCommand::Read(_)
            | ConsoleCommand::LcdPrint { .. }
            | ConsoleCommand::LcdBacklight(_) => ConsoleEffect::None,
            ConsoleCommand::SetCurrentVolatile(a) => match target {
                Some(TargetKind::Run { current_a, .. }) if *a > current_a => {
                    ConsoleEffect::Restored
                }
                _ => ConsoleEffect::Kept,
            },
            ConsoleCommand::Sleep => ConsoleEffect::Kept,
            ConsoleCommand::Enable if self.boot_locked() => ConsoleEffect::Kept,
            ConsoleCommand::Enable => match target {
                Some(TargetKind::Pause) => ConsoleEffect::Restored,
                _ => ConsoleEffect::Kept,
            },
            ConsoleCommand::Disable => ConsoleEffect::NotUndone,
            ConsoleCommand::Restart => ConsoleEffect::Restored,
        }
    }
}

/// A guard needs `poll` read first: at submit it passes (judged at the pick), at the pick
/// the read is asked for once, then the command waits for a fresh reading.
fn refresh(active: Option<&Active>, poll: Poll, spaced: bool) -> Check {
    let Some(a) = active else {
        return Check::Pass;
    };
    let done = match poll {
        Poll::Status => a.status_refreshed,
        _ => a.capacity_refreshed,
    };
    if done || spaced {
        Check::Wait
    } else {
        Check::Refresh(poll)
    }
}
