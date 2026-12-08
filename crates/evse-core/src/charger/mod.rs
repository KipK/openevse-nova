//! The charger core (change `m1-charge-control`, design D1): a sans-IO composite that owns
//! the RAPI link. The runtime feeds bytes, ticks, commands and the wall clock, writes the
//! frames returned by [`Charger::poll_transmit`] and reads the state and events.
//!
//! Every input call: feed the link (received bytes one line at a time, so state
//! observations and the run-command level are seen in wire order) → update the run-state
//! latches (D5) and forward link events → build the resolver inputs (D2) → resolve →
//! decide the start policy (D5, D11) → set the target tagged with the snapshot's sync
//! generation. The next frame is chosen by the link only when the runtime takes it (D3).
//!
//! Ownership: one task drives the charger; it owns the link, the user settings, the
//! latches and the event queue. No locking inside. Cancellation is not a concept here:
//! every call completes synchronously. A Nova reboot is a new `Charger` (user pause and
//! latches are lost, a sleeping controller is then an external stop, owner decision Q1).
mod events;
mod inputs;
mod run_state;
mod types;
mod user;

pub use inputs::{is_fault_state, resolver_inputs, MaxAges, READING_POLL_PERIODS};
pub use types::{
    Accepted, ButtonAction, ChargeStatus, ChargerConfig, ChargerState, Command, ControllerFault,
    Event, EventKind, LinkStatus, Mode, PauseCause, PausedBy, Rejected, TemporarySetting,
    UserSettings, Value, Warning, DEFAULT_RESUME_DWELL_MS, EVENT_QUEUE_CAP, MIN_LIMIT_MA,
    MIN_OFF_MS, PLAUSIBLE_UNIX_S, TEMPORARY_MAX_S, TEMPORARY_MIN_S,
};

use rapi::link::{
    variant, Fault, FeatureOutcome, Health, Link, LinkEvent, Observed, RequestId, RunCommand,
    RunOp, RunOutcome, Start, Target, TargetKind,
};
use rapi::{Feature, Frame};

use crate::constraints::{resolve, CapSource, ControllerTarget, Gate, Gates, Resolution};
use events::EventQueue;
use run_state::{RunLatches, STATE_BOOT, STATE_DISABLED, STATE_SLEEPING};
use user::UserState;

/// The target is refreshed at least this often without input (spec "Target follows every
/// input").
const REFRESH_MS: u64 = 1000;

/// Last values reported by change-only events (D10).
#[derive(Clone, Copy, Debug, Default)]
struct Emitted {
    status: Option<ChargeStatus>,
    limit: Option<(u32, CapSource)>,
    gates: Option<Gates>,
    link: Option<LinkStatus>,
}

/// What the charger has already taken from the link snapshot.
#[derive(Clone, Copy, Debug, Default)]
struct Observer {
    last_state: Option<Observed<u8>>,
    last_rc: Option<RunCommand>,
    /// Run commands sent at or before this time are not vouched for: the link went down
    /// after them, and the controller may have rebooted unseen.
    untrusted_up_to_ms: Option<u64>,
    down: bool,
}

/// See the module documentation.
#[derive(Debug)]
pub struct Charger {
    cfg: ChargerConfig,
    ages: MaxAges,
    link: Link,
    /// First input call seen; until then the clamp warning and the window start wait.
    started: bool,
    clamped_at_start: bool,
    user: UserState,
    run: RunLatches,
    obs: Observer,
    /// Sync generation whose `$GE` flags were checked for the button (0: none yet).
    button_checked_gen: u32,
    button_request: Option<RequestId>,
    /// Last time every gate except mode Off reopened (D5 dwell).
    gates_open_since_ms: Option<u64>,
    resolution: Resolution,
    requested: ControllerTarget,
    start: Start,
    events: EventQueue,
    emitted: Emitted,
    next_refresh_ms: u64,
    now_ms: u64,
}

impl Charger {
    /// Restored settings are clamped into 6000 mA ..= installer maximum (`settings_rev` 1
    /// and a `SettingsClamped` warning at the first call when a value changes). An
    /// installer maximum below 6000 mA (0 included) is accepted: it closes the gate
    /// "installer configuration invalid" (D12).
    pub fn new(cfg: ChargerConfig, settings: UserSettings) -> Charger {
        let link = Link::new(cfg.link);
        let ages = MaxAges::from_link(link.config());
        let (user, clamped_at_start) = UserState::restored(settings, cfg.installer_max_ma);
        let resolution = resolve(&resolver_inputs(
            link.snapshot(),
            link.health(),
            ages,
            0,
            cfg.installer_max_ma,
            user.limit(),
            user.settings.mode == Mode::Off,
        ));
        Charger {
            cfg,
            ages,
            link,
            started: false,
            clamped_at_start,
            user,
            run: RunLatches::new(0),
            obs: Observer::default(),
            button_checked_gen: 0,
            button_request: None,
            gates_open_since_ms: None,
            resolution,
            requested: ControllerTarget::Pause,
            start: Start::Hold,
            events: EventQueue::default(),
            emitted: Emitted::default(),
            next_refresh_ms: 0,
            now_ms: 0,
        }
    }

    pub fn config(&self) -> &ChargerConfig {
        &self.cfg
    }

    pub fn settings(&self) -> UserSettings {
        self.user.settings
    }

    /// Read-only view of the link, for diagnostics and tests.
    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Feed bytes received from the UART.
    pub fn handle_bytes(&mut self, now_ms: u64, rx: &[u8]) {
        self.begin(now_ms);
        for line in rx.split_inclusive(|b| *b == b'\r') {
            self.link.handle_bytes(self.now_ms, line);
            self.observe();
        }
        self.update();
    }

    /// Call at [`Charger::next_deadline_ms`] (or any time).
    pub fn handle_tick(&mut self, now_ms: u64) {
        self.begin(now_ms);
        self.link.handle_tick(self.now_ms);
        self.observe();
        self.update();
    }

    /// Wall clock from SNTP (owner decision Q2). Fixes the end of a restored temporary
    /// limit once the clock is plausible for its record (D7).
    pub fn set_wall_clock(&mut self, now_ms: u64, unix_s: u64) {
        self.begin(now_ms);
        if self.user.set_wall_clock(self.now_ms, unix_s) {
            self.settings_changed();
        }
        self.update();
    }

    /// Change the installer maximum in place (D12): latches, user pause and dwell are
    /// kept; user limits are clamped into 6000 mA ..= `max_ma`; the target is recomputed
    /// in this call. Below 6000 mA the gate "installer configuration invalid" closes.
    pub fn set_installer_max(&mut self, now_ms: u64, max_ma: u32) {
        self.begin(now_ms);
        self.cfg.installer_max_ma = max_ma;
        if self.user.clamp(max_ma) {
            self.settings_changed();
            self.emit(EventKind::Warning(Warning::SettingsClamped));
        }
        self.update();
    }

    /// Validate and apply a command in this call (D8). A refused command changes nothing.
    pub fn command(&mut self, now_ms: u64, cmd: Command) -> Result<Accepted, Rejected> {
        self.begin(now_ms);
        self.observe();
        self.evaluate();
        let max_ma = self.cfg.installer_max_ma;
        let now = self.now_ms;
        let changed = match cmd {
            Command::SetMode(mode) => {
                let from_off = self.user.settings.mode == Mode::Off && mode == Mode::Normal;
                let changed = self.user.set_mode(mode);
                match mode {
                    Mode::Off => self.run.user_resume = false,
                    Mode::Normal if from_off => {
                        self.run.user_pause = false;
                        // Normal resumes Nova's pause only (Q1); an external stop needs
                        // `Resume`. Deferred to the end of the minimum off time (D11).
                        if self.other_gates_closed().is_empty() && !self.run.external_stop {
                            self.run.user_resume = true;
                        }
                    }
                    Mode::Normal => {}
                }
                changed
            }
            Command::SetPermanentLimit { limit_ma } => self.user.set_permanent(limit_ma, max_ma)?,
            Command::SetTemporaryLimit {
                limit_ma,
                duration_s,
            } => self.user.set_temporary(now, limit_ma, duration_s, max_ma)?,
            Command::ClearTemporaryLimit => self.user.clear_temporary(),
            Command::Pause => {
                if self.user.settings.mode == Mode::Normal {
                    self.run.pause();
                }
                false
            }
            Command::Resume => {
                self.try_resume()?;
                false
            }
        };
        if changed {
            self.settings_changed();
        }
        self.update();
        Ok(Accepted {
            settings_rev: self.user.rev,
        })
    }

    /// The next frame to write to the UART, chosen now (link design D3).
    pub fn poll_transmit(&mut self, now_ms: u64) -> Option<Frame> {
        self.begin(now_ms);
        self.observe();
        self.update();
        let synced = self.link.health() == Health::Up;
        let frame = self.link.poll_transmit(self.now_ms)?;
        let rc = self.link.snapshot().run_command;
        let pause_taken = rc.is_some_and(|rc| {
            rc.op == RunOp::Sleep
                && rc.outcome == RunOutcome::Pending
                && rc.sent_at_ms == self.now_ms
                && self.obs.last_rc != Some(rc)
        });
        if pause_taken && synced {
            // Not the post-`$AB` re-send (link resyncing): D11 amendment A.
            let last = self.obs.last_state.map(|o| o.value);
            self.run.pause_sent(self.now_ms, last);
        }
        self.observe();
        self.update();
        Some(frame)
    }

    pub fn poll_event(&mut self) -> Option<Event> {
        self.events.pop()
    }

    /// When [`Charger::handle_tick`] must be called next, absent other input.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        let now = self.now_ms;
        let mut deadline = self.link.next_deadline_ms();
        let mut consider = |t: Option<u64>| {
            if let Some(t) = t.filter(|t| *t > now) {
                deadline = Some(deadline.map_or(t, |d| d.min(t)));
            }
        };
        consider(Some(self.next_refresh_ms));
        let snap = self.link.snapshot();
        let expiry = |at: Option<u64>, age_ms: u32| at.map(|at| at + u64::from(age_ms) + 1);
        consider(expiry(
            snap.state.map(|o| o.observed_at_ms),
            self.ages.state_ms,
        ));
        consider(expiry(
            snap.controller_max_a.map(|o| o.observed_at_ms),
            self.ages.current_range_ms,
        ));
        consider(expiry(
            snap.cable_cap_a.map(|o| o.observed_at_ms),
            self.ages.current_range_ms,
        ));
        consider(self.user.until_ms());
        consider(
            self.gates_open_since_ms
                .map(|t| t + u64::from(self.cfg.resume_dwell_ms)),
        );
        consider(Some(self.run.min_off_end_ms()));
        deadline
    }

    /// Canonical state; stale flags and the status are computed at `now_ms`.
    pub fn state(&self, now_ms: u64) -> ChargerState {
        let snap = self.link.snapshot();
        let polls = &self.link.config().polls;
        let up = self.link.health() == Health::Up;
        let value = |at: u64, period_ms: u32| {
            let max_age = u64::from(period_ms.saturating_mul(READING_POLL_PERIODS));
            !up || now_ms.checked_sub(at).is_none_or(|age| age > max_age)
        };
        let r = &self.resolution;
        ChargerState {
            seq: self.events.seq(),
            link: self.link_status(),
            status: self.status(now_ms),
            settings: self.user.settings,
            settings_rev: self.user.rev,
            user_limit_ma: self.user.limit().effective_ma(now_ms),
            permitted_ma: r.permitted_ma,
            binding: r.binding,
            closed: r.closed,
            requested: self.requested,
            controller_capacity_ma: snap.capacity_a.map(|o| Value {
                value: u32::from(o.value) * 1000,
                observed_at_ms: o.observed_at_ms,
                stale: value(o.observed_at_ms, polls.status_ms),
            }),
            measured_current_ma: snap.meter.map(|o| Value {
                value: o.value.current_ma,
                observed_at_ms: o.observed_at_ms,
                stale: value(o.observed_at_ms, polls.meter_ms),
            }),
            voltage_mv: snap.meter.map(|o| Value {
                value: o.value.voltage_mv,
                observed_at_ms: o.observed_at_ms,
                stale: value(o.observed_at_ms, polls.meter_ms),
            }),
            session_energy_wh: snap.energy.map(|o| Value {
                value: o.value.session_ws / 3600,
                observed_at_ms: o.observed_at_ms,
                stale: value(o.observed_at_ms, polls.energy_ms),
            }),
            temperature_dc: snap.temperatures.and_then(|o| {
                let t = o.value;
                // The hottest sensor reported.
                let hottest = [t.ds3231_deci_c, t.mcp9808_deci_c, t.tmp007_deci_c]
                    .into_iter()
                    .flatten()
                    .max()?;
                Some(Value {
                    value: hottest,
                    observed_at_ms: o.observed_at_ms,
                    stale: value(o.observed_at_ms, polls.temperatures_ms),
                })
            }),
            resume_at_ms: self.resume_at_ms(now_ms),
            button_owned: self.button_owned(),
            events_dropped: self.events.dropped(),
        }
    }

    // ---- input path -------------------------------------------------------------------

    fn begin(&mut self, now_ms: u64) {
        // A time lower than one already seen counts as no elapsed time, as in the link.
        self.now_ms = self.now_ms.max(now_ms);
        if !self.started {
            self.started = true;
            self.run = RunLatches::new(self.now_ms);
            if self.clamped_at_start {
                self.settings_changed();
                self.emit(EventKind::Warning(Warning::SettingsClamped));
            }
        }
    }

    /// Take what is new in the link snapshot (levels) and its events, in that order for
    /// the current line, after a reboot notice of the same line.
    fn observe(&mut self) {
        let now = self.now_ms;
        let mut link_events = heapless::Vec::<LinkEvent, { rapi::link::EVENT_QUEUE_CAP }>::new();
        while let Some(e) = self.link.poll_event() {
            // Cannot fail: the link queue holds at most as many events.
            let _ = link_events.push(e);
        }
        let health = self.link.health();
        if health == Health::Down {
            if !self.obs.down {
                self.obs.down = true;
                self.obs.untrusted_up_to_ms = Some(now);
                self.run.link_down();
            }
        } else {
            self.obs.down = false;
        }
        if link_events
            .iter()
            .any(|e| matches!(e, LinkEvent::ControllerRebooted { .. }))
        {
            self.run.controller_rebooted();
        }
        let snap = self.link.snapshot();
        let rc_raw = snap.run_command;
        let untrusted = self.obs.untrusted_up_to_ms;
        let rc = rc_raw.filter(|rc| untrusted.is_none_or(|t| rc.sent_at_ms > t));
        let state = snap.state;
        if let Some(c) = rc.filter(|c| c.outcome == RunOutcome::Accepted) {
            let newly = self.obs.last_rc.is_none_or(|p| {
                p.sent_at_ms != c.sent_at_ms || p.op != c.op || p.outcome != RunOutcome::Accepted
            });
            if newly {
                match c.op {
                    RunOp::Sleep if state.is_some_and(|s| s.value == STATE_SLEEPING) => {
                        self.run.pause_accepted_while_sleeping();
                    }
                    RunOp::Sleep => {}
                    RunOp::Enable => self.run.user_resume = false,
                }
            }
        }
        if let Some(o) = state.filter(|o| Some(*o) != self.obs.last_state) {
            self.obs.last_state = Some(o);
            let owned = self.button_owned();
            self.run.on_state(now, o.value, rc, owned);
        }
        self.obs.last_rc = rc_raw;
        for e in link_events {
            self.on_link_event(e);
        }
    }

    fn on_link_event(&mut self, e: LinkEvent) {
        let kind = match e {
            LinkEvent::ControllerRebooted { lost_notice } => {
                EventKind::ControllerRebooted { lost_notice }
            }
            LinkEvent::HeartbeatMissed { while_away } => EventKind::HeartbeatMissed { while_away },
            LinkEvent::Fault(Fault::PostFailed { postcode }) => {
                EventKind::ControllerFault(ControllerFault::PostFailed { postcode })
            }
            LinkEvent::Fault(Fault::ControllerState { state }) => {
                EventKind::ControllerFault(ControllerFault::State { state })
            }
            LinkEvent::Button { long_press } => {
                self.evaluate();
                let action = self.on_button(long_press);
                EventKind::Button { long_press, action }
            }
            LinkEvent::TargetStale => EventKind::Warning(Warning::TargetStale),
            LinkEvent::SafetyCheckDisabled(check) => {
                EventKind::Warning(Warning::SafetyCheckDisabled(check))
            }
            LinkEvent::UntestedController => EventKind::Warning(Warning::UntestedController),
            LinkEvent::BootLockRefused(_) => EventKind::Warning(Warning::BootLockRefused),
            LinkEvent::FeatureDone { id, outcome } if Some(id) == self.button_request => {
                self.button_request = None;
                match outcome {
                    FeatureOutcome::AlreadySet | FeatureOutcome::Applied => return,
                    FeatureOutcome::RejectedByController | FeatureOutcome::Failed => {
                        EventKind::Warning(Warning::ButtonNotOwned)
                    }
                }
            }
            // Levels (health, gates, current) are reported by change-only events.
            LinkEvent::Synced { .. }
            | LinkEvent::Down
            | LinkEvent::Unsupported
            | LinkEvent::HeartbeatUnavailable
            | LinkEvent::CurrentApplied { .. }
            | LinkEvent::CommandFailed { .. }
            | LinkEvent::FeatureDone { .. } => return,
        };
        self.emit(kind);
    }

    /// Resolve and decide the start policy at `now_ms` (no target handed to the link).
    fn evaluate(&mut self) {
        let now = self.now_ms;
        if self.user.expire(now) {
            self.settings_changed();
        }
        let r = resolve(&resolver_inputs(
            self.link.snapshot(),
            self.link.health(),
            self.ages,
            now,
            self.cfg.installer_max_ma,
            self.user.limit(),
            self.user.settings.mode == Mode::Off,
        ));
        self.resolution = r;
        if self.other_gates_closed().is_empty() {
            self.gates_open_since_ms.get_or_insert(now);
        } else {
            self.gates_open_since_ms = None;
        }
        if !r.closed.is_empty() {
            // A closing gate (or Off) cancels a resume decision (D5).
            self.run.user_resume = false;
        }
        self.start = self
            .run
            .start(now, r.closed.is_empty(), self.dwell_passed(now));
        self.requested = if self.run.user_pause {
            ControllerTarget::Pause
        } else {
            r.target
        };
    }

    fn update(&mut self) {
        self.evaluate();
        self.check_button();
        let kind = match self.requested {
            ControllerTarget::Run { current_a } => TargetKind::Run {
                current_a,
                start: self.start,
            },
            ControllerTarget::Pause => TargetKind::Pause,
        };
        let generation = self.link.snapshot().sync_generation;
        self.link
            .set_target(self.now_ms, Target { generation, kind });
        self.next_refresh_ms = self.now_ms + REFRESH_MS;
        // `set_target` may report a stale target; take it now.
        self.observe();
        self.emit_changes();
    }

    // ---- button (D6) ------------------------------------------------------------------

    /// `$GE` shows the button state: `Some(true)` enabled (presses act locally).
    fn button_enabled(&self) -> Option<bool> {
        let snap = self.link.snapshot();
        let family = snap.family()?;
        let flags = snap.settings.as_ref()?.value.flags;
        variant::feature_enabled(family, flags, Feature::ButtonEnable)
    }

    fn button_owned(&self) -> bool {
        self.button_enabled() == Some(false)
    }

    /// Once per sync generation: take the button over with a read-verified `$FF B 0`.
    fn check_button(&mut self) {
        let generation = self.link.snapshot().sync_generation;
        if self.link.health() != Health::Up || generation == self.button_checked_gen {
            return;
        }
        self.button_checked_gen = generation;
        let warn = match self.button_enabled() {
            Some(false) => false,
            Some(true) => {
                match self
                    .link
                    .request_feature(self.now_ms, Feature::ButtonEnable, false)
                {
                    Ok(id) => {
                        self.button_request = Some(id);
                        false
                    }
                    Err(_) => true,
                }
            }
            None => true,
        };
        if warn {
            self.emit(EventKind::Warning(Warning::ButtonNotOwned));
        }
    }

    fn on_button(&mut self, long_press: bool) -> ButtonAction {
        if long_press {
            return ButtonAction::Reported;
        }
        if self.user.settings.mode == Mode::Off {
            return ButtonAction::IgnoredModeOff;
        }
        let state = self.link.snapshot().state.map(|o| o.value);
        let held_boot = state == Some(STATE_BOOT) && self.start == Start::Hold;
        match state {
            Some(0x02 | 0x03) => {
                self.run.pause();
                ButtonAction::Paused
            }
            // Sleeping covers a Nova pause in its dwell or behind a closed gate.
            Some(STATE_SLEEPING) => self.button_resume(),
            Some(STATE_BOOT) if held_boot => self.button_resume(),
            // Unplugged, a fault, 0x00 about to be released, or no fresh state.
            _ => ButtonAction::Reported,
        }
    }

    fn button_resume(&mut self) -> ButtonAction {
        match self.try_resume() {
            Ok(()) => ButtonAction::Resumed,
            Err(Rejected::GateClosed(gates)) => ButtonAction::ResumeRefused(gates),
            Err(Rejected::TooSoon { .. }) => ButtonAction::ResumeRefusedTooSoon,
            Err(_) => ButtonAction::Reported,
        }
    }

    /// `Resume` (D8, D11): refused in Off, on a disabled controller, with a closed gate
    /// or inside the minimum off time; an accepted no-op with nothing to resume.
    fn try_resume(&mut self) -> Result<(), Rejected> {
        if self.user.settings.mode == Mode::Off {
            return Err(Rejected::ModeOff);
        }
        let state = self.link.snapshot().state.map(|o| o.value);
        if state == Some(STATE_DISABLED) {
            return Err(Rejected::ControllerDisabled);
        }
        let closed = self.resolution.closed;
        if !closed.is_empty() {
            return Err(Rejected::GateClosed(closed));
        }
        let paused_state = matches!(state, Some(STATE_SLEEPING | STATE_BOOT));
        let r = &self.run;
        if !(r.user_pause || r.external_stop || r.nova_paused || paused_state) {
            return Ok(());
        }
        let retry_after_s = self.run.too_soon_s(self.now_ms);
        if retry_after_s > 0 {
            return Err(Rejected::TooSoon { retry_after_s });
        }
        self.run.resume();
        Ok(())
    }

    // ---- state and events -------------------------------------------------------------

    fn other_gates_closed(&self) -> Gates {
        let mut gates = Gates::NONE;
        for gate in self
            .resolution
            .closed
            .iter()
            .filter(|g| *g != Gate::ModeOff)
        {
            gates.insert(gate);
        }
        gates
    }

    fn dwell_passed(&self, now_ms: u64) -> bool {
        self.gates_open_since_ms
            .is_some_and(|t| now_ms >= t.saturating_add(u64::from(self.cfg.resume_dwell_ms)))
    }

    fn resume_at_ms(&self, now_ms: u64) -> Option<u64> {
        let r = &self.run;
        let may = self.user.settings.mode == Mode::Normal
            && self.resolution.closed.is_empty()
            && !r.user_pause
            && !r.external_stop
            && (r.user_resume || r.nova_paused);
        if !may {
            return None;
        }
        let mut due = r.min_off_end_ms();
        if !r.user_resume {
            let since = self.gates_open_since_ms?;
            due = due.max(since.saturating_add(u64::from(self.cfg.resume_dwell_ms)));
        }
        (due > now_ms).then_some(due)
    }

    fn link_status(&self) -> LinkStatus {
        match self.link.health() {
            Health::Syncing => LinkStatus::Syncing,
            Health::Up => LinkStatus::Up,
            Health::Down => LinkStatus::Down,
            Health::Unsupported => LinkStatus::Unsupported,
        }
    }

    fn paused_by(&self) -> PausedBy {
        if self.run.external_stop {
            PausedBy::External
        } else if self.user.settings.mode == Mode::Off {
            PausedBy::Nova(PauseCause::ModeOff)
        } else if self.run.user_pause {
            PausedBy::Nova(PauseCause::UserPause)
        } else {
            PausedBy::Nova(PauseCause::Gate)
        }
    }

    /// D5/D9 status mapping. Unknown before the first resync, while the link is down and
    /// on a state reading older than its maximum age.
    fn status(&self, now_ms: u64) -> ChargeStatus {
        let snap = self.link.snapshot();
        if snap.sync_generation == 0 || self.link.health() == Health::Down {
            return ChargeStatus::Unknown;
        }
        let Some(o) = snap.state else {
            return ChargeStatus::Unknown;
        };
        let fresh = now_ms
            .checked_sub(o.observed_at_ms)
            .is_some_and(|age| age <= u64::from(self.ages.state_ms));
        if !fresh {
            return ChargeStatus::Unknown;
        }
        let held = self.start == Start::Hold || self.requested == ControllerTarget::Pause;
        match o.value {
            STATE_BOOT if held => ChargeStatus::Paused {
                by: self.paused_by(),
            },
            0x01 => ChargeStatus::Disconnected,
            0x02 => ChargeStatus::Connected,
            0x03 => ChargeStatus::Charging,
            s if is_fault_state(s) => ChargeStatus::Fault { state: s },
            STATE_SLEEPING => ChargeStatus::Paused {
                by: self.paused_by(),
            },
            STATE_DISABLED => ChargeStatus::Disabled,
            // 0x00 with the boot lock about to be released, or an unknown state.
            _ => ChargeStatus::Unknown,
        }
    }

    fn emit(&mut self, kind: EventKind) {
        self.events.push(self.now_ms, kind);
    }

    fn settings_changed(&mut self) {
        self.emit(EventKind::Settings(self.user.settings));
    }

    fn emit_changes(&mut self) {
        let status = self.status(self.now_ms);
        if self.emitted.status != Some(status) {
            self.emitted.status = Some(status);
            self.emit(EventKind::Status(status));
        }
        let r = self.resolution;
        if self.emitted.limit != Some((r.permitted_ma, r.binding)) {
            self.emitted.limit = Some((r.permitted_ma, r.binding));
            self.emit(EventKind::Limit {
                permitted_ma: r.permitted_ma,
                binding: r.binding,
            });
        }
        if self.emitted.gates != Some(r.closed) {
            self.emitted.gates = Some(r.closed);
            self.emit(EventKind::Gates(r.closed));
        }
        let link = self.link_status();
        if self.emitted.link != Some(link) {
            self.emitted.link = Some(link);
            self.emit(EventKind::Link(link));
        }
    }
}
