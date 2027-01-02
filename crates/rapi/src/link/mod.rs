//! Sans-IO RAPI link state machine (change `m1-rapi-link-and-constraints`, design D2–D8;
//! amended by change `m1-charge-control`, design D3/D4).
//!
//! The runtime feeds received bytes, timer ticks and core targets, then calls
//! [`Link::poll_transmit`] and writes the frame it returns to the UART, and drains
//! [`Link::poll_event`]. The next command is chosen inside `poll_transmit`, so the core can
//! update its target from the latest snapshot between an input and the next frame. Time is
//! a monotonic `now_ms` passed in by the caller; a value lower than one already seen is
//! treated as no elapsed time.
//!
//! Ownership: the link owns every RAPI exchange (one command in flight), the per-boot
//! controller facts and the snapshot. The core owns the target and refreshes it at least
//! once per second, tagged with the snapshot's sync generation.
//!
//! Safety rules enforced here (design D7, D8, spec `rapi-link`):
//! - never `$SY 165` or `$SY 0 x`; `$FD` only before a wake that asks for it, right after a `$GS`
//!   that shows the relay open (change `m3-disable-while-paused`, D4);
//! - `$FF B` only for a core request, after a `$GE` read in the same generation; what else the
//!   controller keeps in its EEPROM (`$SC n`, `$SC n M`, `$SL`, `$SA`, `$S0`, `$FC`, every other
//!   `$FF`) and `$FR` only for an installer command, with its grant: once, right after a `$GS`
//!   that allows it (changes `m3-cable-current-detection` and `m3-controller-installer-tools`,
//!   see `installer`). `$FR` is also a console command;
//! - right after an installer write that changes the current, Nova's own current, before any other
//!   frame and until an answer confirms it;
//! - no control frame or pulse from a target of another sync generation, except the
//!   immediate re-send after `$AB` of the target in force, within the permitted current of that
//!   moment (`$SC 6 V` if there is none);
//! - pulses only while synced, with the heartbeat verified in this controller boot and a
//!   current-generation target fresher than the target TTL;
//! - `$SB` last, after heartbeat, voltage and a run target that does not hold the controller
//!   are applied, or under a pause that asks for it, to a controller asleep by Nova's `$FS`
//!   (change `m2-session-limits`, design D4b); right after a `$SC` applied, sent for it even when
//!   nothing changed: the controller may have reset unseen, and `$SB` starts a charge in 0x00
//!   (D4c); `$FE` by the same rule, or right after that `$SB`, and only for a run target marked
//!   wake (D4): the link never resumes on its own;
//! - capacity above the target always corrected, below it never chased (D3);
//! - a stale target never raises the current: no below-target `$SC`, no `$FE`, and any
//!   `$SC` it causes is capped at the 6 A comms-loss value; a capacity above that cap is
//!   lowered to it, not only a capacity above the target. Synced without any
//!   current-generation target for the target TTL, the same correction applies against
//!   the comms-loss value (no `$FS`, `$FE`, `$SB` or pulse);
//! - no `$FS`/`$FE` while the controller reports a fault state or is disabled (0xFF) by someone
//!   else, nor as the re-send after a POST-failure `$AB`; no `$FS` on a state reading older than
//!   `status_ms + reply_timeout_ms` (a `$GS` is read first).
mod config;
mod console;
mod display;
mod energy;
mod events;
mod feature;
mod installer;
#[cfg(test)]
mod installer_tests;
/// The same tests with a display that changes on every turn (`link_support::display_flood_binary`).
#[cfg(test)]
#[allow(clippy::duplicate_mod)]
#[path = "installer_tests.rs"]
mod installer_tests_display_flood;
mod ops;
mod reconcile;
mod replies;
mod snapshot;
mod switch_off;
mod types;
pub mod variant;
mod voltage;

pub use config::{
    LinkConfig, PollPeriods, DEFAULT_REPLY_TIMEOUT_MS, MAX_VOLTAGE_MV, MIN_VOLTAGE_MV,
};
pub use console::{
    ConsoleEffect, ConsoleLimits, ConsoleOutcome, ConsoleRefused, ConsoleRequest, ConsoleResult,
    ConsoleSending, CONSOLE_GAP_MS, CONSOLE_RESTART_WAIT_MS, CONSOLE_RUN_SPACING_MS,
    CONSOLE_SEND_WINDOW_MS,
};
pub use display::{Screen, ScreenText};
pub use energy::EnergyReadError;
pub use events::EVENT_QUEUE_CAP;
pub use installer::{
    InstallerNotSent, InstallerOutcome, INSTALLER_RESTART_SPACING_MS, INSTALLER_RESTART_WAIT_MS,
    INSTALLER_SEND_WINDOW_MS,
};
pub use reconcile::is_fault_state;
pub(crate) use replies::is_plugged;
pub use snapshot::{unplugged_at_rest, vehicle_presence, Observed, Snapshot};
pub use types::{
    BootLockRefusal, CommandKind, Counters, FailReason, Fault, FeatureOutcome, Health, LinkEvent,
    Rejected, RequestId, RunCommand, RunOp, RunOutcome, Start, SwitchOff, Target, TargetKind,
};
pub use variant::{CheckState, Family, SafetyCheck};

use crate::frame::{encode, EncodeError, Frame, SeqId};
use crate::reader::LineReader;
use events::EventQueue;
use feature::FeatureRequest;
use ops::{Op, Step};
pub(crate) use ops::{Poll, ValueReading};
use reconcile::Action;

/// `$GS`/`$AT` vflag: controller locked at boot until `$SB`.
const VFLAG_BOOT_LOCK: u16 = 0x4000;
/// `ECVF_HARD_FAULT`: a fault blocks the main loop of the controller (a stuck relay, a failed
/// self-test). A later `$FS` hides its state behind 0xFE, not this flag.
const VFLAG_HARD_FAULT: u16 = 0x0002;
/// `ECVF_TIMER_ON`: the delay timer is enabled, inside its window or not.
const VFLAG_DELAY_TIMER: u16 = 0x1000;
/// `$GS`/`$AT` vflag `ECVF_CHARGING_ON`: relay closed (v9 `J1772EvseController.h` l.108).
const VFLAG_RELAY_CLOSED: u16 = 0x0040;
/// J1772 state: charging.
const STATE_CHARGING: u8 = 0x03;
/// J1772 state D, vent required (a fault state too).
const STATE_VENT_REQUIRED: u8 = 0x04;
/// J1772 state: sleeping (`$FS`).
const STATE_SLEEPING: u8 = 0xFE;
/// State reported by `$AT` at every controller boot (forced by `Init()`), before `$AB`.
const STATE_BOOT: u8 = 0x00;
/// J1772 state: disabled (`$FD`). Nova sends `$FS`/`$FE` to it only after its own `$FD`.
const STATE_DISABLED: u8 = 0xFF;
/// Minimum spacing between a failed or refused `$GS` and the next one (spec "Pause only on
/// a current state reading").
const STATE_READ_RETRY_MS: u64 = 1000;
/// Wait before the `$GF` that follows a fault: v9 counts a missing ground only after 2 s in the fault
/// (`NO_GND_RECORD_DELAY`; change `m3-controller-health`, F8, D5).
const FAULT_READ_DELAY_MS: u64 = 5000;
/// Greatest age, from its `$GS`, of the reading behind a `$SB` under a pause: a `$SB` that crosses
/// an unseen reset starts a charge that nobody asked for (change `m2-session-limits`, D4b).
const RELEASE_READING_MAX_AGE_MS: u64 = 1000;
/// Greatest age of the reply behind a frame that must follow it directly ([`JustDone`]): the runtime
/// asks for the next frame right after feeding the bytes, so a later call means a stalled turn, and
/// the controller may have reset meanwhile.
const JUST_DONE_MS: u64 = 50;
/// Consecutive `$GS` refusals (`$NK` with sequence id) that mark the controller unsupported.
const STATE_READ_REFUSALS_FOR_UNSUPPORTED: u8 = 3;
/// Wait before a resync command refused once is sent again: the rest of a burst of late answers to
/// an earlier Nova comes while nothing is in flight and is dropped (change `m2-rapi-late-replies`,
/// design D1).
const RESYNC_REPEAT_MS: u64 = 1000;
/// The only heartbeat fallback current Nova configures (spec section 21.5).
const HEARTBEAT_FALLBACK_A: u8 = 6;
/// Post-reboot re-send when Nova has no run target it can vouch for or apply (design D8).
const COMMS_LOSS: TargetKind = TargetKind::Run {
    current_a: HEARTBEAT_FALLBACK_A,
    start: Start::Hold,
};

/// `t + ms`, saturating: a deadline far in the future rather than an overflow panic when
/// the runtime's clock is near `u64::MAX`.
pub(crate) fn after(t: u64, ms: impl Into<u64>) -> u64 {
    t.saturating_add(ms.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Resync(Step),
    Synced,
    Down,
    Unsupported,
}

#[derive(Clone, Copy, Debug)]
struct InFlight {
    op: Op,
    seq: SeqId,
    sent_at_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum VoltageCheck {
    /// `$SV` not answered yet in this boot.
    #[default]
    Unknown,
    /// `$SV` accepted: a `$GG` voltage other than these means the controller rebooted
    /// (change `m2-grid-voltage`, design D3).
    Accepted {
        /// The value of the last `$SV` frame answered `$OK` in this boot.
        reference: u32,
        /// The value of a synced `$SV` that got no final answer since: the controller may
        /// or may not hold it. Re-sent unchanged, so it is the only other value.
        unresolved: Option<u32>,
    },
    /// `$SV` rejected (voltmeter build), rejected or unanswered while synced, or the loop
    /// breaker tripped: no voltage-based reboot detection, no synced `$SV`.
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunState {
    Run,
    Pause,
}

/// Facts valid for one controller boot. Reset on `$AB`, on a detected lost reboot and
/// when the link goes down (the controller may have rebooted unseen).
#[derive(Clone, Copy, Debug, Default)]
struct BootState {
    heartbeat_available: bool,
    /// A missed pulse must be cleared with `$SY <i> 6`, then `$SC` (design D7).
    heartbeat_clear_pending: bool,
    /// Last time the controller heartbeat timer was reset by Nova.
    last_pulse_ms: Option<u64>,
    voltage: VoltageCheck,
    /// Target current for which `$SC n V` got a final answer in this generation: `$OK`, or
    /// `$NK` with the current in force.
    current_applied_for: Option<u8>,
    /// The last `$SC` of this value was answered without a usable value (`$NK` alone, or
    /// unreadable): Nova's current stays unknown and its re-send waits for the rate limit.
    current_refused_a: Option<u8>,
    /// Run state for which `$FS`/`$FE` got a final answer in this generation.
    run_applied: Option<RunState>,
    /// Latest capacity seen in this boot; decides whether `$SC` is a decrease.
    capacity_a: Option<u8>,
    /// Latest `$GC` field 4 in this boot; a change re-allows a below-target `$SC` (D3).
    controller_max_a: Option<u8>,
    /// The state or the controller maximum changed since the last `$SC` reply: a
    /// capacity below the target may be re-requested once (D3).
    recheck_below: bool,
    /// Latest state observed after the last `$FS`/`$FE` reply (`None` until one is).
    state_since_run_cmd: Option<u8>,
    /// The last `$GS` answered after the last `$FS`/`$FE` reply shows 0xFE with the boot lock and
    /// the delay timer off, and so does every `$AT` since; no console frame was sent since: it still
    /// sleeps by that `$FS`.
    asleep_locked_read: bool,
    /// The boot lock was seen released (`$SB` accepted or vflag 0x4000 clear).
    lock_released_seen: bool,
    /// `$SB` accepted in this generation.
    lock_release_done: bool,
    /// A reading received after `$SB` was accepted shows the lock again: the controller
    /// rebooted unseen (lost `$AB`). Readings arrive in wire order, so such a reading left
    /// the controller after `$SB` was processed. `$FE` waits for the resync.
    relock_seen: bool,
    /// `$SB` refused with `$OK 1`; cleared by a `$GS` without fault.
    lock_release_refused: bool,
    /// `$SB` rejected with `$NK`: not compiled in.
    lock_release_unsupported: bool,
    /// `$AT 00` received and no reboot handled since: the controller is in its POST and
    /// reads RAPI only after `$AB`, in its boot-lock loop. A `$SB` sent now would run
    /// there, before the post-boot re-send and resync (design D8), so none is sent. Ends
    /// with this `BootState`: `$AB`, or a lost reboot detected, which a `$GS` or `$GG` answered
    /// after this report shows. Also set by another `$AT` that shows the boot lock again
    /// after it was seen released: a reboot whose `$AT 00` and `$AB` were lost.
    boot_reported: bool,
    /// A `$SB` got no answer (timeout or bare `$NK`): no retry before a `$GS` is answered
    /// after it. A controller that reset meanwhile buffers frames from the opening of its
    /// serial port, about 1.5 s before its `$AT 00` (v9 `main.cpp` l.2487, then
    /// `OnboardDisplay::Init`), and runs them right after `$AB`; that `$GS` is answered
    /// only after its `$AT 00`, which `boot_reported` then shows.
    lock_release_unanswered: bool,
    /// `$SB` and `$FE` attempts without an answer since the last answered one.
    start_failures: u8,
    /// Elapsed time of the last `$GS` in state 0x03, while no other state was seen.
    charge_elapsed_s: Option<u32>,
    /// When the last `$SV` of this boot was sent, resync one included (re-send spacing).
    voltage_sent_ms: Option<u64>,
    /// Synced `$SV` frames in a row without a final answer.
    voltage_unanswered: u8,
    /// The exchange that just ended and when, see [`Link::just_done`]. Closed by the next
    /// `poll_transmit`, whatever it takes.
    just_done: Option<(JustDone, u64)>,
    /// The current resync step was refused once, maybe by a late answer to an earlier Nova: its
    /// command leaves again at this time, and a second refusal is final. Ends with the step or this
    /// `BootState`, never with a failed attempt: a controller that alternates the two would never be
    /// reported.
    resync_repeat_at_ms: Option<u64>,
}

/// An exchange that one frame must follow directly: the controller may reset unseen after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JustDone {
    /// A `$GG` that matched the voltage check: a synced `$SV` may follow (change
    /// `m2-grid-voltage`, design D3, "A synced SV follows a matching GG").
    VoltageMatched,
    /// A `$SC` applied, or the `$SB` accepted right after it: `$SB` or `$FE` may follow (change
    /// `m2-session-limits`, design D4c).
    CurrentSet,
    /// A polled `$GS`: the installer command that asked for it may follow (change
    /// `m3-cable-current-detection`, D2).
    StateRead,
}

/// The RAPI link. See the module documentation.
#[derive(Debug)]
pub struct Link {
    cfg: LinkConfig,
    reader: LineReader,
    now_ms: u64,
    next_seq: SeqId,
    in_flight: Option<InFlight>,
    events: EventQueue,
    counters: Counters,
    phase: Phase,
    consecutive_failures: u8,
    next_probe_ms: u64,
    generation: u32,
    /// Last accepted target. Survives `$AB` and resync; used by the post-`$AB` re-send.
    target: Option<Target>,
    /// Time of the last accepted target, or of the last sync if none since.
    target_ref_ms: u64,
    target_stale_reported: bool,
    reboot_resend: Option<TargetKind>,
    boot: BootState,
    poll_due_ms: [u64; Poll::ALL.len()],
    /// The `$GF` that follows a fault is due then, whatever `poll_due_ms` says: neither a resync
    /// nor the answer to an earlier `$GF` moves it, only a `$GF` sent from that time on ends it. An
    /// earlier `$GF` that fails makes it wait for a `$GG` (change `m3-controller-health`, design D5).
    fault_read_at_ms: Option<u64>,
    snapshot: Snapshot,
    /// Last `$SC n V` sent (value, time): rate limit of above-target corrections.
    last_current_cmd: Option<(u8, u64)>,
    /// Last `$FS`/`$FE` sent: rate limit of run-state corrections.
    last_run_cmd_ms: Option<u64>,
    /// `$GC` field 4 seen outside states B/C: the configured maximum (design D11).
    unplugged_max_a: Option<u8>,
    feature: Option<FeatureRequest>,
    next_request_id: u32,
    /// No `$GS` before this time: the last one failed or was refused (design D3).
    state_read_retry_at_ms: u64,
    /// Since when the state readings show 0x00 without a break: `Enable()` passes through
    /// 0x00 for 250 ms before the awake state (v9 `J1772EvseController.cpp` l.711-727,
    /// `open_evse.h` l.548), so a pause re-reads it before taking it as asleep or not.
    zero_since_ms: Option<u64>,
    /// Consecutive `$GS` polls answered `$NK` with sequence id.
    state_read_refusals: u8,
    /// An immediate `$GS` was asked for ([`Link::request_status_now`]) and not sent yet.
    status_now: bool,
    /// A low-priority `$GS` was asked for at this time ([`Link::request_status_soon`]) and
    /// neither sent nor made needless by a later reading yet.
    status_soon: Option<u64>,
    /// `$GS` frames sent, polled and resync alike ([`Link::status_sends`]).
    status_sends: u64,
    /// A target not marked wake was accepted since the last `$FE` was sent: a later wake
    /// target is a new resume decision, so a final `$FE` answer no longer blocks it.
    wake_rearmed: bool,
    /// The `$FD` before a wake (change `m3-disable-while-paused`).
    switch_off: switch_off::SwitchState,
    /// The debug-console command and its bookkeeping (change `m1-debug-console`).
    console: console::ConsoleState,
    /// The on-request `$GU` read (change `m2-phases-energy-meter`).
    energy_read: energy::EnergyReadState,
    /// The installer command (change `m3-cable-current-detection`).
    installer: installer::InstallerState,
    /// The display of the controller (change `m4-controller-display`).
    display: display::DisplayState,
    /// The effective grid voltage ([`Link::set_voltage`]), in range.
    voltage_mv: u32,
    /// The voltage check loop breaker; survives every controller boot (design D3).
    voltage_breaker: voltage::Breaker,
}

impl Link {
    /// A new link starts syncing; the first frame (`$GV`) is produced by the first call
    /// that passes the time in.
    pub fn new(config: LinkConfig) -> Link {
        let cfg = config.sanitized();
        Link {
            cfg,
            reader: LineReader::new(),
            now_ms: 0,
            next_seq: SeqId::FIRST,
            in_flight: None,
            events: EventQueue::default(),
            counters: Counters::default(),
            phase: Phase::Resync(Step::Gv),
            consecutive_failures: 0,
            next_probe_ms: 0,
            generation: 0,
            target: None,
            target_ref_ms: 0,
            target_stale_reported: false,
            reboot_resend: None,
            boot: BootState::default(),
            poll_due_ms: [0; Poll::ALL.len()],
            fault_read_at_ms: None,
            snapshot: Snapshot::default(),
            last_current_cmd: None,
            last_run_cmd_ms: None,
            unplugged_max_a: None,
            feature: None,
            next_request_id: 0,
            state_read_retry_at_ms: 0,
            zero_since_ms: None,
            state_read_refusals: 0,
            status_now: false,
            status_soon: None,
            status_sends: 0,
            wake_rearmed: false,
            switch_off: switch_off::SwitchState::default(),
            console: console::ConsoleState::default(),
            energy_read: energy::EnergyReadState::default(),
            installer: installer::InstallerState::default(),
            display: display::DisplayState::default(),
            voltage_mv: cfg.voltage_mv,
            voltage_breaker: voltage::Breaker::default(),
        }
    }

    pub fn config(&self) -> &LinkConfig {
        &self.cfg
    }

    /// Feed bytes received from the UART.
    pub fn handle_bytes(&mut self, now_ms: u64, rx: &[u8]) {
        self.advance_clock(now_ms);
        for &byte in rx {
            let decoded = match self.reader.push(byte) {
                Some(line) => crate::decode::decode(line),
                None => continue,
            };
            self.snapshot.heard = true;
            self.handle_inbound(decoded);
        }
        self.check_timers();
    }

    /// Call at [`Link::next_deadline_ms`] (or any time).
    pub fn handle_tick(&mut self, now_ms: u64) {
        self.advance_clock(now_ms);
        self.check_timers();
    }

    /// Set the desired controller state. Ignored (and counted) unless the link is synced
    /// and `target.generation` is the current sync generation (design D3). Only the target
    /// in force when the next frame is taken counts (spec "Next command is chosen when the
    /// frame is taken").
    pub fn set_target(&mut self, now_ms: u64, target: Target) {
        self.advance_clock(now_ms);
        let target = normalize(target);
        if self.phase == Phase::Synced && target.generation == self.generation {
            let awake = self.observed_state().is_some() && !self.asleep();
            if matches!(target.kind, TargetKind::Run { .. })
                && self.boot.run_applied.is_none()
                && awake
            {
                // Already running when the run target arrives: a later sleep of the
                // controller's own (local button, its limits) is not undone by the link.
                self.boot.run_applied = Some(RunState::Run);
            }
            if !matches!(target.kind, TargetKind::Run { start, .. } if start.wakes()) {
                self.wake_rearmed = true;
                self.switch_off.reads = 0;
                self.switch_off.checked = false;
                self.switch_off.stopped = false;
            }
            self.target = Some(target);
            self.target_ref_ms = self.now_ms;
            self.target_stale_reported = false;
        } else {
            self.counters.ignored_targets = self.counters.ignored_targets.saturating_add(1);
        }
        self.check_timers();
    }

    /// The next frame to write to the UART, if any; write it at once. At most one command
    /// is outstanding. The command is chosen here, from the target in force and the
    /// controller state at `now_ms`, and its reply timer starts now (change
    /// `m1-charge-control`, design D3): a target set after an input and before this call
    /// replaces anything derived from the previous one.
    pub fn poll_transmit(&mut self, now_ms: u64) -> Option<Frame> {
        self.advance_clock(now_ms);
        self.check_timers();
        self.schedule()
    }

    /// Asks for a `$GS` as the next frame once the command in flight (if any) is done, ahead of
    /// every other synced operation (`m1-ota` design D5, final check of a foreign switch). Read
    /// only: it adds no kind of command. The reading carries its receive time in
    /// [`Snapshot::state`], and the send time of its `$GS` in [`Snapshot::status_sent_at_ms`]: a
    /// `$GS` already in flight at `now_ms` is answered with a reading that may predate the
    /// request, so the check accepts only a send time at or after it. It waits for the `$GS` retry spacing after a failed read, and is
    /// dropped once a `$GS` is sent; while the link is not synced the resync reads the state
    /// itself.
    pub fn request_status_now(&mut self, now_ms: u64) {
        self.advance_clock(now_ms);
        self.status_now = true;
    }

    /// How many `$GS` frames were sent so far. Read before [`Link::request_status_now`]: a reply
    /// whose [`Snapshot::status_reply_to`] is above it answers a `$GS` sent after the request.
    pub fn status_sends(&self) -> u64 {
        self.status_sends
    }

    pub fn poll_event(&mut self) -> Option<LinkEvent> {
        self.events.pop()
    }

    /// When [`Link::handle_tick`] must be called next, absent other input.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let mut deadline: Option<u64> = None;
        let mut consider = |t: u64| deadline = Some(deadline.map_or(t, |d| d.min(t)));
        if self.phase == Phase::Synced && !self.target_stale_reported {
            consider(after(self.target_ref_ms, self.cfg.target_ttl_ms));
        }
        self.console_deadlines(&mut consider);
        self.installer_deadline()
            .into_iter()
            .for_each(&mut consider);
        if let Some(f) = self.in_flight {
            consider(after(f.sent_at_ms, self.cfg.reply_timeout_ms));
            return deadline;
        }
        if self.pick().is_some() {
            // A frame is ready: the runtime must call `poll_transmit` now.
            consider(self.now_ms);
        }
        match self.phase {
            Phase::Down => consider(self.next_probe_ms),
            Phase::Synced => {
                // A rate-limited correction becomes due, or the `$SC` before a `$SB`.
                let correction = self.control_target().and_then(|k| self.reconcile(k));
                for a in [correction, self.boot_lock_release()].into_iter().flatten() {
                    if a.ready_at_ms > self.now_ms {
                        consider(a.ready_at_ms);
                    }
                }
                if self.heartbeat_allowed() && !self.boot.heartbeat_clear_pending {
                    if let Some(last) = self.boot.last_pulse_ms {
                        consider(after(last, self.cfg.pulse_period_ms()));
                    }
                }
                if let Some(due) = Poll::ALL.into_iter().map(|p| self.poll_ready_at(p)).min() {
                    consider(due);
                }
                if self.state_read_retry_at_ms > self.now_ms {
                    // A pause waiting for its `$GS` re-read.
                    consider(self.state_read_retry_at_ms);
                }
                if let Some((_, at_ms)) = self.display_next() {
                    consider(at_ms);
                }
            }
            Phase::Resync(_) => {
                if let Some(at) = self.resync_wait_until() {
                    consider(at);
                }
            }
            Phase::Unsupported => {}
        }
        deadline
    }

    /// When the frame awaiting its reply was handed out by `poll_transmit`, if one is. A runtime
    /// that sees this change across `handle_bytes` knows the reply arrived (the firmware's
    /// test-hook round-trip figure; read-only diagnostics).
    pub fn in_flight_sent_at_ms(&self) -> Option<u64> {
        self.in_flight.map(|f| f.sent_at_ms)
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// The target current of the last `$SC n V` that the controller answered to with the current it
    /// applies, `None` when Nova does not know what the controller holds (no answer yet in this
    /// generation, a failure, a reboot). The current applied is [`Snapshot::capacity_a`]. For display
    /// only (change `m3-controller-health`, design D7).
    pub fn current_applied_for(&self) -> Option<u8> {
        self.boot.current_applied_for
    }

    pub fn health(&self) -> Health {
        match self.phase {
            Phase::Resync(_) => Health::Syncing,
            Phase::Synced => Health::Up,
            Phase::Down => Health::Down,
            Phase::Unsupported => Health::Unsupported,
        }
    }

    /// The last accepted target (it may belong to an older generation).
    pub fn target_in_force(&self) -> Option<Target> {
        self.target
    }

    pub fn counters(&self) -> Counters {
        Counters {
            over_long_lines: self.reader.dropped_lines(),
            events_dropped: self.events.dropped(),
            ..self.counters
        }
    }

    fn advance_clock(&mut self, now_ms: u64) {
        self.now_ms = self.now_ms.max(now_ms);
    }

    fn emit(&mut self, event: LinkEvent) {
        self.events.push(event);
    }

    fn check_timers(&mut self) {
        if let Some(f) = self.in_flight {
            if self.now_ms >= after(f.sent_at_ms, self.cfg.reply_timeout_ms) {
                self.in_flight = None;
                self.attempt_failed(f, FailReason::Timeout);
            }
        }
        self.console_timers();
        self.installer_timers();
        if self.phase == Phase::Synced && !self.target_stale_reported && !self.target_fresh() {
            self.target_stale_reported = true;
            self.emit(LinkEvent::TargetStale);
        }
    }

    /// Timeout or bare `$NK` (design D5). The scheduler picks again; nothing is re-sent
    /// from the failed frame.
    fn attempt_failed(&mut self, f: InFlight, reason: FailReason) {
        match f.op {
            Op::FeatureWrite(..) => self.feature_written(false),
            Op::Sleep | Op::RebootResend(TargetKind::Pause | TargetKind::PauseUnlock) => {
                self.run_command_outcome(RunOutcome::Unconfirmed);
            }
            Op::Enable => {
                self.boot.start_failures = self.boot.start_failures.saturating_add(1);
                self.run_command_outcome(RunOutcome::Unconfirmed);
            }
            Op::SetCurrent(_) | Op::PutBack(_) | Op::RebootResend(TargetKind::Run { .. }) => {
                // The controller may have run it (only the reply was lost): the current it
                // holds is unknown, so no target, even the value applied before, matches
                // it until a `$SC` is answered, and `reconcile_current` sends that one as a
                // decrease (an unknown capacity), before a due pulse, at once.
                self.boot.current_applied_for = None;
                self.boot.current_refused_a = None;
                self.boot.capacity_a = None;
                // The first re-send may be a target in force while synced. No retry is: the
                // link takes no new target before the resync.
                if let Some(TargetKind::Run { current_a, .. }) = &mut self.reboot_resend {
                    *current_a = (*current_a).min(HEARTBEAT_FALLBACK_A);
                }
                if matches!(f.op, Op::PutBack(_)) {
                    self.installer_put_back_failed();
                }
            }
            Op::Poll(Poll::Status) => self.state_read_failed(),
            Op::Poll(poll) => self.put_off(poll),
            Op::InstallerRead(reading) => {
                if let ValueReading::Polled(poll) = reading {
                    self.put_off(poll);
                }
                self.installer_read_ended(false);
            }
            Op::SetVoltage { mv, resync: false } => self.voltage_unanswered(mv),
            Op::EnergyRead => self.energy_attempt_failed(),
            // `$FR` has no reply: not a failure, and the wait for the start goes on.
            Op::Installer if self.controller_restarting() => return,
            // The display tells nothing of the link.
            Op::Display(op) => return self.display_failed(op),
            Op::Installer => self.installer_write_ended(false),
            Op::Console => {
                // An `$FR` past its reply timeout waits for `$AB` and is not a failure.
                if self.console_attempt_failed(reason == FailReason::Timeout) {
                    return;
                }
            }
            Op::ClearBootLock => {
                self.boot.lock_release_unanswered = true;
                self.boot.start_failures = self.boot.start_failures.saturating_add(1);
                // The `$GS` that re-allows `$SB` is due at once.
                self.poll_due_ms[Poll::Status.index()] = self.now_ms;
            }
            _ => {}
        }
        if self.phase == Phase::Down {
            self.next_probe_ms = after(f.sent_at_ms, self.cfg.probe_period_ms);
            return;
        }
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        // The `$GS` answered between two `$SB` attempts, and the `$SC` before each `$SB` and
        // `$FE`, reset `consecutive_failures`: without their own count, one that is never
        // answered would be retried with no end instead of taking the link down.
        let failures = self.consecutive_failures.max(self.boot.start_failures);
        if failures >= self.cfg.failures_for_down {
            self.emit(LinkEvent::CommandFailed {
                command: f.op.kind(),
                reason,
            });
            self.go_down();
        }
    }

    /// A `$GF` or `$GA` without an answer is not due again at once: other answers come before the
    /// next one, so that a controller that never answers it does not take the link down (change
    /// `m3-controller-health`, design D5). The reading after a fault too: one meter period later, a
    /// `$GG` is always due before it, even one that is lost and sent again.
    fn put_off(&mut self, poll: Poll) {
        if !matches!(poll, Poll::FaultCounters | Poll::Calibration) {
            return;
        }
        self.poll_due_ms[poll.index()] = after(self.now_ms, self.poll_period_ms(poll));
        if poll == Poll::FaultCounters {
            let after_meter = after(self.now_ms, self.poll_period_ms(Poll::Meter));
            self.fault_read_at_ms = self.fault_read_at_ms.map(|at| at.max(after_meter));
        }
    }

    fn go_down(&mut self) {
        self.phase = Phase::Down;
        self.consecutive_failures = 0;
        self.next_probe_ms = after(self.now_ms, self.cfg.probe_period_ms);
        // While down only the probe may be sent (spec "Link down after consecutive
        // failures"); the resync re-applies the target once a new one arrives.
        self.reboot_resend = None;
        self.reset_boot_unless_seen();
        self.end_requests();
        self.installer_link_lost();
        self.emit(LinkEvent::Down);
    }

    /// Forgets the boot when the controller may have rebooted unseen (a link cut, an installer
    /// command). One fact survives: a boot lock seen released before, and shown again by the resync
    /// `$GS`, is a reboot (change `m1-charge-control`, spec "Reboot during a link cut"). So does a
    /// boot report not followed by its `$AB`: the resync `$GS` then shows the reboot
    /// (`boot_reported`).
    fn reset_boot_unless_seen(&mut self) {
        let BootState {
            lock_released_seen,
            boot_reported,
            ..
        } = self.boot;
        self.reset_boot();
        self.boot.lock_released_seen = lock_released_seen;
        self.boot.boot_reported = boot_reported;
    }

    /// The core's feature request, the console command and the energy read end with the sync.
    fn end_requests(&mut self) {
        self.finish_feature(FeatureOutcome::Failed);
        self.console_link_lost();
        self.energy_link_lost();
    }

    /// The third way into a resync, after an installer command (change
    /// `m3-cable-current-detection`, D3): at once, so that no poll goes between the write and `$GV`.
    /// The heartbeat stays as verified until `$GY` is answered: a gate of the charger that closes
    /// would cancel a resume in progress. No pulse leaves before the sync all the same.
    fn resync_after_installer(&mut self) {
        let heartbeat_available = self.boot.heartbeat_available;
        self.reset_boot_unless_seen();
        self.boot.heartbeat_available = heartbeat_available;
        self.snapshot.heartbeat_available = heartbeat_available;
        self.end_requests();
        self.phase = Phase::Resync(Step::Gv);
        self.emit(LinkEvent::InstallerResync);
    }

    /// `$AB`, or a reboot inferred while synced (design D8). `post_failed`: the `$AB`
    /// postcode reports a POST failure.
    fn controller_rebooted(&mut self, lost_notice: bool, post_failed: bool) {
        if let Some(f) = self.in_flight.take() {
            self.emit(LinkEvent::CommandFailed {
                command: f.op.kind(),
                reason: FailReason::ControllerRebooted,
            });
        }
        self.console_rebooted(lost_notice);
        self.energy_link_lost();
        self.installer_rebooted();
        self.emit(LinkEvent::ControllerRebooted { lost_notice });
        // Re-send the target in force at once (D8). Unless it is a fresh target of the
        // current generation while synced, Nova cannot vouch for it (link down or
        // resyncing, core stalled): a run target is re-sent at the comms-loss value only,
        // never as an older, higher decision.
        let vouched = self.current_target().is_some() && self.target_fresh();
        // No `$FS` after a POST failure: under `UL_COMPLIANT` (`open_evse.h` ~l.183) the
        // controller stays in POST but still serves RAPI, and `$FS` would clear the fault
        // (see `pick`). Nor after a lost `$AB`: the post-reboot state (a POST failure
        // maybe) is unknown until the resync reads `$GS`, which then applies `$FS`.
        // `$SC 6 V` instead: it never clears a fault.
        self.reboot_resend = Some(match self.target.map(|t| t.kind) {
            Some(TargetKind::Run { current_a, start }) if !vouched => TargetKind::Run {
                current_a: current_a.min(HEARTBEAT_FALLBACK_A),
                start,
            },
            Some(TargetKind::Pause | TargetKind::PauseUnlock) if post_failed || lost_notice => {
                COMMS_LOSS
            }
            Some(kind) => kind,
            // Nova just started: with the boot lock off the controller would otherwise
            // charge at its EEPROM maximum until the resync and the first target.
            None => COMMS_LOSS,
        });
        self.reset_boot();
        // A new controller boot: the previous boot's `$FS`/`$FE` says nothing about it.
        self.snapshot.run_command = None;
        self.snapshot.switching_off = false;
        self.finish_feature(FeatureOutcome::Failed);
        self.phase = Phase::Resync(Step::Gv);
    }

    fn reset_boot(&mut self) {
        self.boot = BootState::default();
        self.snapshot.heartbeat_available = false;
        self.snapshot.cable_at_least_a = None;
    }

    fn set_heartbeat_available(&mut self, available: bool) {
        self.boot.heartbeat_available = available;
        self.snapshot.heartbeat_available = available;
        if !available {
            self.emit(LinkEvent::HeartbeatUnavailable);
        }
    }

    fn synced(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.snapshot.sync_generation = self.generation;
        self.phase = Phase::Synced;
        self.target_ref_ms = self.now_ms;
        self.target_stale_reported = false;
        // A new generation re-applies the next target from scratch (design D3).
        self.boot.current_applied_for = None;
        self.boot.run_applied = None;
        self.boot.lock_release_done = false;
        self.boot.lock_release_refused = false;
        self.boot.resync_repeat_at_ms = None;
        self.state_read_refusals = 0;
        self.display.forget();
        // Requests belong to one generation; resyncs are preceded by a cancel anyway.
        self.finish_feature(FeatureOutcome::Failed);
        self.installer_read_back();
        for poll in Poll::ALL {
            let due = match poll {
                // Just read by the resync.
                Poll::Status | Poll::CurrentRange => after(self.now_ms, self.poll_period_ms(poll)),
                Poll::Meter | Poll::Temperatures | Poll::FaultCounters | Poll::Calibration => {
                    self.now_ms
                }
            };
            self.poll_due_ms[poll.index()] = due;
        }
        self.emit(LinkEvent::Synced {
            generation: self.generation,
        });
    }

    fn poll_period_ms(&self, poll: Poll) -> u64 {
        let p = &self.cfg.polls;
        let ms = match poll {
            Poll::Meter => p.meter_ms,
            Poll::Status => p.status_ms,
            Poll::Temperatures => p.temperatures_ms,
            Poll::FaultCounters | Poll::Calibration => p.fault_counters_ms,
            Poll::CurrentRange => {
                let state = self.snapshot.state.map(|s| s.value);
                if matches!(state, Some(0x02 | 0x03)) {
                    p.current_range_active_ms
                } else {
                    p.current_range_idle_ms
                }
            }
        };
        u64::from(ms)
    }

    /// The target in force if it belongs to the current generation and the link is synced.
    fn current_target(&self) -> Option<TargetKind> {
        match self.target {
            Some(t) if self.phase == Phase::Synced && t.generation == self.generation => {
                Some(t.kind)
            }
            _ => None,
        }
    }

    /// The target the link reconciles the controller with: the current-generation target,
    /// or, once synced without one for the target TTL (counted from the sync, so a core
    /// that answers the sync in time triggers nothing), the comms-loss value. That
    /// synthetic target is a held 6 A run: decreases only (an increase needs a fresh
    /// target), never `$FS`, `$FE`, `$SB` or a pulse, which all check the core's own
    /// target; a real target takes over at once.
    fn control_target(&self) -> Option<TargetKind> {
        match self.current_target() {
            Some(kind) => Some(kind),
            None if self.phase == Phase::Synced && !self.target_fresh() => Some(COMMS_LOSS),
            None => None,
        }
    }

    fn target_fresh(&self) -> bool {
        self.now_ms.saturating_sub(self.target_ref_ms) < u64::from(self.cfg.target_ttl_ms)
    }

    /// A pulse (or a `$SY <i> 6` clear, which resets the controller timer too) means "Nova
    /// is in control": synced, heartbeat verified, fresh current-generation target (D7).
    fn heartbeat_allowed(&self) -> bool {
        self.boot.heartbeat_available && self.current_target().is_some() && self.target_fresh()
    }

    /// Take the next command, if any (only from `poll_transmit`: the frame must be sent).
    #[must_use]
    fn schedule(&mut self) -> Option<Frame> {
        if self.in_flight.is_some() {
            self.console_no_frame();
            return None;
        }
        let picked = self.pick();
        // The slot right after that exchange is this one only.
        self.boot.just_done = None;
        let Some(op) = picked else {
            self.console_no_frame();
            return None;
        };
        let seq = self.next_seq;
        // A read the console's pick asks for, whichever slot picked it (design D5).
        let console_read = matches!(op, Op::Poll(_)) && self.console_pick() == Some(op);
        let encoded = match op {
            // The console guards are checked once more here, at the moment of sending.
            Op::Console => match self.console_take(seq) {
                Some(frame) => {
                    // It may wake the controller.
                    self.boot.asleep_locked_read = false;
                    Ok(frame)
                }
                // Ended without a frame: the next operation, if any, takes the slot.
                None => return self.schedule(),
            },
            // So are those of an installer command.
            Op::Installer => match self.installer_take(seq) {
                Some(frame) => {
                    // As a console `$FR`, one of the installer wakes the controller.
                    self.boot.asleep_locked_read = false;
                    Ok(frame)
                }
                None => return self.schedule(),
            },
            Op::Display(op) => self
                .display_command(op)
                .map_or(Err(EncodeError::InvalidArgument), |c| encode(&c, seq)),
            _ => op
                .command(&self.cfg)
                .map_or(Err(EncodeError::InvalidArgument), |c| encode(&c, seq)),
        };
        match encoded {
            Ok(frame) => {
                self.next_seq = seq.next();
                self.control_sent(op);
                self.console_frame_picked(op);
                self.energy_frame_picked(op);
                if let Op::Display(op) = op {
                    self.display_sent(op);
                }
                if let (true, Op::Poll(poll)) = (console_read, op) {
                    self.console_read_sent(poll);
                }
                self.in_flight = Some(InFlight {
                    op,
                    seq,
                    sent_at_ms: self.now_ms,
                });
                Some(frame)
            }
            Err(_) => {
                debug_assert!(false, "link op {op:?} failed to encode");
                self.next_seq = seq.next();
                self.encode_failed(op, seq);
                self.console_no_frame();
                None
            }
        }
    }

    /// Unreachable by construction. Counted as a failed attempt so the normal retry and
    /// `Down` path applies, instead of `pick` returning the same op forever.
    fn encode_failed(&mut self, op: Op, seq: SeqId) {
        self.counters.encode_errors = self.counters.encode_errors.saturating_add(1);
        self.attempt_failed(
            InFlight {
                op,
                seq,
                sent_at_ms: self.now_ms,
            },
            FailReason::Timeout,
        );
    }

    /// Design D4 priority order. Re-evaluated after every completion or failed attempt.
    fn pick(&self) -> Option<Op> {
        // Never with a `reboot_resend`: a reboot ends it.
        if let Some(op) = self.installer_put_back() {
            return Some(op);
        }
        if let Some(kind) = self.reboot_resend {
            // No `$FS` into a fault, whether observed before the reboot (lost-reboot `$GS`)
            // or reported while the re-send is retried: v9 `Sleep()` turns any state, a
            // POST failure included, into sleeping, i.e. a fault clear by RAPI.
            let in_fault = self.observed_state().is_some_and(reconcile::is_fault_state);
            let kind = match kind {
                TargetKind::Pause | TargetKind::PauseUnlock if in_fault => COMMS_LOSS,
                // The target is the one of the turn before the reboot was seen: the permitted
                // current may have fallen since. 6 A at least: a pause follows in the resync.
                TargetKind::Run { current_a, start } => TargetKind::Run {
                    current_a: self.within_permitted(current_a),
                    start,
                },
                kind => kind,
            };
            return Some(Op::RebootResend(kind));
        }
        match self.phase {
            Phase::Unsupported => None,
            Phase::Down => (self.now_ms >= self.next_probe_ms).then_some(Op::Resync(Step::Gv)),
            Phase::Resync(_) if self.resync_wait_until().is_some() => None,
            Phase::Resync(Step::Sv) => Some(Op::SetVoltage {
                mv: voltage::sent_value(self.voltage_mv),
                resync: true,
            }),
            Phase::Resync(step) => Some(Op::Resync(step)),
            Phase::Synced => self.pick_synced(),
        }
    }

    /// `current_a`, or the permitted current if it is lower, 6 A at least.
    fn within_permitted(&self, current_a: u8) -> u8 {
        self.effective_cap_a().map_or(current_a, |cap_a| {
            current_a.min(cap_a.max(HEARTBEAT_FALLBACK_A))
        })
    }

    /// When the resync command refused once leaves again, while that is still to come.
    fn resync_wait_until(&self) -> Option<u64> {
        self.boot.resync_repeat_at_ms.filter(|at| *at > self.now_ms)
    }

    fn pick_synced(&self) -> Option<Op> {
        let status_due = self.status_now || self.console_readback_due();
        if status_due && self.now_ms >= self.state_read_retry_at_ms {
            return Some(Op::Poll(Poll::Status));
        }
        let target = self.control_target();
        if let Some(op) = target.and_then(|k| self.control_op(k, true)) {
            return Some(op);
        }
        if self.heartbeat_allowed() {
            if self.boot.heartbeat_clear_pending {
                return Some(Op::HeartbeatClear);
            }
            let due = self
                .boot
                .last_pulse_ms
                .is_none_or(|last| self.now_ms >= after(last, self.cfg.pulse_period_ms()));
            if due {
                return Some(Op::Pulse);
            }
        }
        // A stale target never raises the current: after the heartbeat fallback the
        // controller is at 6 A, and `SetCurrentCapacity` ignores the fallback flag (v9
        // `J1772EvseController.cpp` ~l.2267), so a below-target `$SC` or a `$FE` from a
        // stalled core would undo the comms-loss cap. Decreases above stay allowed.
        if let Some(op) = target
            .filter(|_| self.target_fresh())
            .and_then(|k| self.control_op(k, false))
        {
            return Some(op);
        }
        if let Some(op) = self.boot_lock_release().and_then(|a| self.due_op(a)) {
            return Some(op);
        }
        if let Some(op) = self.feature_op() {
            return Some(op);
        }
        if let Some(op) = self.installer_pick() {
            return Some(op);
        }
        // After every control frame and the feature commands, before the polls (design D3).
        if let Some(mv) = self.voltage_resend() {
            return Some(Op::SetVoltage { mv, resync: false });
        }
        if let Some(poll) = self.due_poll() {
            return Some(Op::Poll(poll));
        }
        // One slot each, after every control frame and poll, before the console (design D8):
        // a retry never goes back to back, a due poll goes between two tries.
        if let Some(op) = self.status_soon_pick() {
            return Some(op);
        }
        if let Some(op) = self.energy_pick() {
            return Some(op);
        }
        // Only when no link work is due (design D5 "Scheduling").
        if let Some(op) = self.console_pick() {
            return Some(op);
        }
        // Last of all: a text never delays anything but by its own exchange.
        self.display_pick()
    }

    /// `what` is the last exchange, and its reply came at most [`JUST_DONE_MS`] ago.
    fn just_done(&self, what: JustDone) -> bool {
        self.boot
            .just_done
            .is_some_and(|(done, at)| done == what && self.now_ms <= after(at, JUST_DONE_MS))
    }

    /// Spec "Boot lock is released last": never for a held run target (design D4), since
    /// releasing the lock of a controller rebooted while stopped would start a charge. `$SB` only
    /// as [`Link::start_action`] says.
    fn boot_lock_release(&self) -> Option<Action> {
        let current_a = match self.current_target()? {
            TargetKind::Run { current_a, start } => {
                let applied = start != Start::Hold
                    && self.boot.current_applied_for == Some(current_a)
                    // Not while a correction above the target waits for its rate limit.
                    && self.reconcile_current(current_a).is_none();
                applied.then_some(current_a)
            }
            TargetKind::PauseUnlock => self.pause_applied_a(),
            TargetKind::Pause => None,
        }?;
        let locked = self
            .snapshot
            .vflags
            .is_some_and(|v| v.value & VFLAG_BOOT_LOCK != 0);
        let b = &self.boot;
        let due = locked
            // A pending clear of a missed pulse was picked before.
            && b.heartbeat_available
            && b.voltage != VoltageCheck::Unknown
            && !b.lock_release_done
            && !b.lock_release_refused
            && !b.lock_release_unsupported
            && !b.boot_reported
            && !b.lock_release_unanswered
            && self.target_fresh();
        due.then(|| self.start_action(Op::ClearBootLock, current_a))
    }

    /// The controller sleeps by a `$FS` of this generation, thus of this controller boot, as a `$GS`
    /// sent since and less than [`RELEASE_READING_MAX_AGE_MS`] ago shows, and a wake would find it at
    /// the cap of the pause: a rebooted controller starts at its stored maximum (change
    /// `m2-session-limits`, design D4b). Returns the current to set before its release: that cap, or
    /// the capacity last read if it is lower, since a pause never raises a known current.
    fn pause_applied_a(&self) -> Option<u8> {
        let current_a = self
            .effective_cap_a()?
            .min(self.boot.capacity_a?)
            .max(HEARTBEAT_FALLBACK_A);
        let accepted = self
            .snapshot
            .run_command
            .is_some_and(|rc| rc.op == RunOp::Sleep && rc.outcome == RunOutcome::Accepted);
        let recent = self
            .snapshot
            .status_sent_at_ms
            .is_some_and(|sent_ms| self.now_ms <= after(sent_ms, RELEASE_READING_MAX_AGE_MS));
        let applied = accepted
            && self.boot.run_applied == Some(RunState::Pause)
            && self.boot.asleep_locked_read
            && recent
            // Above the cap: a `$SC` is due or waits for its rate limit.
            && self.reconcile_pause_cap().is_none();
        applied.then_some(current_a)
    }

    fn due_poll(&self) -> Option<Poll> {
        Poll::ALL
            .into_iter()
            .filter(|p| self.poll_ready_at(*p) <= self.now_ms)
            .min_by_key(|p| self.poll_ready_at(*p))
    }

    /// A poll's due time. A `$GS` also waits for the retry spacing after a failed one; a `$GF` is due
    /// earlier after a fault.
    fn poll_ready_at(&self, poll: Poll) -> u64 {
        let due = self.poll_due_ms[poll.index()];
        match poll {
            Poll::Status => due.max(self.state_read_retry_at_ms),
            Poll::FaultCounters => self.fault_read_at_ms.map_or(due, |at| due.min(at)),
            _ => due,
        }
    }

    /// A `$GS` poll timed out, got a bare `$NK` or an unreadable payload.
    fn state_read_failed(&mut self) {
        self.state_read_retry_at_ms = after(self.now_ms, STATE_READ_RETRY_MS);
        self.installer_reading_failed();
    }

    /// A `$GS` poll answered `$NK` with sequence id. Without this limit a controller that
    /// keeps refusing `$GS` would never go down, and a pause would wait forever (design D3).
    fn state_read_refused(&mut self) {
        self.state_read_failed();
        self.state_read_refusals = self.state_read_refusals.saturating_add(1);
        if self.state_read_refusals >= STATE_READ_REFUSALS_FOR_UNSUPPORTED {
            self.unsupported();
        }
    }

    fn run_command_sent(&mut self, op: RunOp) {
        self.snapshot.run_command = Some(RunCommand {
            op,
            sent_at_ms: self.now_ms,
            outcome: RunOutcome::Pending,
            active_after_outcome: false,
            not_asleep_after_outcome: false,
        });
    }

    fn run_command_outcome(&mut self, outcome: RunOutcome) {
        if let Some(rc) = self.snapshot.run_command.as_mut() {
            rc.outcome = outcome;
            rc.active_after_outcome = false;
            rc.not_asleep_after_outcome = false;
        }
    }
}

fn normalize(target: Target) -> Target {
    match target.kind {
        // `$SC` refuses < 6 A; pausing is the safe reading of a sub-minimum run.
        TargetKind::Run { current_a, .. } if current_a < 6 => Target {
            kind: TargetKind::Pause,
            ..target
        },
        _ => target,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_step_backwards_triggers_no_timeout() {
        let mut link = Link::new(LinkConfig::default());
        link.handle_tick(5000);
        assert!(link.poll_transmit(5000).is_some(), "GV sent at 5000");
        link.handle_tick(1000);
        link.handle_tick(6999);
        assert!(link.poll_transmit(6999).is_none());
        assert_eq!(link.consecutive_failures, 0);
        link.handle_tick(7000);
        assert_eq!(link.consecutive_failures, 1);
        assert!(
            link.poll_transmit(7000).is_some(),
            "GV re-sent after timeout"
        );
    }

    /// Review R1: an encode error used to leave `pick` returning the same op with a
    /// deadline of "now" forever. It now counts as a failed attempt.
    #[test]
    fn encode_error_is_a_failed_attempt_leading_to_down() {
        let mut link = Link::new(LinkConfig::default());
        link.handle_tick(1000);
        for _ in 0..3 {
            let op = link.pick().expect("an op");
            link.encode_failed(op, SeqId::FIRST);
        }
        assert_eq!(link.health(), Health::Down);
        assert_eq!(link.counters().encode_errors, 3);
        assert!(link.poll_transmit(1000).is_none(), "probe waits its period");
        assert_eq!(link.next_deadline_ms(), Some(6000));
    }

    #[test]
    fn times_near_the_end_of_the_clock_do_not_overflow() {
        let mut link = Link::new(LinkConfig::default());
        for now in [u64::MAX - 10, u64::MAX] {
            link.handle_tick(now);
            let _ = link.poll_transmit(now);
            let _ = link.next_deadline_ms();
            link.handle_bytes(now, b"$NK^20\r");
            link.handle_tick(now);
        }
        assert_eq!(after(u64::MAX - 1, 5u32), u64::MAX);
    }

    #[test]
    fn voltage_is_clamped_to_a_mains_range() {
        let cfg = |voltage_mv| LinkConfig {
            voltage_mv,
            ..LinkConfig::default()
        };
        assert_eq!(Link::new(cfg(0)).config().voltage_mv, MIN_VOLTAGE_MV);
        assert_eq!(Link::new(cfg(u32::MAX)).config().voltage_mv, MAX_VOLTAGE_MV);
        assert_eq!(Link::new(cfg(230_000)).config().voltage_mv, 230_000);
    }

    #[test]
    fn sub_minimum_run_target_is_a_pause() {
        let t = normalize(Target {
            generation: 1,
            kind: TargetKind::Run {
                current_a: 5,
                start: Start::Wake,
            },
        });
        assert_eq!(t.kind, TargetKind::Pause);
    }
}
