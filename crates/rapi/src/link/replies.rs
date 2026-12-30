//! Inbound frames: replies to the command in flight and asynchronous events.
use super::display::VFLAG_IN_MENU;
use super::ops::{Op, Poll, Step, ValueReading};
use super::reconcile::{is_active, is_fault_state};
use super::snapshot::{observed, VFLAG_EV_CONNECTED};
use super::types::RunOutcome;
use super::variant;
use super::voltage::Reading;
use super::{
    after, BootLockRefusal, FailReason, Fault, FeatureOutcome, InFlight, JustDone, Link, LinkEvent,
    Phase, RunState, TargetKind, COMMS_LOSS, FAULT_READ_DELAY_MS, HEARTBEAT_FALLBACK_A,
    RESYNC_REPEAT_MS, STATE_BOOT, STATE_CHARGING, STATE_SLEEPING, VFLAG_BOOT_LOCK,
    VFLAG_DELAY_TIMER,
};
use crate::decode::{correlate, Correlation, DecodeError, Event, Inbound, Reply, ReplyKind};
use crate::typed::{self, BootLock, CurrentResult};

/// `$GY` trigger: a pulse was missed and not acknowledged; the controller is at the
/// fallback current (`HS_MISSEDPULSE_NOACK`).
const HEARTBEAT_MISSED_NOACK: u16 = 2;
/// `$AB` postcodes meaning POST failed (v9 `main.cpp`; 0x11 on SAMD).
const POST_FAILURE_CODES: [u8; 4] = [0x07, 0x08, 0x09, 0x11];

/// A matched reply carried a payload we could not parse.
pub(super) struct BadPayload;

/// J1772 states B and C: a vehicle is connected.
pub(crate) fn is_plugged(state: Option<u8>) -> bool {
    matches!(state, Some(0x02 | 0x03))
}

/// Asleep, and a `$SB` would leave it so: unlocked, the delay timer would wake it about once per
/// second for its whole window (8.2.3 `main.cpp` l.2337).
fn sleeps_until_released(state: u8, vflags: u16) -> bool {
    state == STATE_SLEEPING && vflags & VFLAG_BOOT_LOCK != 0 && vflags & VFLAG_DELAY_TIMER == 0
}

impl Link {
    pub(super) fn handle_inbound(&mut self, decoded: Result<Inbound, DecodeError>) {
        let c = &mut self.counters;
        match decoded {
            Ok(Inbound::Reply(reply)) => self.handle_reply(&reply),
            Ok(Inbound::Event(event)) => self.handle_event(event),
            Ok(Inbound::Corrupt) => c.corrupt_frames = c.corrupt_frames.saturating_add(1),
            Ok(Inbound::Unchecked) => c.unchecked_frames = c.unchecked_frames.saturating_add(1),
            Err(_) => c.malformed_frames = c.malformed_frames.saturating_add(1),
        }
    }

    fn handle_event(&mut self, event: Event) {
        match event {
            Event::Boot(boot) => {
                // `$AB` proves the RX direction works: a failed re-send right after it
                // must not take the link down and drop the re-send.
                self.consecutive_failures = 0;
                let post_failed = POST_FAILURE_CODES.contains(&boot.postcode);
                self.installer_boot_heard(boot.postcode);
                self.controller_rebooted(false, post_failed);
                if post_failed {
                    self.emit(LinkEvent::Fault(Fault::PostFailed {
                        postcode: boot.postcode,
                    }));
                }
            }
            Event::State(at) => {
                if at.state == STATE_BOOT {
                    // `Init()` force-sends `$AT 00` at every controller boot, before `$AB`
                    // and before a delay-timer sleep (v9 `J1772EvseController.cpp` l.1341,
                    // l.1384, l.1393): the previous boot's `$FS`/`$FE` no longer applies.
                    self.snapshot.run_command = None;
                    // Only `Init()` sends state 0x00 (`RapiSendEvseState` skips it unless
                    // forced, `rapi_proc.cpp` l.1204): with the lock flag, no `$SB` until
                    // the reboot is handled.
                    if at.vflags & VFLAG_BOOT_LOCK != 0 {
                        self.boot.boot_reported = true;
                    }
                } else if at.vflags & VFLAG_BOOT_LOCK != 0
                    && self.boot.lock_released_seen
                    && !self.boot.boot_reported
                {
                    // Only `setup()` sets the boot lock and only `$SB` clears it, and readings
                    // arrive in wire order: shown again after it was seen released, the
                    // controller rebooted with its `$AT 00` and `$AB` lost (e.g. on a cut
                    // line). As for a boot report: the previous boot's `$FS`/`$FE` no longer
                    // applies (spec "A sleep that Nova cannot explain is a user pause": a `$FS` of
                    // this controller boot), and no `$SB` until the reboot is handled
                    // (`charger_invariants` seed 61026e16).
                    self.snapshot.run_command = None;
                    self.boot.boot_reported = true;
                }
                self.observe_state(at.state);
                self.observe_vflags(at.vflags);
                self.installer_event(at.state);
                self.boot.asleep_locked_read &= sleeps_until_released(at.state, at.vflags);
                self.observe_capacity(at.current_a);
                if at.state != STATE_CHARGING {
                    self.boot.charge_elapsed_s = None;
                }
                if at.vflags & VFLAG_BOOT_LOCK == 0 {
                    self.boot.lock_released_seen = true;
                }
            }
            Event::Button { long_press } => self.emit(LinkEvent::Button { long_press }),
            Event::Wifi { .. } => {}
        }
    }

    fn handle_reply(&mut self, reply: &Reply) {
        let Some(f) = self.in_flight else {
            self.counters.unsolicited_replies = self.counters.unsolicited_replies.saturating_add(1);
            return;
        };
        match correlate(f.seq, reply) {
            Correlation::Stale => {
                self.counters.stale_replies = self.counters.stale_replies.saturating_add(1);
            }
            Correlation::ControllerChecksumError => {
                self.in_flight = None;
                self.attempt_failed(f, FailReason::ControllerChecksumError);
            }
            Correlation::Matched => {
                self.in_flight = None;
                match self.handle_matched(f, reply) {
                    // Counted, it would hide a controller that answers nothing else.
                    Ok(()) if matches!(f.op, Op::Display(_)) => {}
                    Ok(()) => self.consecutive_failures = 0,
                    Err(BadPayload) => {
                        self.counters.bad_payloads = self.counters.bad_payloads.saturating_add(1);
                        // Unusable answer to a step that needs its data: same as no answer,
                        // so a broken controller still ends up Down instead of looping.
                        self.attempt_failed(f, FailReason::Timeout);
                    }
                }
            }
        }
    }

    fn handle_matched(&mut self, f: InFlight, reply: &Reply) -> Result<(), BadPayload> {
        let ok = reply.kind == ReplyKind::Ok;
        match f.op {
            Op::RebootResend(kind) => {
                self.reboot_resend = None;
                match kind {
                    TargetKind::Run { current_a, .. } => {
                        let _ = self.current_reply(current_a, reply);
                    }
                    TargetKind::Pause | TargetKind::PauseUnlock => {
                        self.run_command_outcome(run_outcome(ok));
                        // The reboot reset the current to the EEPROM maximum and a pause
                        // target carries none: cap it too, so a wake by the controller
                        // itself before Nova re-pauses runs at the comms-loss value
                        // (change `m1-charge-control`, safety review 6.6 item 2).
                        self.reboot_resend = Some(COMMS_LOSS);
                    }
                }
            }
            Op::Resync(step) => return self.resync_reply(step, f, reply),
            Op::SetVoltage { mv, resync: true } => {
                self.voltage_answered(mv, true, ok);
                self.phase = Phase::Resync(Step::Ge);
            }
            Op::SetVoltage { mv, resync: false } => self.voltage_answered(mv, false, ok),
            Op::SetCurrent(current_a) => {
                let printed = self.current_reply(current_a, reply);
                if ok || printed {
                    self.boot.current_applied_for = Some(current_a);
                    self.boot.current_refused_a = None;
                    self.boot.just_done = Some((JustDone::CurrentSet, self.now_ms));
                } else {
                    // Refused without the current in force: the controller may still run
                    // an older, higher one (a `$SC` whose reply was lost). Nova's current
                    // stays unknown, which holds `$FE` and `$SB` (safety re-pass of
                    // `m1-debug-console`), and the capacity is read at once.
                    self.boot.current_applied_for = None;
                    self.boot.current_refused_a = Some(current_a);
                    self.capacity_read_next();
                }
            }
            Op::Disable(_) => {
                if !ok {
                    self.switch_off.until_ms = 0;
                }
            }
            Op::Sleep | Op::Enable => {
                // Final answer either way (`$NK` with seq is never retried, D5); only a
                // state observed from now on can trigger a corrective re-send.
                self.boot.run_applied = Some(if f.op == Op::Sleep {
                    RunState::Pause
                } else {
                    self.boot.start_failures = 0;
                    RunState::Run
                });
                self.boot.state_since_run_cmd = None;
                self.boot.asleep_locked_read = false;
                self.run_command_outcome(run_outcome(ok));
            }
            Op::FeatureRead => {
                if !ok {
                    self.finish_feature(FeatureOutcome::RejectedByController);
                    return Ok(());
                }
                let settings = typed::settings(&reply.data).map_err(|_| BadPayload)?;
                self.observe_settings(settings);
                self.feature_read(settings.flags);
            }
            Op::FeatureWrite(..) => {
                if ok {
                    self.feature_written(true);
                } else {
                    self.feature_refused();
                }
            }
            Op::HeartbeatClear => {
                self.boot.last_pulse_ms = Some(f.sent_at_ms);
                self.boot.heartbeat_clear_pending = false;
                // The controller stays at the fallback until `$SC` (design D7).
                self.boot.current_applied_for = None;
                let echoed = ok && self.heartbeat_echo_ok(&reply.data);
                if !echoed {
                    self.set_heartbeat_available(false);
                }
            }
            Op::Pulse => {
                // The controller resets its timer on every pulse, `$NK` included.
                self.boot.last_pulse_ms = Some(f.sent_at_ms);
                if !ok {
                    self.boot.heartbeat_clear_pending = true;
                    self.emit(LinkEvent::HeartbeatMissed { while_away: false });
                }
            }
            Op::ClearBootLock => self.boot_lock_reply(reply),
            Op::Console => self.console_replied(reply),
            Op::Installer => self.installer_write_ended(true),
            Op::PutBack(current_a) => {
                // Anything else leaves the maximum just written in force, perhaps (D2).
                if !self.current_reply(current_a, reply) {
                    return Err(BadPayload);
                }
                self.installer_put_back_done();
            }
            Op::InstallerRead(reading) => {
                let parsed = ok && self.installer_replied(reading, &reply.data, f.sent_at_ms);
                if ok && !parsed {
                    self.counters.bad_payloads = self.counters.bad_payloads.saturating_add(1);
                }
                self.installer_read_ended(parsed);
            }
            Op::EnergyRead => return self.energy_replied(reply),
            Op::Display(op) => {
                if !ok {
                    self.display_failed(op);
                }
            }
            Op::Poll(poll) => {
                self.poll_due_ms[poll.index()] = after(self.now_ms, self.poll_period_ms(poll));
                let parsed = ok && self.poll_reply(poll, &reply.data, f.sent_at_ms).is_ok();
                if ok && !parsed {
                    self.counters.bad_payloads = self.counters.bad_payloads.saturating_add(1);
                }
                // `$NK` with seq: final for this period, polled again next period. A `$GS`
                // is also re-read before a pause (design D3): pace and count its failures.
                if poll == Poll::Status && self.phase == Phase::Synced {
                    match (ok, parsed) {
                        (true, true) => self.state_read_refusals = 0,
                        (true, false) => self.state_read_failed(),
                        (false, _) => self.state_read_refused(),
                    }
                }
            }
        }
        Ok(())
    }

    /// Observes the answer to a reading of the installer command, which also stands for the poll of
    /// the same value. `false` if it could not be read.
    fn installer_replied(&mut self, reading: ValueReading, data: &str, sent_at_ms: u64) -> bool {
        match reading {
            ValueReading::Settings => typed::settings(data)
                .map(|settings| self.observe_settings(settings))
                .is_ok(),
            ValueReading::Polled(poll) => {
                self.poll_due_ms[poll.index()] = after(self.now_ms, self.poll_period_ms(poll));
                self.poll_reply(poll, data, sent_at_ms).is_ok()
            }
        }
    }

    /// Reports a `$SC` reply; `true` when it printed the current in force.
    fn current_reply(&mut self, requested_a: u8, reply: &Reply) -> bool {
        let applied_a = match typed::current_result(reply) {
            Ok(CurrentResult::Applied(a) | CurrentResult::Clamped(a)) => Some(a),
            Ok(CurrentResult::Rejected) | Err(_) => None,
        };
        if let Some(a) = applied_a {
            self.observe_capacity(a);
        }
        self.boot.recheck_below = false;
        self.emit(LinkEvent::CurrentApplied {
            requested_a,
            applied_a,
        });
        applied_a.is_some()
    }

    fn boot_lock_reply(&mut self, reply: &Reply) {
        self.boot.start_failures = 0;
        if reply.kind == ReplyKind::Nk {
            self.boot.lock_release_unsupported = true;
            self.emit(LinkEvent::BootLockRefused(BootLockRefusal::NotSupported));
            return;
        }
        match typed::boot_lock(&reply.data) {
            Ok(BootLock::Released) => {
                self.boot.lock_release_done = true;
                self.boot.lock_released_seen = true;
                // The `$SC` right before it counts for the `$FE` right after it.
                self.boot.just_done = Some((JustDone::CurrentSet, self.now_ms));
            }
            // An unreadable answer is treated as a refusal: no blind retry.
            Ok(BootLock::Refused) | Err(_) => {
                self.boot.lock_release_refused = true;
                self.emit(LinkEvent::BootLockRefused(BootLockRefusal::ControllerFault));
            }
        }
    }

    fn heartbeat_echo_ok(&self, data: &str) -> bool {
        typed::heartbeat(data).is_ok_and(|hb| {
            hb.interval_s == u16::from(self.cfg.heartbeat_interval_s)
                && hb.fallback_a == HEARTBEAT_FALLBACK_A
        })
    }

    /// Resync reply handling, including the D5 rejection rules. A first refusal of the step is not
    /// final (change `m2-rapi-late-replies`, design D1); `$SV` does not come here.
    fn resync_reply(&mut self, step: Step, f: InFlight, reply: &Reply) -> Result<(), BadPayload> {
        let ok = reply.kind == ReplyKind::Ok;
        let now = self.now_ms;
        let data = reply.data.as_str();
        if !ok && self.boot.resync_repeat_at_ms.is_none() {
            self.boot.resync_repeat_at_ms = Some(after(now, RESYNC_REPEAT_MS));
            // A refused probe ends `Down`: the controller answers.
            self.phase = Phase::Resync(step);
            return Ok(());
        }
        let next = match step {
            Step::Gv => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let version = typed::version(data).map_err(|_| BadPayload)?;
                if !version.variant.tested() {
                    self.emit(LinkEvent::UntestedController);
                }
                self.snapshot.version = observed(version, now);
                Step::Gy
            }
            Step::Gy => {
                if !ok {
                    self.set_heartbeat_available(false);
                    Step::Sv
                } else {
                    let hb = typed::heartbeat(data).map_err(|_| BadPayload)?;
                    let missed = hb.trigger == HEARTBEAT_MISSED_NOACK;
                    if missed {
                        self.emit(LinkEvent::HeartbeatMissed { while_away: true });
                    }
                    if self.heartbeat_echo_ok(data) {
                        // Configured already: no `$SY`, which would act as a pulse (D7).
                        // A pending miss is cleared once a current-generation target exists.
                        self.boot.heartbeat_clear_pending = missed;
                        self.set_heartbeat_available(true);
                        Step::Sv
                    } else {
                        // Still set after an installer command (`resync_after_installer`). `$SY`
                        // tells the rest.
                        self.boot.heartbeat_available = false;
                        self.snapshot.heartbeat_available = false;
                        Step::Sy
                    }
                }
            }
            Step::Sy => {
                // `$SY <i> 6` resets the controller timer and the missed flag.
                self.boot.last_pulse_ms = Some(f.sent_at_ms);
                let echoed = ok && self.heartbeat_echo_ok(data);
                self.set_heartbeat_available(echoed);
                Step::Sv
            }
            // Unreachable: taken as `Op::SetVoltage`.
            Step::Sv => Step::Ge,
            Step::Ge => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let settings = typed::settings(data).map_err(|_| BadPayload)?;
                self.observe_settings(settings);
                self.report_disabled_safety_checks(settings.flags);
                Step::Gc
            }
            Step::Gc => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let range = typed::current_range(data).map_err(|_| BadPayload)?;
                self.observe_current_range(range);
                Step::Gs
            }
            Step::Gs => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let status = typed::status(data).map_err(|_| BadPayload)?;
                // The boot lock was seen released before a link cut and is shown again:
                // the controller rebooted during the cut (spec "Reboot during a link cut").
                // Or the `$AB` after a boot report was lost (see `status_shows_reboot`).
                let relocked = self.boot.lock_released_seen && status.vflags & VFLAG_BOOT_LOCK != 0;
                let rebooted = relocked || self.boot.boot_reported;
                self.observe_status(status, f.sent_at_ms);
                if rebooted {
                    self.controller_rebooted(true, false);
                } else {
                    self.synced();
                }
                return Ok(());
            }
        };
        self.boot.resync_repeat_at_ms = None;
        self.phase = Phase::Resync(next);
        Ok(())
    }

    pub(super) fn unsupported(&mut self) {
        self.phase = Phase::Unsupported;
        self.end_requests();
        self.installer_link_lost();
        self.emit(LinkEvent::Unsupported);
    }

    pub(super) fn observe_capacity(&mut self, current_a: u8) {
        self.console_note_capacity();
        self.boot.capacity_a = Some(current_a);
        self.snapshot.capacity_a = observed(current_a, self.now_ms);
    }

    fn observe_settings(&mut self, settings: typed::Settings) {
        self.observe_capacity(settings.current_a);
        self.snapshot.settings = observed(settings, self.now_ms);
        self.snapshot.settings_variant = Some(self.snapshot.variant());
    }

    /// Spec "Disabled safety checks are reported": warn only (owner decision Q2).
    fn report_disabled_safety_checks(&mut self, flags: u16) {
        let disabled = variant::disabled_safety_checks(self.snapshot.family(), flags);
        for check in disabled.filter(|c| c.warns_when_off()) {
            self.emit(LinkEvent::SafetyCheckDisabled(check));
        }
    }

    /// `$GS`/`$AT` state: fault edges, below-target re-check and the plug-change `$GC`.
    fn observe_state(&mut self, state: u8) {
        let now = self.now_ms;
        let prev = self.observed_state();
        self.console_note_state(state);
        self.installer_note_state(state);
        self.status_soon_observed();
        self.switch_state_read(state);
        self.snapshot.state = observed(state, now);
        self.boot.state_since_run_cmd = Some(state);
        if is_fault_state(state) {
            self.display.drawn_over();
        }
        self.zero_since_ms = match self.zero_since_ms {
            Some(since) if state == STATE_BOOT && prev == Some(STATE_BOOT) => Some(since),
            _ => (state == STATE_BOOT).then_some(now),
        };
        if let Some(rc) = self.snapshot.run_command.as_mut() {
            if rc.outcome != RunOutcome::Pending {
                rc.active_after_outcome |= is_active(state);
                rc.not_asleep_after_outcome |=
                    state != STATE_SLEEPING && !self.snapshot.own_disabled;
            }
        }
        if prev == Some(state) {
            return;
        }
        // A state change may lift a clamp (D3).
        self.boot.recheck_below = true;
        if is_fault_state(state) {
            self.emit(LinkEvent::Fault(Fault::ControllerState { state }));
            // Kept at the first entry: a fault that comes and goes would push it back for ever.
            self.fault_read_at_ms
                .get_or_insert(after(now, FAULT_READ_DELAY_MS));
        }
        let gc = Poll::CurrentRange.index();
        let plug_change =
            (prev == Some(0x01) && is_plugged(Some(state))) || (is_plugged(prev) && state == 0x01);
        if plug_change {
            // Spec "Polling schedule": `$GC` on every plug/unplug.
            self.poll_due_ms[gc] = now;
        } else if is_plugged(Some(state)) {
            // Keep the 5 s B/C period (D3) when entering B/C from sleep or a fault.
            let active = after(now, self.cfg.polls.current_range_active_ms);
            self.poll_due_ms[gc] = self.poll_due_ms[gc].min(active);
        }
    }

    fn observe_vflags(&mut self, vflags: u16) {
        self.snapshot.vflags = observed(vflags, self.now_ms);
        // Asleep the controller still watches the pilot, so the flag vouches for the cable. In any
        // other state but B and C (switched off, say) the cable may change unseen.
        let same_cable = match self.observed_state() {
            Some(STATE_SLEEPING) => vflags & VFLAG_EV_CONNECTED != 0,
            state => is_plugged(state),
        };
        if !same_cable {
            self.snapshot.cable_at_least_a = None;
        }
        if vflags & VFLAG_IN_MENU != 0 {
            self.display.drawn_over();
        }
        if vflags & VFLAG_BOOT_LOCK != 0 && self.boot.lock_release_done {
            self.boot.relock_seen = true;
        }
    }

    /// `$GC`: capacity, controller maximum change and cable attribution (design D11).
    fn observe_current_range(&mut self, range: typed::CurrentRange) {
        let now = self.now_ms;
        self.observe_capacity(range.current_a);
        self.snapshot.current_range = observed(range, now);
        if self.boot.controller_max_a.is_some_and(|m| m != range.max_a) {
            self.boot.recheck_below = true;
        }
        self.boot.controller_max_a = Some(range.max_a);
        let state = self.observed_state();
        let mut controller_max = range.max_a;
        let mut cable = None;
        if is_plugged(state) {
            // Field 4 is lowered to the PP rating in B/C when PP is active: a value below
            // the one seen unplugged is the cable. A wrong guess only changes the label;
            // both values enter the same min.
            if let Some(unplugged) = self.unplugged_max_a {
                if self.snapshot.pp_auto_ampacity_active() && range.max_a < unplugged {
                    controller_max = unplugged;
                    cable = Some(range.max_a);
                }
            }
            self.snapshot.cable_at_least_a =
                (self.snapshot.pp_auto_ampacity_active() && cable.is_none()).then_some(range.max_a);
        } else if state.is_some() {
            self.unplugged_max_a = Some(range.max_a);
        }
        self.snapshot.controller_max_a = observed(controller_max, now);
        self.snapshot.cable_cap_a = observed(cable, now);
    }

    /// `sent_at_ms`: when the frame this reply answers was handed out.
    fn poll_reply(&mut self, poll: Poll, data: &str, sent_at_ms: u64) -> Result<(), DecodeError> {
        let now = self.now_ms;
        match poll {
            Poll::Meter => {
                let meter = typed::meter(data)?;
                self.snapshot.meter = observed(meter, now);
                let reading = self.voltage_reading(meter.voltage_mv);
                // A `$GG` answered after a boot report is a lost `$AB`, as for `$GS`.
                if self.boot.boot_reported {
                    self.controller_rebooted(true, false);
                } else if reading == Reading::Reboot {
                    self.voltage_detection();
                    self.controller_rebooted(true, false);
                } else {
                    // Seen not rebooted one frame before a synced `$SV` (H2).
                    self.boot.just_done =
                        (reading == Reading::Matches).then_some((JustDone::VoltageMatched, now));
                }
            }
            Poll::Status => {
                let status = typed::status(data)?;
                if self.status_shows_reboot(&status) {
                    self.observe_status(status, sent_at_ms);
                    self.controller_rebooted(true, false);
                    return Ok(());
                }
                self.observe_status(status, sent_at_ms);
                if !is_fault_state(status.state) {
                    self.boot.lock_release_refused = false;
                }
                self.boot.just_done = Some((JustDone::StateRead, now));
                self.installer_reading();
            }
            Poll::Temperatures => {
                self.snapshot.temperatures = observed(typed::temperatures(data)?, now);
            }
            Poll::CurrentRange => self.observe_current_range(typed::current_range(data)?),
            Poll::FaultCounters => {
                self.snapshot.fault_counters = observed(typed::fault_counters(data)?, now);
            }
            Poll::Calibration => {
                self.snapshot.calibration = observed(typed::calibration(data)?, now);
            }
        }
        Ok(())
    }

    /// Design D8 (a) and (c), checked on polled `$GS` replies only: a `$GS` is sent after
    /// the previous command was processed, whereas an `$AT` may predate it. Also any `$GS`
    /// answered after a boot report (`$AT 00`) with no `$AB` handled since: the controller
    /// reads RAPI only once its POST is over, after sending `$AB`, so that `$AB` was lost.
    /// (A non-`UL_COMPLIANT` POST failure reads RAPI before `$AB`: one extra resync.)
    fn status_shows_reboot(&self, status: &typed::Status) -> bool {
        if self.boot.boot_reported {
            return true;
        }
        let relocked = self.boot.lock_released_seen && status.vflags & VFLAG_BOOT_LOCK != 0;
        let elapsed_reset = status.state == STATE_CHARGING
            && self
                .boot
                .charge_elapsed_s
                .is_some_and(|prev| status.elapsed_s < prev);
        relocked || elapsed_reset
    }

    /// A `$GS` reply; `sent_at_ms` is when that `$GS` was sent (`m1-ota` D5 final check).
    fn observe_status(&mut self, status: typed::Status, sent_at_ms: u64) {
        let now = self.now_ms;
        self.snapshot.status_sent_at_ms = Some(sent_at_ms);
        // One frame in flight at a time: the `$GS` answered is the last one sent.
        self.snapshot.status_reply_to = Some(self.status_sends);
        if is_plugged(self.observed_state()) && !is_plugged(Some(status.state)) {
            // The `$AT` of this change was lost: the last `$GC` may be from after it, when the
            // controller no longer lowers its maximum to the cable.
            self.snapshot.cable_at_least_a = None;
        }
        self.observe_state(status.state);
        self.observe_vflags(status.vflags);
        self.switch_status_read(status.state, status.vflags);
        self.boot.lock_release_unanswered = false;
        self.boot.asleep_locked_read = sleeps_until_released(status.state, status.vflags);
        self.snapshot.elapsed_s = observed(status.elapsed_s, now);
        self.boot.charge_elapsed_s = (status.state == STATE_CHARGING).then_some(status.elapsed_s);
        if status.vflags & VFLAG_BOOT_LOCK == 0 {
            self.boot.lock_released_seen = true;
        }
    }
}

/// Final answer to `$FS`/`$FE`: `$NK` with sequence id is a refusal, never retried (D5).
fn run_outcome(ok: bool) -> RunOutcome {
    if ok {
        RunOutcome::Accepted
    } else {
        RunOutcome::Refused
    }
}
