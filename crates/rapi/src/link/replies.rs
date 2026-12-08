//! Inbound frames: replies to the command in flight and asynchronous events.
use super::ops::{Op, Poll, Step};
use super::snapshot::observed;
use super::{
    BootLockRefusal, FailReason, Fault, InFlight, Link, LinkEvent, Phase, RunState, TargetKind,
    VoltageCheck, HEARTBEAT_FALLBACK_A, STATE_CHARGING, VFLAG_BOOT_LOCK,
};
use crate::decode::{correlate, Correlation, DecodeError, Event, Inbound, Reply, ReplyKind};
use crate::typed::{self, BootLock, CurrentResult};

/// `$GY` trigger: a pulse was missed and not acknowledged; the controller is at the
/// fallback current (`HS_MISSEDPULSE_NOACK`).
const HEARTBEAT_MISSED_NOACK: u16 = 2;
/// `$AB` postcodes meaning POST failed (v9 `main.cpp`; 0x11 on SAMD).
const POST_FAILURE_CODES: [u8; 4] = [0x07, 0x08, 0x09, 0x11];

/// A matched reply carried a payload we could not parse.
struct BadPayload;

fn is_fault_state(state: u8) -> bool {
    matches!(state, 0x04..=0x0B | 0x0E..=0x11)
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
                self.controller_rebooted(false);
                if POST_FAILURE_CODES.contains(&boot.postcode) {
                    self.emit(LinkEvent::Fault(Fault::PostFailed {
                        postcode: boot.postcode,
                    }));
                }
            }
            Event::State(at) => {
                let now = self.now_ms;
                self.snapshot.state = observed(at.state, now);
                self.snapshot.vflags = observed(at.vflags, now);
                self.snapshot.capacity_a = observed(at.current_a, now);
                self.boot.capacity_a = Some(at.current_a);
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
                if let TargetKind::Run { current_a } = kind {
                    self.current_reply(current_a, reply);
                }
            }
            Op::Resync(step) => return self.resync_reply(step, f, reply),
            Op::SetCurrent(current_a) => {
                self.current_reply(current_a, reply);
                self.boot.current_applied_for = Some(current_a);
            }
            Op::Sleep => self.boot.run_applied = Some(RunState::Pause),
            Op::Enable => self.boot.run_applied = Some(RunState::Run),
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
            Op::Poll(poll) => {
                self.poll_due_ms[poll.index()] = self.now_ms + self.poll_period_ms(poll);
                if ok && self.poll_reply(poll, &reply.data).is_err() {
                    self.counters.bad_payloads = self.counters.bad_payloads.saturating_add(1);
                }
                // `$NK` with seq: final for this period, polled again next period.
            }
        }
        Ok(())
    }

    fn current_reply(&mut self, requested_a: u8, reply: &Reply) {
        let applied_a = match typed::current_result(reply) {
            Ok(CurrentResult::Applied(a) | CurrentResult::Clamped(a)) => Some(a),
            Ok(CurrentResult::Rejected) | Err(_) => None,
        };
        if let Some(a) = applied_a {
            self.boot.capacity_a = Some(a);
            self.snapshot.capacity_a = observed(a, self.now_ms);
        }
        self.emit(LinkEvent::CurrentApplied {
            requested_a,
            applied_a,
        });
    }

    fn boot_lock_reply(&mut self, reply: &Reply) {
        if reply.kind == ReplyKind::Nk {
            self.boot.lock_release_unsupported = true;
            self.emit(LinkEvent::BootLockRefused(BootLockRefusal::NotSupported));
            return;
        }
        match typed::boot_lock(&reply.data) {
            Ok(BootLock::Released) => {
                self.boot.lock_release_done = true;
                self.boot.lock_released_seen = true;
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

    /// Resync reply handling, including the D5 rejection rules.
    fn resync_reply(&mut self, step: Step, f: InFlight, reply: &Reply) -> Result<(), BadPayload> {
        let ok = reply.kind == ReplyKind::Ok;
        let now = self.now_ms;
        let data = reply.data.as_str();
        let next = match step {
            Step::Gv => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let version = typed::version(data).map_err(|_| BadPayload)?;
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
            Step::Sv => {
                self.boot.voltage = if ok {
                    VoltageCheck::Accepted(self.cfg.voltage_mv)
                } else {
                    VoltageCheck::Skipped
                };
                Step::Ge
            }
            Step::Ge => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let settings = typed::settings(data).map_err(|_| BadPayload)?;
                self.observe_capacity(settings.current_a);
                self.snapshot.settings = observed(settings, now);
                Step::Gc
            }
            Step::Gc => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let range = typed::current_range(data).map_err(|_| BadPayload)?;
                self.observe_capacity(range.current_a);
                self.snapshot.current_range = observed(range, now);
                Step::Gs
            }
            Step::Gs => {
                if !ok {
                    self.unsupported();
                    return Ok(());
                }
                let status = typed::status(data).map_err(|_| BadPayload)?;
                self.observe_status(status);
                self.synced();
                return Ok(());
            }
        };
        self.phase = Phase::Resync(next);
        Ok(())
    }

    fn unsupported(&mut self) {
        self.phase = Phase::Unsupported;
        self.emit(LinkEvent::Unsupported);
    }

    fn observe_capacity(&mut self, current_a: u8) {
        self.boot.capacity_a = Some(current_a);
        self.snapshot.capacity_a = observed(current_a, self.now_ms);
    }

    fn poll_reply(&mut self, poll: Poll, data: &str) -> Result<(), DecodeError> {
        let now = self.now_ms;
        match poll {
            Poll::Meter => {
                let meter = typed::meter(data)?;
                self.snapshot.meter = observed(meter, now);
                if self.voltage_reset_detected(meter.voltage_mv) {
                    self.controller_rebooted(true);
                }
            }
            Poll::Status => {
                let status = typed::status(data)?;
                if self.status_shows_reboot(&status) {
                    self.observe_status(status);
                    self.controller_rebooted(true);
                    return Ok(());
                }
                self.observe_status(status);
                if !is_fault_state(status.state) {
                    self.boot.lock_release_refused = false;
                }
            }
            Poll::Energy => self.snapshot.energy = observed(typed::energy(data)?, now),
            Poll::Temperatures => {
                self.snapshot.temperatures = observed(typed::temperatures(data)?, now);
            }
            Poll::CurrentRange => {
                let range = typed::current_range(data)?;
                self.observe_capacity(range.current_a);
                self.snapshot.current_range = observed(range, now);
            }
        }
        Ok(())
    }

    /// Design D8 (b): `m_Voltage` is volatile and resets to 240000 mV at boot.
    fn voltage_reset_detected(&self, voltage_mv: i32) -> bool {
        match self.boot.voltage {
            VoltageCheck::Accepted(set_mv) => {
                // Negative means "unavailable": no evidence either way.
                u32::try_from(voltage_mv).is_ok_and(|mv| mv != set_mv)
            }
            VoltageCheck::Unknown | VoltageCheck::Skipped => false,
        }
    }

    /// Design D8 (a) and (c), checked on polled `$GS` replies only: a `$GS` is sent after
    /// the previous command was processed, whereas an `$AT` may predate it.
    fn status_shows_reboot(&self, status: &typed::Status) -> bool {
        let relocked = self.boot.lock_released_seen && status.vflags & VFLAG_BOOT_LOCK != 0;
        let elapsed_reset = status.state == STATE_CHARGING
            && self
                .boot
                .charge_elapsed_s
                .is_some_and(|prev| status.elapsed_s < prev);
        relocked || elapsed_reset
    }

    fn observe_status(&mut self, status: typed::Status) {
        let now = self.now_ms;
        self.snapshot.state = observed(status.state, now);
        self.snapshot.vflags = observed(status.vflags, now);
        self.snapshot.elapsed_s = observed(status.elapsed_s, now);
        self.boot.charge_elapsed_s = (status.state == STATE_CHARGING).then_some(status.elapsed_s);
        if status.vflags & VFLAG_BOOT_LOCK == 0 {
            self.boot.lock_released_seen = true;
        }
    }
}
