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
//! again at that pick, from the link's freshest state. A guard on the controller state
//! (`$FS $FE $FD $FR`, and `$SC a V` under a target other than run) is judged at the pick
//! only on a state reading received after one `$GS` sent at the pick; the capacity guard of
//! `$FE` asks for one `$GC` when its reading is older than its bound. Each read is asked for
//! at most once per request; until its answer, the command waits (and expires at
//! `send_by_ms`).
//!
//! A console exchange never changes the target, the run command or the feature state. After a
//! console `$FD`, 0xFF is no longer Nova's (change `m3-disable-while-paused`, D5). One
//! observation: the reply to a console `$SC a V` sets the observed capacity to the value the
//! controller printed, unless a capacity reading arrived after the frame was sent; when it
//! carries no value, or is ignored, or never comes, a `$GC` is due at once.
//!
//! Cancellation: an `$AB`, a detected lost reboot, the link going down or the controller
//! found unsupported ends the command `link_lost` (sent or not), except an `$FR` already
//! sent, which waits [`CONSOLE_RESTART_WAIT_MS`] for its `$AB` across all of them. A frame
//! handed out by `poll_transmit` but not written by the runtime before `send_by_ms` is taken
//! back with [`Link::console_not_sent`]: it ends `expired` and its sequence id is reused.
use super::ops::{Op, Poll};
use super::reconcile::is_fault_state;
use super::{
    after, Link, Phase, TargetKind, STATE_CHARGING, STATE_DISABLED, STATE_SLEEPING,
    STATE_VENT_REQUIRED, VFLAG_RELAY_CLOSED,
};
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

/// What the charger knows and the link needs to judge a console set, or an installer command,
/// refreshed on every turn (design D5). The default refuses every current and resume: no ceiling.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConsoleLimits {
    /// The hard ceiling of a console current (mA): the installer maximum in force, lowered
    /// to the cable (PP) cap when the charger has one, fresh or stale (a stale cable cap
    /// counts at its safe value, as in the charger's own resolution).
    pub ceiling_ma: u32,
    /// The charger's effective cap in force (the minimum of every active cap, mA), whether
    /// its target runs or pauses; 0 when there is none.
    pub permitted_ma: u32,
    /// The factory-reset latch is held.
    pub reset_latch: bool,
    /// The end of the charger's minimum off time: no `$FE` before it, whatever the path.
    pub enable_not_before_ms: u64,
    /// The charger's firmware update gate is closed (change `m2-ota-not-while-charging`,
    /// design D2): no `$FE`, `$FD` or `$FR`.
    pub update_hold: bool,
    /// A badge is required and nobody gave a permission (change `m4-rfid`, spec
    /// `debug-console`): no `$FE`.
    pub rfid_closed: bool,
    /// Nova's installer maximum (mA), without the cable cap; 0 until it is set. It bounds the
    /// maximums of the installer path (change `m3-controller-installer-tools`, D1, D11).
    pub installer_max_ma: u32,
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
    /// `$SC a V` above the ceiling (installer maximum, or the cable (PP) cap when lower;
    /// amps rounded down), or `$FE` without a ceiling of at least 6 A.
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
    /// `$FE`, `$FD` or `$FR` while a firmware update holds the charger paused (change
    /// `m2-ota-not-while-charging`, design D2): each would wake the controller or leave it
    /// in a state the update's hand-over does not know.
    FirmwareUpdate,
    /// `$FE` while a badge is required (change `m4-rfid`): the console grants no access.
    Rfid,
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
    /// `$FD`: Nova never touches a controller that the console disabled.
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
    /// What a `$FD` took from Nova's own switch-off, restored if it is not written after all.
    prev_disable: Option<(bool, bool)>,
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
    /// [`ConsoleState::state_readings`] when the `$GS` of the pick was sent: a reading
    /// counted after it was received after the pick (design D5).
    status_read_from: Option<u32>,
    /// A `$GC` was sent for this request while its capacity reading was too old.
    capacity_refreshed: bool,
    sent: Option<Sent>,
    /// A state other than sleeping was received after the frame was sent: the link already
    /// knows the controller is not asleep, so no read-back is due after a `$FE`.
    awake_read: bool,
}

/// Console part of the link state.
#[derive(Clone, Debug, Default)]
pub(crate) struct ConsoleState {
    limits: ConsoleLimits,
    /// The charger handed its limits in at least once (a link driven without a charger,
    /// as in the link's own tests, has no effective cap).
    limits_set: bool,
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
    /// The read-back `$GS` after a console `$FE` under a target other than run (design D6
    /// R2): picked before any control frame, dropped when a `$GS` is sent or a state reading
    /// arrives (that reading is what the read-back was for).
    readback_due: bool,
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

/// Rounded down.
fn whole_amps(ma: u32) -> u8 {
    u8::try_from(ma / 1000).unwrap_or(u8::MAX)
}

/// Whole seconds until `end_ms`, rounded up.
pub(super) fn seconds_until(now_ms: u64, end_ms: u64) -> u32 {
    u32::try_from(end_ms.saturating_sub(now_ms).div_ceil(1000)).unwrap_or(u32::MAX)
}

impl Link {
    /// The charger's inputs to the console guards; call on every turn before the link may
    /// pick a frame.
    pub fn set_console_limits(&mut self, limits: ConsoleLimits) {
        self.console.limits = limits;
        self.console.limits_set = true;
    }

    /// A factory reset or a firmware update holds the charger: no installer command leaves.
    pub(super) fn installer_held(&self) -> bool {
        self.console.limits.reset_latch || self.console.limits.update_hold
    }

    /// The charger's effective cap in force, whole amps rounded down, once handed in. The
    /// link also applies it under a pause (`m1-rapi-link-and-constraints` D3).
    pub(super) fn effective_cap_a(&self) -> Option<u8> {
        self.console
            .limits_set
            .then(|| whole_amps(self.console.limits.permitted_ma))
    }

    /// Nova's installer maximum in whole amps, rounded down then up; 0 until it is set.
    pub(super) fn installer_max_a(&self) -> (u8, u8) {
        let ma = self.console.limits.installer_max_ma;
        (whole_amps(ma), whole_amps(ma.saturating_add(999)))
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
            status_read_from: None,
            capacity_refreshed: false,
            sent: None,
            awake_read: false,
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
            if let Some(previous) = sent.prev_disable {
                self.console_disable_cancelled(previous);
            }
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

    /// A state reading `state` was received (before the snapshot takes it).
    pub(super) fn console_note_state(&mut self, state: u8) {
        self.console.state_readings = self.console.state_readings.wrapping_add(1);
        self.console.readback_due = false;
        if let Some(a) = self.console.active.as_mut().filter(|a| a.sent.is_some()) {
            // The newest reading decides: active then sleeping (delay timer, button) re-arms the
            // read-back, in case the wake's `$AT` is lost.
            a.awake_read = state != STATE_SLEEPING;
        }
    }

    /// The read-back `$GS` of a console `$FE` is due (see `ConsoleState::readback_due`).
    pub(super) fn console_readback_due(&self) -> bool {
        self.console.readback_due
    }

    /// A `$GS` was sent: it is the read-back, if one was due.
    pub(super) fn console_status_sent(&mut self) {
        self.console.readback_due = false;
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
            Some(s)
                if a.request.command == ConsoleCommand::Restart
                    && !s.in_flight
                    && self.now_ms >= after(s.at_ms, CONSOLE_RESTART_WAIT_MS) =>
            {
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
            // Only an `$FR` past its reply waits for a time of its own (its `$AB`); any
            // other frame sent ends with its reply or the link's reply timeout.
            Some(s) if a.request.command == ConsoleCommand::Restart => {
                consider(after(s.at_ms, CONSOLE_RESTART_WAIT_MS));
            }
            Some(_) => {}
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

    /// `schedule` picked [`Op::Console`]: the guards once more, at the moment of sending
    /// (the same synchronous call as the pick, so the same verdict). `Some(frame)` to send;
    /// `None` when the command ended without a frame.
    pub(super) fn console_take(&mut self, seq: SeqId) -> Option<Frame> {
        let Some(a) = self.console.active.as_ref() else {
            debug_assert!(false, "console picked without a pending command");
            return None;
        };
        let cmd = &a.request.command;
        let checked = match self.console_check(cmd, Some(a)) {
            Check::Pass => cmd.encode(seq).map_err(|_| {
                debug_assert!(false, "console command checked at submit failed to encode");
                ConsoleResult::Refused(ConsoleRefused::Invalid)
            }),
            Check::Refuse(reason) => Err(ConsoleResult::Refused(reason)),
            // `console_pick` returns these as a read or nothing, never as the command.
            Check::Refresh(_) | Check::Wait => {
                debug_assert!(false, "console picked while it waits for a reading");
                Err(ConsoleResult::Expired)
            }
        };
        let frame = match checked {
            Ok(frame) => frame,
            Err(result) => {
                self.console_end(result);
                return None;
            }
        };
        let effect = self.console_effect(cmd);
        let run_state = is_run_state(cmd);
        let sleep = *cmd == ConsoleCommand::Sleep;
        let prev_disable = (*cmd == ConsoleCommand::Disable).then(|| self.console_disable_sent());
        if sleep {
            // The 0xFE read next is its effect, not a `$FD` that was lost: the time still runs.
            self.snapshot.switching_off = false;
        }
        let prev_run_sent_ms = self.console.last_run_sent_ms;
        if run_state {
            self.console.last_run_sent_ms = Some(self.now_ms);
        }
        let sent = Sent {
            seq,
            at_ms: self.now_ms,
            prev_run_sent_ms,
            prev_disable,
            capacity_readings: self.console.capacity_readings,
            in_flight: true,
        };
        if let Some(a) = self.console.active.as_mut() {
            a.effect = effect;
            a.sent = Some(sent);
        }
        Some(frame)
    }

    /// A read sent from any slot while the console's pick asks for it (`schedule` checks
    /// with `console_pick`) is its refresh: a failed one is not repeated, and for `$GS` the
    /// readings counted from now on were received after the pick.
    pub(super) fn console_read_sent(&mut self, poll: Poll) {
        let state_readings = self.console.state_readings;
        let Some(a) = self.console.active.as_mut().filter(|a| a.sent.is_none()) else {
            return;
        };
        match poll {
            Poll::Status => a.status_read_from = Some(state_readings),
            _ => a.capacity_refreshed = true,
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
            // The controller may have applied it.
            self.console_current_unknown();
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
    pub(super) fn capacity_read_next(&mut self) {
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
            if answered && a.effect == ConsoleEffect::Restored && self.reapply_due(&a) {
                self.console.reapply_watch =
                    Some((a.request.id, after(self.now_ms, REAPPLY_WINDOW_MS)));
            }
            if a.request.command == ConsoleCommand::Enable {
                // Design D6 R2: the relay may have closed under a pause, Off or a closed
                // gate. Read the state at once rather than wait for an `$AT` (lost) or the
                // next `$GS`, so Nova's `$FS` follows within one exchange. Not when a state
                // other than sleeping was read since the frame was sent (the wake's `$AT`
                // during a lost reply): the link already acts on it, and a `$GS` first would
                // hold the `$FS` back by one more exchange (safety re-pass of the L3 fix).
                if !self.run_target() && !a.awake_read {
                    self.console.readback_due = true;
                }
            }
        }
        self.console.outcome = Some(ConsoleOutcome {
            id: a.request.id,
            result,
            effect: if sent { a.effect } else { ConsoleEffect::None },
        });
    }

    /// A restored console command leaves something for Nova to re-apply: always, except a
    /// console `$SC` whose observed capacity ends at or below the run target (nothing to
    /// lower, so no later reconcile frame is tagged as its re-apply). An unknown capacity,
    /// or an applied current cleared by an unconfirmed reply, counts as above.
    fn reapply_due(&self, a: &Active) -> bool {
        if !matches!(a.request.command, ConsoleCommand::SetCurrentVolatile(_)) {
            return true;
        }
        let Some(TargetKind::Run { current_a, .. }) = self.current_target() else {
            return false;
        };
        self.boot.current_applied_for.is_none()
            || self.boot.capacity_a.is_none_or(|c| c > current_a)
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
            // console command. Read the capacity again rather than trust either, and forget
            // the current Nova applied so its own `$SC` goes out before any `$FE` or `$SB`.
            _ => self.console_current_unknown(),
        }
    }

    /// A console `$SC` the controller may have applied, at an unknown value: read the
    /// capacity next, and count Nova's own current as not applied and the capacity as
    /// unknown, so `reconcile_current` re-sends it as a decrease (before a due pulse, a
    /// resume or a boot-lock release; decision E).
    fn console_current_unknown(&mut self) {
        self.capacity_read_next();
        self.boot.current_applied_for = None;
        self.boot.capacity_a = None;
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
        // At submit and again at the pick: a hold raised in between refuses too.
        let wakes = matches!(
            cmd,
            ConsoleCommand::Enable | ConsoleCommand::Disable | ConsoleCommand::Restart
        );
        if limits.update_hold && wakes {
            return Check::Refuse(FirmwareUpdate);
        }
        if limits.rfid_closed && *cmd == ConsoleCommand::Enable {
            return Check::Refuse(Rfid);
        }
        // A stale target stops the pulses and caps the link's `$SC` at 6 A so the
        // controller's heartbeat fallback holds; a console set would lift it.
        if !(self.target_fresh() && self.heartbeat_allowed()) {
            return Check::Refuse(Stale);
        }
        if let ConsoleCommand::SetCurrentVolatile(a) = cmd {
            // `a > ceiling / 1000` (amps rounded down) is `a × 1000 > ceiling`.
            if u32::from(*a) * 1000 > limits.ceiling_ma {
                return Check::Refuse(AboveInstallerMax);
            }
            // Under a target other than run the controller keeps this current, and a wake by
            // itself would charge at it: not above Nova's own current (or, unknown, the
            // capacity read) nor the effective cap in force (round 5 decision, design D5).
            if !self.run_target() {
                let nova_a = self.boot.current_applied_for.or(self.boot.capacity_a);
                let cap_a = self.effective_cap_a();
                if nova_a.into_iter().chain(cap_a).any(|bound_a| *a > bound_a) {
                    return Check::Refuse(AboveInstallerMax);
                }
            }
            // Under a target other than run (pause, Off, a closed gate) the relay must be
            // open: only on a reading received after the pick that shows the controller
            // sleeping or disabled. Unknown (0x00, the way out of sleep), A to D and an
            // old reading keep it waiting; Nova's `$FS` follows any of them (design D5, D6).
            // At submit it passes, to be judged at the pick.
            if active.is_none() || self.run_target() {
                return Check::Pass;
            }
            return match self.console_judged_state(active) {
                Ok((STATE_SLEEPING | STATE_DISABLED, _)) => Check::Pass,
                Ok(_) => Check::Wait,
                Err(check) => check,
            };
        }
        // `$FS $FE $FD $FR`. At submit a fault already read refuses at once.
        if active.is_none()
            && self
                .console_state_reading()
                .is_some_and(|(s, _)| is_fault_state(s))
        {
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
            let earliest = limits.enable_not_before_ms.max(self.switch_off.until_ms);
            if self.now_ms < earliest {
                return Check::Refuse(TooSoon {
                    retry_after_s: seconds_until(self.now_ms, earliest),
                });
            }
            if limits.ceiling_ma < MIN_CURRENT_MA {
                return Check::Refuse(AboveInstallerMax);
            }
        }
        let (state, vflags) = match self.console_judged_state(active) {
            Ok(reading) => reading,
            Err(check) => return check,
        };
        if is_fault_state(state) {
            return Check::Refuse(Fault);
        }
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

    /// The state reading a guard judges on (design D5). At submit (`active` `None`): the
    /// latest one if fresh, else `Err(Pass)` (judged at the pick). At the pick: the latest
    /// one received after the pick's `$GS` was sent; before that `$GS`, `Err(Refresh)` (or
    /// `Err(Wait)` while the `$GS` retry spacing runs); after it, `Err(Wait)` until a
    /// reading arrives, so a failed `$GS` leaves the command to expire at `send_by_ms`. While a
    /// restart of the installer waits, only a `$GS` answered since tells: the `$AT` 0x00 of a start
    /// comes before its fault, which the frame would write over.
    fn console_judged_state(&self, active: Option<&Active>) -> Result<(u8, u16), Check> {
        let Some(a) = active else {
            return self.console_state_reading().ok_or(Check::Pass);
        };
        match a.status_read_from {
            None => Err(refresh(
                active,
                Poll::Status,
                self.now_ms < self.state_read_retry_at_ms,
            )),
            Some(n) if n == self.console.state_readings => Err(Check::Wait),
            Some(_) if self.state_unread_since_restart() => Err(Check::Wait),
            Some(_) => self
                .snapshot
                .state
                .map(|s| (s.value, self.vflags_or_closed()))
                .ok_or(Check::Wait),
        }
    }

    /// The latest vflags; unknown ones count as a closed relay.
    fn vflags_or_closed(&self) -> u16 {
        self.snapshot.vflags.map_or(VFLAG_RELAY_CLOSED, |v| v.value)
    }

    /// At submit: the latest state and vflags if read less than `status_ms +
    /// reply_timeout_ms` ago (the bound the link applies before its own `$FS`), for an early
    /// refusal. Unknown vflags count as a closed relay.
    fn console_state_reading(&self) -> Option<(u8, u16)> {
        let max_age_ms = after(
            u64::from(self.cfg.polls.status_ms),
            self.cfg.reply_timeout_ms,
        );
        let state = self
            .snapshot
            .state
            .filter(|s| self.now_ms.saturating_sub(s.observed_at_ms) < max_age_ms)?;
        Some((state.value, self.vflags_or_closed()))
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
                Some(TargetKind::Pause | TargetKind::PauseUnlock) => ConsoleEffect::Restored,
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
        Poll::Status => a.status_read_from.is_some(),
        _ => a.capacity_refreshed,
    };
    if done || spaced {
        Check::Wait
    } else {
        Check::Refresh(poll)
    }
}
