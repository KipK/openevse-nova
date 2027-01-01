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
//! latches are lost, a sleeping controller is then held as if by the user),
//! unless the previous run handed its own pause over ([`Charger::own_pause_to_hand_over`]).
mod decision;
mod energy;
mod events;
mod health;
mod inputs;
mod rfid;
mod run_state;
mod session_limit;
mod types;
mod user;
mod vehicle;
mod wake;

pub use wake::{VehicleWake, WakeOptions};

pub use energy::EnergyCounters;
/// Bounds of the counters, for core 0's meter (`crate::energy`).
pub(crate) use energy::{MAX_CURRENT_MA, MAX_STEP_MS};
pub use health::ControllerHealth;
#[doc(hidden)]
pub use inputs::{resolver_inputs, MaxAges, READING_POLL_PERIODS};
/// The one vehicle-presence rule, which the link needs too.
pub use rapi::link::vehicle_presence;
pub use rfid::{
    reader_ready, BadgeTap, RfidAccess, RfidInput, RfidPolicy, TapEffect, BADGE_SLOTS, GRANT_MS,
    READER_MAX_SILENCE_MS, TAP_MAX_AGE_MS,
};
pub use types::{
    Accepted, BoostView, ButtonAction, ChargeStatus, ChargerConfig, ChargerState, Command,
    ControllerFault, Event, EventKind, LimitValue, LinkStatus, Mode, PauseCause, Rejected,
    ScheduleStatus, SessionLimit, SessionLimitView, StartHint, TemporarySetting, UpdateHold,
    UserSettings, Value, VehicleStatus, VehicleValue, Warning, BOOST_MAX_S, BOOST_MIN_S,
    DEFAULT_RESUME_DWELL_MS, EVENT_QUEUE_CAP, HANDOVER_MAX_MS, HOLD_MAX_MS, MIN_LIMIT_MA,
    MIN_OFF_MS, PLAUSIBLE_UNIX_S, SESSION_LIMIT_MAX_RANGE, SESSION_LIMIT_MAX_S,
    SESSION_LIMIT_MAX_SOC_PCT, SESSION_LIMIT_MAX_WH, SESSION_LIMIT_MIN_RANGE, SESSION_LIMIT_MIN_S,
    SESSION_LIMIT_MIN_SOC_PCT, SESSION_LIMIT_MIN_WH, TEMPORARY_MAX_S, TEMPORARY_MIN_S,
    VEHICLE_MAX_AGE_S,
};

use rapi::link::{
    is_fault_state, variant, CheckState, ConsoleLimits, ConsoleOutcome, ConsoleRequest,
    EnergyReadError, Fault, FeatureOutcome, Health, InstallerOutcome, Link, LinkEvent, Observed,
    RequestId, RunCommand, RunOp, RunOutcome, SafetyCheck, Screen, Snapshot, Start, Target,
    TargetKind,
};
use rapi::typed::Variant;
use rapi::{Feature, Frame, InstallerCommand, InstallerGrant};

use crate::constraints::{
    resolve, CapSource, CapState, ControllerTarget, FaultStatus, Gate, Gates, Resolution,
    MIN_CHARGE_MA,
};
use crate::energy::Saved;
use crate::grid::{EffectiveVoltage, VoltageSelector};
use crate::measurement::{Quantity, RangeUnit, RawReading};
use crate::schedule::Schedule;
use crate::shedding::shedder::{self, InputView, Shedder};
use crate::shedding::Settings as SheddingSettings;
use crate::solar::{self, Charge, Solar};
use decision::{decide, Boost, Decision, Scheduled, Slotted};
use energy::{power_w, Departure, EnergyTracker, Turn};
use events::EventQueue;
use health::{reduced_by_temperature, Currents};
use rfid::{Access, Holder};
use run_state::{RunLatches, UserIntent, STATE_BOOT, STATE_DISABLED, STATE_SLEEPING};

/// `t + ms`, saturating (times near `u64::MAX` never panic).
fn after(t: u64, ms: impl Into<u64>) -> u64 {
    t.saturating_add(ms.into())
}
use user::UserState;
use vehicle::Vehicle;

/// `ECVF_CHARGING_ON`, vflags bit 0x0040: the controller holds its relay closed.
const VFLAG_RELAY_CLOSED: u16 = 0x0040;
/// The controller's boot lock: set at every boot of a build that has it, before any sleep of
/// its delay timer, and cleared only by `$SB`.
const VFLAG_BOOT_LOCK: u16 = 0x4000;
/// The controller's own delay timer is on, inside its window or not.
const VFLAG_DELAY_TIMER: u16 = 0x1000;
const STATE_C: u8 = 0x03;

/// The latest vflags are known and show the boot lock released: a controller with a boot lock
/// has not rebooted since a `$SB` (change `m2-pause-across-restart`, design D2).
fn boot_lock_released(snapshot: &Snapshot) -> bool {
    shows_clear(snapshot, VFLAG_BOOT_LOCK)
}

/// The latest vflags are known and `flag` is clear.
fn shows_clear(snapshot: &Snapshot, flag: u16) -> bool {
    snapshot.vflags.is_some_and(|v| v.value & flag == 0)
}

/// A charge is in progress (change `m2-ota-not-while-charging`, design D1, I2): `state`, read
/// from the charger at `read_at_ms`, is at most `max_age_ms` old at `now_ms`, its link is
/// `Up` and it shows status `charging` (a state reading 0x03 within its own maximum age).
/// The link check matters: the status still reads `charging` from a fresh 0x03 while the
/// link resyncs after a reboot or is `Unsupported`. A sleeping controller is never
/// charging, whatever its vflags still show (A20). A state read after `now_ms` (the other
/// core published in between) counts as fresh.
pub fn charge_in_progress(
    state: &ChargerState,
    read_at_ms: u64,
    now_ms: u64,
    max_age_ms: u64,
) -> bool {
    now_ms.saturating_sub(read_at_ms) <= max_age_ms
        && state.link == LinkStatus::Up
        && state.status == ChargeStatus::Charging
}

/// The target is refreshed at least this often without input (spec "Target follows every
/// input").
const REFRESH_MS: u64 = 1000;

/// A start of Nova's counts as in progress this long at most (change `m2-solar-divert`, design
/// D4): the age at which a state reading is too old.
const START_MAX_MS: u64 = 15_000;

/// Last values reported by change-only events (D10).
#[derive(Clone, Copy, Debug, Default)]
struct Emitted {
    status: Option<ChargeStatus>,
    limit: Option<(u32, CapSource)>,
    gates: Option<Gates>,
    link: Option<LinkStatus>,
}

/// The firmware update hold as core 0 gives it (change `m2-ota-not-while-charging`, design
/// D2, D4). Kept when the number goes back to 0, so the same number given again keeps the
/// time it was first seen: the bound never restarts for one upload.
#[derive(Clone, Copy, Debug)]
struct HoldSeen {
    upload: u32,
    first_seen_ms: u64,
    /// The number is the one given at the latest call (not 0 since).
    given: bool,
    /// The bound was reported once (see [`Charger::hold_for_update`]).
    reported: bool,
}

impl HoldSeen {
    fn in_force(&self, now_ms: u64) -> bool {
        self.given && now_ms.saturating_sub(self.first_seen_ms) < HOLD_MAX_MS
    }
}

/// What the charger has already taken from the link snapshot.
#[derive(Clone, Copy, Debug, Default)]
struct Observer {
    last_state: Option<Observed<u8>>,
    last_rc: Option<RunCommand>,
    /// See [`ChargerState::pause_confirmed_at_ms`].
    pause_confirmed_at_ms: Option<u64>,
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
    /// Vehicles that fall asleep (`m3-disable-while-paused`): the tries after a start without
    /// effect, and the short charge at plug-in.
    wake: wake::Wake,
    short: wake::ShortCharge,
    obs: Observer,
    /// Energy counters and debounced presence for core 0's meter (`m2-phases-energy-meter`).
    energy: EnergyTracker,
    grid_voltage: VoltageSelector,
    /// Load shedding (`m2-load-shedding`): moved by [`Charger::evaluate`], read by the resolver.
    shedder: Shedder,
    /// Solar charging (`m2-solar-divert`): moved after the shedder, whose inputs it reads.
    solar: Solar,
    /// The values of the car (`m3-vehicle-data`): they reach a session limit, and nothing else.
    vehicle: Vehicle,
    /// The schedule (`m2-schedule-boost`), and the mode and who decided at the last evaluation.
    slotted: Slotted,
    decided: (Mode, Decision),
    /// In RAM only: a restart ends it.
    boost: Option<Boost>,
    /// When the first `$FE` or `$SB` of Nova's own start was taken, until its outcome is read
    /// (`m2-solar-divert` D4). In progress for [`START_MAX_MS`] only; kept after that, so the same
    /// `$FE` sent again does not begin a new start.
    start_sent_ms: Option<u64>,
    /// Permission by badge (`m4-rfid`).
    rfid: Access,
    /// The option "manual start" (`m5-manual-start`). The start itself is in [`UserState`].
    manual_start: bool,
    /// Sync generation whose `$GE` flags were checked for the button (0: none yet).
    button_checked_gen: u32,
    button_request: Option<RequestId>,
    /// Sync generation in which the controller refused `$FF B 0` (0: none), see
    /// [`Self::button_absent`].
    button_refused_gen: u32,
    /// `$GV` firmware string on which a button takeover ended `NotFollowed`. No new request
    /// until it changes or Nova restarts: each `$FF` answered `$OK` is an EEPROM write on the
    /// controller, so one that never shows the bit must not cost 3 writes per resync.
    button_failed_on: Option<heapless::String<24>>,
    /// `Warning(ButtonNotOwned)` was emitted and the button has been neither owned nor absent
    /// since: it is not repeated at every resync (warn on change only).
    button_warned: bool,
    /// Core 0 holds local resumes back (a factory reset is running); see
    /// [`Charger::hold_local_resume`].
    local_resume_held: bool,
    /// What the first button resume of a run of presses replaced, kept while its effect
    /// is in force (see [`Charger::button_resume_spent`]) and its wake frame is not sent.
    button_resume_undo: Option<UserIntent>,
    /// The latest resume decision became a wait for the sun or the schedule
    /// ([`run_state::RunLatches::wait`]) and nothing followed it.
    resume_waits: bool,
    /// Last time every gate except mode Off reopened (D5 dwell).
    gates_open_since_ms: Option<u64>,
    /// See [`Charger::hold_for_update`].
    update_hold: Option<HoldSeen>,
    /// The hint of this start and its creation time, until it is used or discarded (see
    /// [`Charger::with_start_hint`]).
    start_hint: Option<(StartHint, u64)>,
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
        let mode = user.settings.mode;
        let rfid = Access::default();
        let resolution = first_resolution(&cfg, ages, &link, &user, &rfid, false);
        Charger {
            cfg,
            ages,
            link,
            started: false,
            clamped_at_start,
            user,
            run: RunLatches::new(0),
            wake: wake::Wake::default(),
            short: wake::ShortCharge::default(),
            obs: Observer::default(),
            energy: EnergyTracker::default(),
            grid_voltage: VoltageSelector::new(),
            shedder: Shedder::new(),
            solar: Solar::new(),
            vehicle: Vehicle::default(),
            slotted: Slotted::default(),
            decided: (mode, decide(mode, false, Scheduled::default())),
            boost: None,
            start_sent_ms: None,
            rfid,
            manual_start: false,
            button_checked_gen: 0,
            button_request: None,
            button_refused_gen: 0,
            button_failed_on: None,
            button_warned: false,
            local_resume_held: false,
            button_resume_undo: None,
            resume_waits: false,
            gates_open_since_ms: None,
            update_hold: None,
            start_hint: None,
            resolution,
            requested: ControllerTarget::Pause,
            start: Start::Hold,
            events: EventQueue::default(),
            emitted: Emitted::default(),
            next_refresh_ms: 0,
            now_ms: 0,
        }
    }

    /// The session that core 0's meter saved and the session limit as last stored (change
    /// `m2-session-limits`, design D2, D5): the session so far goes on from the first, and the
    /// limit goes on counting it. Call it right after the creation, before any other input.
    ///
    /// The caller has checked the limit's value against [`SESSION_LIMIT_MIN_S`] and the other
    /// bounds: here a target of 0 would be reached at once. A reached limit closes its gate before
    /// anything is sent. If the saved session is behind the limit's start, that start moves back to
    /// it: a settings change, stored once.
    ///
    /// It takes `&mut self` and is not a builder: moves of the [`Charger`] are not elided, and two
    /// by-value builders cost 9.8 KB of the firmware's boot stack.
    pub fn restore_session(&mut self, saved: &Saved, limit: Option<SessionLimit>) {
        self.energy = EnergyTracker::restored(saved);
        self.user.session_limit = limit;
        self.user
            .follow_session(self.energy.session(), &self.vehicle);
        self.resolve_first();
    }

    /// The stored access policy (`m4-rfid` D4), set at boot before any other input: until then a
    /// badge is required and none can be accepted. No permission is ever restored.
    pub fn restore_rfid(&mut self, policy: RfidPolicy) {
        self.rfid = Access::restored(policy);
        self.resolve_first();
    }

    /// The start as last stored (`m5-manual-start` D4), at boot, before
    /// [`Charger::set_wake_options`] and any other input. It was given to a car already seen, so only
    /// a known absence ends it.
    pub fn restore_start(&mut self, given: bool) {
        self.user.restore_start(given);
    }

    fn resolve_first(&mut self) {
        let needs_start = self.needs_start();
        self.resolution = first_resolution(
            &self.cfg,
            self.ages,
            &self.link,
            &self.user,
            &self.rfid,
            needs_start,
        );
    }

    /// The previous run's hand-over (changes `m2-ota-not-while-charging` D5, I7, and
    /// `m2-pause-across-restart` D2), with `now_ms`, the time of this creation on the clock of
    /// every later call. The first state observation decides: a reading received with the link
    /// up that shows the controller sleeping and its boot lock released is Nova's own gate
    /// pause, not one that waits for the user, if it comes within [`HANDOVER_MAX_MS`] of `now_ms` and no
    /// controller reboot was seen or detected before it. Any other first observation, a first
    /// sleeping report received while the link is not up, or a reboot first, discards the
    /// hint: the sleep is then held like a user pause, as without it. The boot lock shown means that
    /// the controller rebooted while Nova was down, into the sleep of its delay timer.
    pub fn with_start_hint(mut self, hint: StartHint, now_ms: u64) -> Charger {
        self.set_start_hint(hint, now_ms);
        self
    }

    /// [`Charger::with_start_hint`] without a move of the [`Charger`], after the restores and before
    /// any other input. [`StartHint::SupplyDip`] is judged by the same rules but for the boot lock,
    /// which does not count, and it needs more (`m5-manual-start` D11): the option in use, a start
    /// restored as given, and the controller's own delay timer off, since that could have put it to
    /// sleep.
    pub fn set_start_hint(&mut self, hint: StartHint, now_ms: u64) {
        self.start_hint = Some((hint, now_ms));
    }

    /// The controller's present sleep is only Nova's own gate pause, and confirmed, as of the
    /// last input call: it may be handed over to the next Nova start (change
    /// `m2-pause-across-restart`, design D2). The next run then ends it by the resume rules, so
    /// every doubt says no.
    pub fn own_pause_to_hand_over(&self) -> bool {
        // 1. Link up, a fresh state, and nothing but a gate (its dwell included) holds the
        // pause: no user pause, mode Off or pending resume.
        let gate_pause = self.link.health() == Health::Up
            && self.run_status(self.now_ms)
                == ChargeStatus::Paused {
                    cause: PauseCause::Gate,
                };
        let offered = gate_pause
            // 2. A press cannot have put the controller to sleep.
            && self.no_local_press()
            // 3. A reading after the accepted `$FS` showed the sleep. The one before it could
            // still show that a resume was refused, and that the user must decide again.
            && self.obs.pause_confirmed_at_ms.is_some()
            // 4. The next run tells by the lock whether the controller rebooted meanwhile.
            && boot_lock_released(self.link.snapshot());
        // What the takeover sets again follows from rules 1 and 3 together.
        debug_assert!(
            !offered || (self.run.nova_paused && !self.run.user_pause()),
            "a pause offered for a hand-over is not Nova's"
        );
        offered
    }

    /// Takes the grid readings of this control turn, with the MQTT settings rev and topics they
    /// belong to, all from one snapshot (`m2-grid-voltage` D1, `m2-load-shedding` D1).
    /// `configured` has one bit per quantity that Nova subscribes to (`1 << Quantity::index`).
    ///
    /// `rev` is the hand-off's `meter_rev`, which a store of the vehicle settings does not move: all
    /// that was learned from the readings is dropped when it does (`m3-vehicle-data` D1).
    ///
    /// Call it at every control turn before `handle_tick` / `handle_bytes`, without readings, on a
    /// rev change and with shedding disabled too: it is the only place that hands the effective
    /// voltage to the link, and shedding needs the past when it is enabled. It judges no age: the
    /// snapshot was taken before this turn's clock is read (A6), so freshness and the cap wait for
    /// the input call that follows.
    ///
    /// `overrun_delay_s` is stored with the source of the overrun signal, under the same `rev`
    /// (`m5-overrun-signal` D6).
    pub fn observe_grid(
        &mut self,
        rev: u32,
        configured: u16,
        readings: &[Option<RawReading>; Quantity::COUNT],
        overrun_delay_s: u8,
    ) {
        self.grid_voltage
            .observe(rev, readings[Quantity::GridVoltage.index()]);
        self.link.set_voltage(self.effective_voltage().value_mv);
        self.shedder
            .observe(rev, configured, readings, overrun_delay_s);
    }

    /// Takes the values of the car (`m3-vehicle-data` D1), from the same snapshot and at the same
    /// place as [`Charger::observe_grid`]. `rev` is the hand-off's `rev`, which every store moves:
    /// what was received before it is dropped. `range_unit` is the one stored with the topics.
    ///
    /// They act from the next input call, on one gate only: a session limit by one of them is
    /// reached.
    pub fn observe_vehicle(
        &mut self,
        rev: u32,
        range_unit: RangeUnit,
        readings: &[Option<RawReading>; Quantity::COUNT],
    ) {
        self.vehicle.observe(rev, range_unit, readings);
    }

    /// The values of the car at `now_ms`. Not in [`ChargerState`], like [`Charger::solar_status`];
    /// no change of it is a settings change.
    pub fn vehicle_status(&self, now_ms: u64) -> VehicleStatus {
        self.vehicle.status(now_ms)
    }

    /// The installer's load shedding settings (`m2-load-shedding` D8), a level: call it at every
    /// control turn, before [`Charger::observe_grid`]. They act from the next input call; until
    /// the first call shedding is disabled. Limits are never stored without a phase count that the
    /// installer chose, so [`ChargerConfig::installer_phases`] counts here.
    pub fn set_shedding(&mut self, settings: SheddingSettings) {
        self.shedder.set_settings(settings);
    }

    /// The installer's solar settings (`m2-solar-divert` D7), a level like
    /// [`Charger::set_shedding`], which carries the refresh delay of both. Until the first call the
    /// option is off: mode Solar then permits no current.
    pub fn set_solar(&mut self, settings: solar::Settings) {
        self.solar.set_settings(settings);
    }

    /// The options of the page Vehicle (`m3-disable-while-paused` D9, `m5-manual-start`), a level
    /// like [`Charger::set_shedding`]: they act from the next input call. Before the first input too: the
    /// first state read tells whether a switch-off was interrupted by a restart of Nova (D6).
    pub fn set_wake_options(&mut self, options: WakeOptions) {
        self.set_manual_start(options.manual_start);
        self.link.recover_disabled_on_start(options.wake_vehicle);
        self.wake.set_enabled(options.wake_vehicle);
        self.short.enabled = options.short_charge;
        if !options.short_charge {
            self.short.end();
        }
    }

    /// The schedule, checked by core 0 (`m2-schedule-boost` D8), a level like
    /// [`Charger::set_shedding`]: it acts from the next input call. Until the first call it is off:
    /// mode Scheduled then charges nothing.
    pub fn set_schedule(&mut self, schedule: Schedule) {
        self.slotted.set(schedule);
    }

    /// The schedule as of the last input call. Not in [`ChargerState`], like
    /// [`Charger::solar_status`]; no change of it is a settings change.
    pub fn schedule_status(&self) -> ScheduleStatus {
        self.slotted.status(self.energy.session())
    }

    /// The Boost that runs. Not in [`ChargerState`], like [`Charger::solar_status`]; none of its
    /// changes is a settings change.
    pub fn boost(&self) -> Option<BoostView> {
        self.boost.map(Boost::view)
    }

    /// What solar charging does, beside its cap in [`ChargerState::caps`]. Not in
    /// [`ChargerState`], which each stream client keeps a copy of (`m2-solar-divert` D10).
    pub fn solar_status(&self) -> solar::SolarStatus {
        self.solar.status(self.shedder.measured().0)
    }

    /// The access by badge at `now_ms`. Not in [`ChargerState`], like [`Charger::solar_status`].
    pub fn rfid_access(&self, now_ms: u64) -> RfidAccess {
        self.rfid.shown(now_ms)
    }

    /// The session limit in force and what it has counted. Not in [`ChargerState`], like
    /// [`Charger::solar_status`], but under the same [`ChargerState::settings_rev`]: setting,
    /// reaching and ending it change the revision, counting does not.
    pub fn session_limit(&self) -> Option<SessionLimitView> {
        let limit = self.user.session_limit?;
        Some(SessionLimitView {
            limit,
            used: limit.used(self.energy.session()),
        })
    }

    /// The grid inputs that load shedding needs: grid power, then L1, L2 and L3.
    pub fn shedding_inputs(&self) -> [Option<InputView>; shedder::INPUTS] {
        self.shedder.inputs(self.cfg.installer_phases)
    }

    fn effective_voltage(&self) -> EffectiveVoltage {
        self.grid_voltage.effective(self.cfg.link.voltage_mv)
    }

    pub fn config(&self) -> &ChargerConfig {
        &self.cfg
    }

    pub fn settings(&self) -> UserSettings {
        self.user.settings
    }

    /// Read-only view of the link, for tests.
    #[doc(hidden)]
    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Asks the link for a `$GS` as its next frame once the command in flight is answered
    /// (`Link::request_status_now`): the final vehicle check of a foreign firmware switch
    /// (`m1-ota` D5). Read only; the caller then calls [`Charger::poll_transmit`] as after any
    /// input.
    pub fn request_status_now(&mut self, now_ms: u64) {
        self.link.request_status_now(now_ms.max(self.now_ms));
    }

    /// Asks the link for one `$GU` read (`Link::request_energy_read`, m2-phases-energy-meter
    /// D8): `Err` at once when the link is not synced or a read is pending; after `Ok` the
    /// answer comes from [`Charger::take_energy_read`]. Read only; the caller then calls
    /// [`Charger::poll_transmit`] as after any input.
    pub fn request_energy_read(&mut self, now_ms: u64) -> Result<(), EnergyReadError> {
        self.link.request_energy_read(now_ms.max(self.now_ms))
    }

    /// Asks the link for a low-priority `$GS` (`Link::request_status_soon`, m2-phases-energy-meter
    /// D7): after a `$GU` answer stamped at `now_ms`, a status reading observed after it. Never
    /// ahead of a control frame. Read only; the caller then calls [`Charger::poll_transmit`].
    pub fn request_status_soon(&mut self, now_ms: u64) {
        self.link.request_status_soon(now_ms.max(self.now_ms));
    }

    /// What the display of the controller must show from now on (`Link::set_screen`, change
    /// `m4-controller-display` D2): a level, never ahead of any other frame. The caller then calls
    /// [`Charger::poll_transmit`].
    pub fn set_screen(&mut self, screen: Screen) {
        self.link.set_screen(screen);
    }

    /// The `$GU` read's answer (`Link::take_energy_read`), once.
    pub fn take_energy_read(&mut self) -> Option<Result<u32, EnergyReadError>> {
        self.link.take_energy_read()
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

    /// While `held`, a short button press can no longer resume (`ResumeHeld`; a press that
    /// pauses still pauses), and a button resume decided but whose `$FE` or `$SB` has not
    /// been taken yet is taken back (`ResumeCancelled`). Core 0 sets it from the factory
    /// reset latch before each input call (`m1-firmware-integration` D4): a press during
    /// the reset must not wake the controller the reset's Off is about to pause. A permission
    /// by badge or remote start whose wake has not been sent ends too, and no tap starts anything
    /// (`m4-rfid` D3), and a manual start whose wake has not been sent is taken back
    /// (`m5-manual-start` D8). Nothing else changes: Nova's own resumes and the reset's mode Off are
    /// not affected.
    pub fn hold_local_resume(&mut self, held: bool) {
        self.local_resume_held = held;
        if !held {
            return;
        }
        let mut revoked = self.rfid.revoke_unsent();
        if self.user.start_is_unsent() {
            self.end_start();
            revoked = true;
        }
        let undo = self.button_resume_undo.take();
        let Some(before) = undo.filter(|_| !self.button_resume_spent()) else {
            if revoked {
                // The gate closes and cancels the start before any frame is taken.
                self.update();
            }
            return;
        };
        // Whether the decision still stands (`Resume`) or was cancelled since (a closing
        // gate, a controller reboot): the press's end of the pause is still in force.
        self.run.undo_resume(before);
        // The start too, even one given before that press: the car then waits.
        self.end_start();
        self.emit(EventKind::Button {
            long_press: false,
            action: ButtonAction::ResumeCancelled,
        });
        // The link may still hold the wake target: replace it before any frame is taken.
        // No new time is read here: `update` uses the last call's `now_ms`, and the latch
        // change alone alters the start policy, not any deadline.
        self.update();
    }

    /// The firmware update hold (change `m2-ota-not-while-charging`, design D2, D4): core 1
    /// gives core 0's upload number, 0 for none, before every input call (a level, like
    /// [`Charger::hold_local_resume`]). While a number is given and less than
    /// [`HOLD_MAX_MS`] has passed since the charger first saw it, the gate "firmware update"
    /// is closed: the target is a pause, resumes are refused, a pending resume decision becomes
    /// Nova's own pause and the debug console's `$FE`, `$FD` and `$FR` are refused. A new number
    /// restarts the bound; the same number given again after a 0 does not. That relies on
    /// the firmware's upload numbers (`mailbox.next_upload()`) being unique within a boot:
    /// the same number again is the same upload, a retry of a stale value, never a new one.
    ///
    /// Returns `true` once per number, at the first call that finds its bound passed while
    /// it is still given, for the caller's warning; the gate then reopens and the pause ends
    /// only by the resume rules.
    pub fn hold_for_update(&mut self, now_ms: u64, upload: u32) -> bool {
        self.begin(now_ms);
        let now = self.now_ms;
        if upload == 0 {
            if let Some(seen) = self.update_hold.as_mut() {
                seen.given = false;
            }
        } else if let Some(seen) = self.update_hold.as_mut().filter(|s| s.upload == upload) {
            seen.given = true;
        } else {
            self.update_hold = Some(HoldSeen {
                upload,
                first_seen_ms: now,
                given: true,
                reported: false,
            });
        }
        let expired = match self.update_hold.as_mut() {
            Some(seen) if seen.given && !seen.in_force(now) && !seen.reported => {
                seen.reported = true;
                true
            }
            _ => false,
        };
        // Apply a change at once (the gate, the target and the console limits), as the input
        // call that follows would: the same `now_ms`, no other input.
        if self.update_hold_in_force() != self.resolution.closed.contains(Gate::FirmwareUpdate) {
            self.update();
        }
        expired
    }

    fn update_hold_in_force(&self) -> bool {
        self.update_hold
            .is_some_and(|seen| seen.in_force(self.now_ms))
    }

    /// The access policy, the reader's health and a tap (`m4-rfid` D2, D7): core 1 gives what core 0
    /// shares at every control turn and before each command. A change of the flags or a removed
    /// badge ends the permission that depends on it in this call, before the tap is judged. Returns
    /// what the tap did.
    pub fn observe_rfid(&mut self, now_ms: u64, input: &RfidInput) -> Option<TapEffect> {
        self.begin(now_ms);
        // Before the change, which drops the permission. At boot too: the policy before the stored one
        // requires a badge, so the car there was given nothing.
        let was_armed = self.armed();
        let had_access = !self.rfid.needs_badge(self.now_ms);
        let moved = self.rfid.take(input);
        if !was_armed && self.armed() {
            self.count_as_started(had_access);
        }
        let Some(tap) = input.tap else {
            if moved {
                self.update();
            }
            return None;
        };
        self.observe();
        self.evaluate();
        let effect = self.on_tap(tap);
        self.update();
        Some(effect)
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
    /// `phases` (1 or 3) scales the power and energy counters, and tells load shedding which
    /// phases the vehicle draws on.
    pub fn set_installer(&mut self, now_ms: u64, max_ma: u32, phases: u8) {
        self.begin(now_ms);
        self.cfg.installer_max_ma = max_ma;
        self.cfg.installer_phases = phases;
        if self.user.clamp(max_ma) {
            self.settings_changed();
            self.emit(EventKind::Warning(Warning::SettingsClamped));
        }
        self.update();
    }

    /// Validate and apply a command in this call (D8). A refused command changes nothing:
    /// it is validated before the call evaluates anything (no expiry, no event). A resume and a Boost
    /// are judged again after that, and refused if the evaluation closed a gate; a session limit
    /// too, which the evaluation may have reached or ended.
    pub fn command(&mut self, now_ms: u64, cmd: Command) -> Result<Accepted, Rejected> {
        self.begin(now_ms);
        self.validate(cmd)?;
        self.observe();
        self.evaluate();
        let max_ma = self.cfg.installer_max_ma;
        let now = self.now_ms;
        // Validated above: the setters cannot refuse any more.
        let changed = match cmd {
            Command::SetMode(mode) => {
                let from_off = self.user.settings.mode == Mode::Off && mode.allows_charging();
                // Under the sun, a slot or a Boost, and Nova asks for no pause (`m5-manual-start` D5).
                let charges = self.status(now) == ChargeStatus::Charging
                    && matches!(self.requested, ControllerTarget::Run { .. });
                if from_off {
                    self.button_resume_undo = None;
                    self.end_reached_limit();
                }
                let changed = self.user.set_mode(mode);
                if changed {
                    self.resume_waits = false;
                    self.boost = None;
                    self.short.end();
                }
                if changed && mode == Mode::Normal && charges && self.armed() {
                    self.count_as_started(true);
                }
                match mode {
                    // Its gate, closed by the `update` below, ends a pending resume.
                    Mode::Off => {}
                    // A real Off → Normal is an explicit user resume (owner, 2026-12-13),
                    // deferred to the end of the minimum off time (D11). With a gate closed or
                    // a disabled controller (where `Resume` is refused) it only ends the user
                    // pause.
                    Mode::Normal | Mode::Solar | Mode::Scheduled
                        if from_off && self.off_to_normal_resumes() =>
                    {
                        self.wake.user_resume();
                        self.decide_resume()
                    }
                    Mode::Normal | Mode::Solar | Mode::Scheduled if from_off => {
                        self.run.end_user_pause()
                    }
                    // Nova decides from here on: a pause forgotten earlier must not hold it.
                    Mode::Solar | Mode::Scheduled if changed && self.run.user_pause() => {
                        self.wake.user_resume();
                        self.run.end_user_pause();
                    }
                    Mode::Normal | Mode::Solar | Mode::Scheduled => {}
                }
                changed
            }
            Command::SetPermanentLimit { limit_ma } => {
                self.user.set_permanent(limit_ma, max_ma).unwrap_or(false)
            }
            Command::SetTemporaryLimit {
                limit_ma,
                duration_s,
            } => self
                .user
                .set_temporary(now, limit_ma, duration_s, max_ma)
                .unwrap_or(false),
            Command::ClearTemporaryLimit => self.user.clear_temporary(),
            Command::SetSessionLimit(value) => match self.session_limit_check(value) {
                Ok(true) => {
                    let session = self.energy.session();
                    self.user.set_session_limit(value, session)
                }
                Ok(false) => false,
                Err(refused) => {
                    self.update();
                    return Err(refused);
                }
            },
            Command::ClearSessionLimit => self.user.end_session_limit(),
            Command::Pause => {
                if self.user.settings.mode.allows_charging() {
                    self.pause_by_user();
                }
                false
            }
            Command::Resume => {
                let grants = self.remote_start_grants(&self.resolution);
                let starts = self.may_give_start(&self.resolution);
                let resumes = match self.command_resume_check(&self.resolution) {
                    Ok(resumes) => resumes,
                    Err(refused) => {
                        self.update();
                        return Err(refused);
                    }
                };
                self.button_resume_undo = None;
                // Not one that an automation repeats, during the pause of a try for instance.
                if grants || self.run.user_pause() {
                    self.wake.user_resume();
                }
                if grants {
                    self.rfid.grant(Holder::Remote, now, true);
                }
                if starts {
                    self.start_by_hand();
                }
                self.end_reached_limit();
                if resumes {
                    self.decide_resume();
                }
                false
            }
            Command::Boost { duration_s } => {
                let resumes = match self.boost_check(duration_s) {
                    Ok(resumes) => resumes,
                    Err(refused) => {
                        self.update();
                        return Err(refused);
                    }
                };
                self.button_resume_undo = None;
                self.end_reached_limit();
                self.short.end();
                if self.boost.is_none() {
                    self.wake.user_resume();
                }
                self.boost = Some(Boost::starting(now, duration_s));
                if resumes {
                    self.decide_resume();
                }
                false
            }
            Command::StopBoost => {
                self.boost = None;
                false
            }
        };
        self.user.asked |= cmd.is_stored();
        if changed {
            self.settings_changed();
        }
        self.update();
        Ok(Accepted {
            settings_rev: self.user.rev,
        })
    }

    /// Side-effect free validation of a command at `now_ms` (D8).
    fn validate(&self, cmd: Command) -> Result<(), Rejected> {
        let max_ma = self.cfg.installer_max_ma;
        match cmd {
            Command::SetPermanentLimit { limit_ma } => UserState::check_limit(limit_ma, max_ma),
            Command::SetTemporaryLimit {
                limit_ma,
                duration_s,
            } => self
                .user
                .check_temporary(self.now_ms, limit_ma, duration_s, max_ma)
                .map(|_| ()),
            Command::Resume => self.command_resume_check(&self.resolve_now()).map(|_| ()),
            Command::SetMode(Mode::Solar) if !self.solar.enabled() => Err(Rejected::SolarOff),
            Command::SetMode(Mode::Scheduled) if !self.slotted.on() => Err(Rejected::ScheduleOff),
            Command::SetSessionLimit(value) => self.session_limit_check(value).map(|_| ()),
            Command::Boost { duration_s } => self.boost_check(duration_s).map(|_| ()),
            Command::SetMode(_)
            | Command::ClearTemporaryLimit
            | Command::ClearSessionLimit
            | Command::StopBoost
            | Command::Pause => Ok(()),
        }
    }

    /// `SetSessionLimit` (`m2-session-limits` D1, `m3-vehicle-data` D4). `Ok(false)`: the reached
    /// limit asked again, which changes nothing, its value available or not. Pure.
    fn session_limit_check(&self, value: LimitValue) -> Result<bool, Rejected> {
        value.check()?;
        let in_force = self.user.session_limit;
        if in_force.is_some_and(|limit| limit.is_asked_again(value)) {
            return Ok(false);
        }
        if !self.vehicle.allows(value, self.now_ms) {
            return Err(Rejected::VehicleValueUnavailable);
        }
        Ok(true)
    }

    // ---- debug console (change `m1-debug-console`, design D5, D6) ----------------------

    /// Hand the link a debug-console command, checked against the charger's limits as of
    /// this call (`Link::submit_console`). `Err` carries the outcome of a command ended at
    /// once: expired (`now_ms` ≥ `send_by_ms`) or refused; after `Ok` the outcome comes
    /// from [`Charger::take_console_outcome`]. A command still pending past its own
    /// deadline is expired by the link before this one is judged.
    pub fn console_submit(
        &mut self,
        now_ms: u64,
        request: ConsoleRequest,
    ) -> Result<(), ConsoleOutcome> {
        self.begin(now_ms);
        self.observe();
        self.update();
        let submitted = self.link.submit_console(self.now_ms, request);
        self.observe();
        self.emit_changes();
        submitted
    }

    /// The outcome of the last accepted console command, once.
    pub fn take_console_outcome(&mut self) -> Option<ConsoleOutcome> {
        self.link.take_console_outcome()
    }

    // ---- installer commands (change `m3-cable-current-detection`) ----------------------

    /// Hand the link one installer command and the grant that allows it
    /// (`Link::submit_installer`), with the holds and limits as of this call. `Err` carries
    /// the outcome of a command ended at once; after `Ok` it comes from
    /// [`Charger::take_installer_outcome`].
    pub fn submit_installer(
        &mut self,
        now_ms: u64,
        command: InstallerCommand,
        grant: InstallerGrant,
        send_by_ms: u64,
    ) -> Result<(), InstallerOutcome> {
        self.begin(now_ms);
        self.observe();
        self.update();
        let submitted = self
            .link
            .submit_installer(self.now_ms, command, grant, send_by_ms);
        self.observe();
        self.emit_changes();
        submitted
    }

    /// The controller was told to restart, and neither its start nor the end of the wait was seen.
    pub fn controller_restarting(&self) -> bool {
        self.link.controller_restarting()
    }

    /// The outcome of the last accepted installer command, once.
    pub fn take_installer_outcome(&mut self) -> Option<InstallerOutcome> {
        self.link.take_installer_outcome()
    }

    /// `send_by_ms` of the frame just returned by [`Charger::poll_transmit`] if it is a
    /// console frame: the runtime writes it only before that time, else calls
    /// [`Charger::console_not_sent`].
    pub fn console_send_by(&self) -> Option<u64> {
        self.link.console_send_by()
    }

    /// The console frame just returned by [`Charger::poll_transmit`] was not written: it
    /// ends `expired` (`Link::console_not_sent`). What `poll_transmit` noted for a console
    /// `$FS` or `$FE` stays: an earlier off window, or a wake taken as unconfirmed until the
    /// next state reading, both on the side of a longer off time; and, for `$FE`, the next
    /// reading is not taken as a local resume (a user pause stays).
    pub fn console_not_sent(&mut self, now_ms: u64) {
        self.begin(now_ms);
        self.link.console_not_sent(self.now_ms);
    }

    /// The request whose restored set the frame just returned re-applies (design D6).
    pub fn console_reapplied(&self) -> Option<u32> {
        self.link.console_reapplied()
    }

    /// The charger's inputs to the console guards, on every turn (design D5).
    fn console_limits(&self) -> ConsoleLimits {
        // The cable (PP) cap is a hard ceiling too: fresh at its value, stale at its safe
        // value (refused above it rather than ignored), absent when no cable limit shows.
        let cable_ma = self.resolution.cap(CapSource::Cable).state.value_ma();
        let mut ceiling_ma = cable_ma.map_or(self.cfg.installer_max_ma, |c| {
            c.min(self.cfg.installer_max_ma)
        });
        let mut permitted_ma = self.resolution.permitted_ma;
        if self.decided.1 == Decision::Short {
            permitted_ma = permitted_ma.min(wake::SHORT_CURRENT_MA);
            ceiling_ma = ceiling_ma.min(permitted_ma);
        }
        ConsoleLimits {
            ceiling_ma,
            // Computed whatever the target, a pause included (D5 `capacity_mismatch`).
            permitted_ma,
            reset_latch: self.local_resume_held,
            enable_not_before_ms: self.run.min_off_end_ms(),
            update_hold: self.resolution.closed.contains(Gate::FirmwareUpdate),
            rfid_closed: self.resolution.closed.contains(Gate::Rfid),
            installer_max_ma: self.cfg.installer_max_ma,
        }
    }

    /// A short charge runs or is about to start: no pause, stop or gate holds it.
    fn short_charge(&self) -> bool {
        self.decided.1 == Decision::Short && self.wake_allowed()
    }

    /// The permitted current to report, with the 8 A of a short charge, which are no cap of the
    /// resolver.
    fn permitted_ma(&self) -> u32 {
        let permitted_ma = self.resolution.permitted_ma;
        if self.short_charge() {
            permitted_ma.min(wake::SHORT_CURRENT_MA)
        } else {
            permitted_ma
        }
    }

    /// The next frame to write to the UART, chosen now (link design D3).
    pub fn poll_transmit(&mut self, now_ms: u64) -> Option<Frame> {
        self.begin(now_ms);
        self.observe();
        self.update();
        let frame = self.link.poll_transmit(self.now_ms)?;
        if self.link.console_send_by().is_some() {
            // A console frame is not Nova's decision: the latches learn its effect from the
            // readings (a sleep seen without Nova's `$FS` waits for a resume). Only the
            // minimum off time is taken at once, as for any frame that may open or close
            // the relay; Nova's own wake bookkeeping (button undo, resume decision) stays.
            // A console `$FE` also marks the wake it may cause as not a local resume, so a
            // user pause survives it (debug-console D6).
            if is_sleep_frame(&frame) {
                let last = self.obs.last_state.map(|o| o.value);
                self.run.pause_sent(self.now_ms, last);
            } else if is_enable_frame(&frame) {
                self.run.enable_sent();
                self.run.console_wake_sent();
            }
            self.update();
        } else if is_sleep_frame(&frame) {
            self.wake.sleep_sent();
            // Every `$FS`, the post-`$AB` re-send included: with the `$AT 00` boot marker
            // lost the last known state is the previous boot's, and it may be active (D11,
            // coordinator decision after the code review). A `$FS` to a controller last
            // seen sleeping or in 0x00 does not restart the window (amendment A).
            let last = self.obs.last_state.map(|o| o.value);
            self.run.pause_sent(self.now_ms, last);
            // The window may have restarted: hand the link the new start policy now.
            self.update();
        } else {
            if self.link.switch_off_pending() {
                self.wake.disable_sent();
            }
            if is_wake_frame(&frame) {
                // The `$SB` under a pause starts nothing (`m2-session-limits` D4b): a second press
                // still means "stay paused", and no sun is expected.
                if self.requested != ControllerTarget::Pause {
                    self.button_resume_undo = None;
                    if self.start_sent_ms.is_none() {
                        self.start_sent_ms = Some(self.now_ms);
                    }
                }
                if is_enable_frame(&frame) {
                    self.rfid.wake_sent();
                    self.user.start_wake_sent();
                    let vehicle = self.vehicle_connected(self.now_ms) == Some(true);
                    self.wake.enable_sent(vehicle);
                    self.run.enable_sent();
                } else {
                    // A `$SB` wakes no sleeping controller: its `$FE` comes next.
                    let last = self.obs.last_state.map(|o| o.value);
                    if self.requested != ControllerTarget::Pause && last != Some(STATE_SLEEPING) {
                        self.rfid.wake_sent();
                        self.user.start_wake_sent();
                    }
                    self.run.wake_sent();
                }
            }
            self.observe();
            self.emit_changes();
        }
        Some(frame)
    }

    /// Whether the frame just returned by [`Charger::poll_transmit`], a `$FD` by
    /// [`Link::switch_off_pending`], may still be written at `now_ms`. Asked right before the write:
    /// the runtime can stall after it took the frame. `false`: it must not be written, and the try is
    /// not used.
    pub fn confirm_switch_off(&mut self, now_ms: u64) -> bool {
        if !self.link.switch_off_pending() {
            return false;
        }
        self.begin(now_ms);
        if !self.link.confirm_switch_off(self.now_ms) {
            self.wake.disable_cancelled();
            return false;
        }
        true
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
        let expiry = |at: Option<u64>, age_ms: u32| at.map(|at| after(after(at, age_ms), 1u64));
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
                .map(|t| after(t, self.cfg.resume_dwell_ms)),
        );
        consider(Some(self.run.min_off_end_ms()));
        consider(self.solar.next_fall_ms());
        consider(self.rfid.expires_at_ms());
        consider(self.user.start_ends_at_ms());
        consider(self.start_sent_ms.map(|t| after(t, START_MAX_MS)));
        // The update hold's bound: the gate reopens then without any other input.
        consider(
            self.update_hold
                .filter(|seen| seen.given)
                .map(|seen| after(seen.first_seen_ms, HOLD_MAX_MS)),
        );
        deadline
    }

    /// Canonical state; stale flags and the status are computed at `now_ms`.
    pub fn state(&self, now_ms: u64) -> ChargerState {
        let snap = self.link.snapshot();
        let polls = &self.link.config().polls;
        let up = self.link.health() == Health::Up;
        let stale = |at: u64, period_ms: u32| {
            let max_age = u64::from(period_ms.saturating_mul(READING_POLL_PERIODS));
            !up || now_ms.checked_sub(at).is_none_or(|age| age > max_age)
        };
        let r = &self.resolution;
        let status = self.status(now_ms);
        let enabled = up && status != ChargeStatus::Disabled;
        // Under its boot lock the controller does not read its pilot: a car that waits may be there.
        let blind = self.armed() && !boot_lock_released(snap);
        let vehicle = self
            .vehicle_connected(now_ms)
            .filter(|there| *there || !blind);
        let voltage = self.effective_voltage();
        ChargerState {
            seq: self.events.seq(),
            link: self.link_status(),
            status,
            vehicle_wake: if enabled && self.short_charge() {
                Some(VehicleWake::Short)
            } else {
                self.wake.status(enabled && self.wake_allowed())
            },
            settings: self.user.settings,
            settings_rev: self.user.rev,
            shedding: self.shedder.status(),
            user_limit_ma: self.user.limit().effective_ma(now_ms),
            permitted_ma: self.permitted_ma(),
            binding: r.binding,
            caps: r.caps,
            closed: r.closed,
            requested: self.requested,
            controller_capacity_ma: snap.capacity_a.map(|o| Value {
                value: u32::from(o.value) * 1000,
                observed_at_ms: o.observed_at_ms,
                stale: stale(o.observed_at_ms, polls.status_ms),
            }),
            controller_max_ma: snap.controller_max_a.map(|o| Value {
                value: u32::from(o.value) * 1000,
                observed_at_ms: o.observed_at_ms,
                stale: stale(o.observed_at_ms, polls.current_range_idle_ms),
            }),
            cable_at_least_a: snap.cable_at_least_a.filter(|_| vehicle == Some(true)),
            temperature_limited_a: self.temperature_limited_a(status, stale),
            measured_current_ma: snap.meter.map(|o| Value {
                value: o.value.current_ma,
                observed_at_ms: o.observed_at_ms,
                stale: stale(o.observed_at_ms, polls.meter_ms),
            }),
            voltage,
            voltage_check_disabled: snap.voltage_check_disabled,
            power_w: snap.meter.and_then(|o| {
                Some(Value {
                    value: power_w(
                        o.value.current_ma,
                        voltage.value_mv,
                        self.cfg.installer_phases,
                    )?,
                    observed_at_ms: o.observed_at_ms,
                    stale: stale(o.observed_at_ms, polls.meter_ms),
                })
            }),
            energy: self.energy.counters(),
            vehicle_connected: vehicle,
            vehicle_fresh_until_ms: vehicle.and(self.vehicle_fresh_until_ms()),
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
                    stale: stale(o.observed_at_ms, polls.temperatures_ms),
                })
            }),
            // A free charger is not paused: nothing to count down to.
            resume_at_ms: self
                .resume_at_ms(now_ms)
                .filter(|_| status != ChargeStatus::Disconnected),
            button_owned: self.button_owned(),
            events_dropped: self.events.dropped(),
            pause_confirmed_at_ms: self.obs.pause_confirmed_at_ms,
            update_hold: self
                .update_hold
                .filter(|_| r.closed.contains(Gate::FirmwareUpdate))
                .map(|seen| UpdateHold {
                    upload: seen.upload,
                    since_ms: seen.first_seen_ms,
                }),
        }
    }

    /// [`reduced_by_temperature`] on readings that still count: link synced, vehicle plugged in, not
    /// paused, capacity and temperature not `stale` (observed at, poll period).
    fn temperature_limited_a(
        &self,
        status: ChargeStatus,
        stale: impl Fn(u64, u32) -> bool,
    ) -> Option<u8> {
        let snap = self.link.snapshot();
        let polls = &self.link.config().polls;
        let running = matches!(status, ChargeStatus::Connected | ChargeStatus::Charging)
            && matches!(self.requested, ControllerTarget::Run { .. });
        // Without its temperature check the controller never lowers the current.
        if !running || snap.check_state(SafetyCheck::Temperature) == CheckState::Off {
            return None;
        }
        let applied = snap
            .capacity_a
            .filter(|o| !stale(o.observed_at_ms, polls.status_ms))?;
        let temperatures = snap
            .temperatures
            .filter(|o| !stale(o.observed_at_ms, polls.temperatures_ms))?;
        let currents = Currents {
            applied_a: applied.value,
            asked_a: self.link.current_applied_for()?,
            max_a: snap.current_range?.value.max_a,
        };
        reduced_by_temperature(currents, &temperatures.value)
    }

    /// The controller's safety checks and fault counts, as last read: kept while the link is down.
    pub fn controller_health(&self) -> ControllerHealth {
        ControllerHealth::of(self.link.snapshot())
    }

    fn vehicle_connected(&self, now_ms: u64) -> Option<bool> {
        vehicle_presence(
            self.link.snapshot(),
            self.link.health(),
            now_ms,
            u64::from(self.ages.state_ms),
        )
    }

    /// The last time `vehicle_presence` can still hold on the readings it now uses (inclusive),
    /// by the same age rule.
    fn vehicle_fresh_until_ms(&self) -> Option<u64> {
        let snapshot = self.link.snapshot();
        let max_age_ms = u64::from(self.ages.state_ms);
        let (state, vflags) = (snapshot.state?, snapshot.vflags?);
        Some(after(state.observed_at_ms, max_age_ms).min(after(vflags.observed_at_ms, max_age_ms)))
    }

    // ---- input path -------------------------------------------------------------------

    fn begin(&mut self, now_ms: u64) {
        // A time lower than one already seen counts as no elapsed time, as in the link.
        self.now_ms = self.now_ms.max(now_ms);
        if !self.started {
            self.started = true;
            self.run = RunLatches::new(self.now_ms);
            // Restored settings changed (clamped, or a raising temporary limit dropped): report them
            // so the config layer persists them (`settings_rev` > 0).
            if self.user.rev > 0 {
                self.settings_changed();
            }
            if self.clamped_at_start {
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
        if link_events.iter().any(|e| matches!(e, LinkEvent::Down)) {
            self.run.link_cut();
            self.wake.stopped();
        }
        if link_events
            .iter()
            .any(|e| matches!(e, LinkEvent::InstallerResync))
        {
            self.run.installer_resync();
        }
        if link_events
            .iter()
            .any(|e| matches!(e, LinkEvent::ControllerRebooted { .. }))
        {
            self.run.controller_rebooted(now);
            self.wake.rebooted();
            self.short.end();
            // A controller reboot loses the sleep the hint vouches for (design D5).
            self.start_hint = None;
            self.start_sent_ms = None;
            self.rfid.revoke();
        }
        if self.link.console_sending().is_none() {
            self.run.console_exchange_ended();
        }
        let snap = self.link.snapshot();
        let rc = snap.run_command;
        let state = snap.state;
        // After the cut and the reboot of this call, before its reading is judged
        // (`m2-stop-while-resyncing` D1).
        if self.link.health() == Health::Up {
            self.run.link_synced();
        }
        // A new run command or answer voids a confirmation: only a reading received after it
        // (in wire order, one line per call) can show its effect.
        let rc_changed = rc != self.obs.last_rc;
        if rc_changed {
            self.obs.pause_confirmed_at_ms = None;
        }
        let final_answer =
            |c: &RunCommand| matches!(c.outcome, RunOutcome::Accepted | RunOutcome::Refused);
        if let Some(c) = rc.filter(final_answer) {
            let newly = self.obs.last_rc.is_none_or(|p| {
                p.sent_at_ms != c.sent_at_ms || p.op != c.op || p.outcome != c.outcome
            });
            if newly && c.op == RunOp::Enable {
                self.run.resume_answered();
                self.wake.enable_answered(c.outcome == RunOutcome::Accepted);
            }
        }
        if let Some(o) = state.filter(|o| Some(*o) != self.obs.last_state) {
            // No turn may have come while the last reading was too old: that time was not watched.
            let too_old = self.obs.last_state.is_some_and(|last| {
                now.saturating_sub(last.observed_at_ms) > u64::from(self.ages.state_ms)
            });
            if too_old {
                self.wake.stopped();
            }
            let state = run_state_of(snap, o.value);
            self.obs.last_state = Some(o);
            if shows_start_outcome(state, rc) {
                self.start_sent_ms = None;
            }
            let pause_accepted =
                rc.is_some_and(|c| c.op == RunOp::Sleep && c.outcome == RunOutcome::Accepted);
            self.obs.pause_confirmed_at_ms =
                (pause_accepted && !rc_changed && o.value == STATE_SLEEPING)
                    .then_some(o.observed_at_ms);
            // A controller that wakes after a restart that the installer asked for starts, even
            // when its `$AB` was lost: nobody pressed the button.
            let no_local_press = !self.press_can_wake() || self.controller_restarting();
            // Only the first observation after Nova's start may use the hint, whatever it shows.
            let handed_over = self.start_hint.take().is_some_and(|(hint, from_ms)| {
                let own_pause = match hint {
                    StartHint::OwnPause => boot_lock_released(snap),
                    StartHint::SupplyDip => {
                        self.armed()
                            && self.user.start_given()
                            && shows_clear(snap, VFLAG_DELAY_TIMER)
                    }
                };
                own_pause
                    && o.value == STATE_SLEEPING
                    && self.link.health() == Health::Up
                    && o.observed_at_ms.saturating_sub(from_ms) < HANDOVER_MAX_MS
            });
            if handed_over {
                self.run.handed_over();
            }
            let was_asleep = self.run.read_asleep();
            self.run.on_state(now, state, rc, no_local_press);
            if !snap.own_disabled {
                let short = self.decided.1 == Decision::Short;
                self.wake.read(o.value, now, short);
            }
            // The vflags of the same line.
            let relay_closed = snap.vflags.is_some_and(|v| {
                v.observed_at_ms == o.observed_at_ms && v.value & VFLAG_RELAY_CLOSED != 0
            });
            self.run
                .asleep_with_the_relay(now, o.value == STATE_SLEEPING && relay_closed);
            if o.value == STATE_SLEEPING && self.run.in_cut {
                // A restart explains a wake, not a stop.
                self.run
                    .sleep_reported_while_down(rc, was_asleep, self.no_local_press());
            }
        }
        self.obs.last_rc = rc;
        let before = self.energy.counters();
        let departure = self.energy.observe(&Turn {
            snapshot: snap,
            health: self.link.health(),
            now_ms: now,
            state_max_age_ms: self.ages.state_ms,
            voltage_mv: self.effective_voltage().value_mv,
            phases: self.cfg.installer_phases,
        });
        let counters = self.energy.counters();
        let present = counters.presence == Some(true);
        if self.short.enabled && counters.plug_ins != before.plug_ins {
            self.short.plugged_ms = Some(now);
        }
        let charging = self.status(now) == ChargeStatus::Charging;
        self.vehicle.follow(now, present, charging);
        // Not `departure`, which also tells an absence found at boot: no vehicle left then.
        if before.presence == Some(true) && counters.presence == Some(false) {
            self.short.end();
            self.wake.unplugged();
            self.boost = None;
            self.rfid.vehicle_left();
        }
        // At each line: a vehicle seen in time keeps the permission, whatever comes after it.
        let seen = self.vehicle_seen();
        self.rfid.follow(now, seen);
        // Not used while the option is off, so nothing is written for it then.
        if self.manual_start && self.user.follow_start(now, seen, self.known_absent()) {
            self.settings_changed();
        }
        let limit_ended = match departure {
            Some(Departure::SessionEnded) => self.user.end_session_limit(),
            Some(Departure::AbsentAtBoot) => self.user.end_limit_of_a_past_session(),
            None => false,
        };
        if limit_ended {
            self.settings_changed();
        }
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
                    FeatureOutcome::NotFollowed => self.button_failed_on = self.firmware_string(),
                    // A request does not outlive the sync generation that made it.
                    FeatureOutcome::WriteRefused => {
                        self.button_refused_gen = self.button_checked_gen;
                    }
                    _ => {}
                }
                self.button_ownership(self.no_local_press());
                return;
            }
            // Levels (health, gates, current) are reported by change-only events.
            LinkEvent::Synced { .. }
            | LinkEvent::Down
            | LinkEvent::Unsupported
            | LinkEvent::InstallerResync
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
        let session = self.energy.session();
        if self.user.follow_session(session, &self.vehicle) {
            self.settings_changed();
        }
        let asked_ma = self.asked_ma();
        self.shed(asked_ma);
        if self.short.active() {
            let charging = self.status(now) == ChargeStatus::Charging;
            self.short.follow(now, charging);
        }
        let handed_over = self.who_decides();
        self.follow_sun(asked_ma, handed_over);
        // A pause from before the plug-in only puts the short charge off: a badge that ends it in time
        // still gives it.
        let plugged_ms = if self.run.user_pause() {
            None
        } else {
            self.short.take_plug_in(now)
        };
        if let Some(plugged_ms) = plugged_ms.filter(|_| self.short_wait()) {
            self.short.begin(plugged_ms);
            self.decided.1 = Decision::Short;
            self.follow_sun(asked_ma, false);
        }
        let r = self.resolve_now();
        self.resolution = r;
        if self.other_gates_closed().is_empty() {
            self.gates_open_since_ms.get_or_insert(now);
        } else {
            self.gates_open_since_ms = None;
        }
        if !r.closed.is_empty() {
            self.start_sent_ms = None;
            let was_resuming = self.run.wait();
            self.resume_waits |= was_resuming && self.only_waits(&r);
        }
        self.start = self
            .run
            .start(now, r.closed.is_empty(), self.dwell_passed(now));
        let short = self.decided.1 == Decision::Short;
        let wake_allowed = self.wake_allowed();
        self.wake.evaluate(now, wake_allowed, short);
        self.start = self.wake.start(self.start);
        self.requested = match r.target {
            _ if self.run.user_pause() || self.wake.pausing() => ControllerTarget::Pause,
            ControllerTarget::Run { current_a } if short => ControllerTarget::Run {
                current_a: current_a.min(wake::SHORT_CURRENT_A),
            },
            target => target,
        };
    }

    /// Nothing but the wake itself holds the charge: no gate, mode Off nor user pause.
    fn wake_allowed(&self) -> bool {
        self.resolution.closed.is_empty() && !self.run.user_pause()
    }

    /// A vehicle that arrives now finds a wait for the sun or the schedule, which the short charge
    /// passes over (`m3-disable-while-paused` D7). Any other gate goes on holding it.
    fn short_wait(&self) -> bool {
        match self.decided.1 {
            Decision::Wait => self.slotted.on(),
            Decision::Sun => self.solar.enabled() && self.solar.cap().value_ma() == Some(0),
            Decision::Full | Decision::Short => false,
        }
    }

    /// The current that Nova asked for in the previous evaluation: 6 A from the moment the link is
    /// down, and 0 during a pause, its dwell included (`Hold` on a controller that sleeps), and
    /// from the `$FD` of a wake to its `$FE`, also when a pause and a resume came in between.
    fn asked_ma(&self) -> u32 {
        if self.wake.switching() || self.link.switch_off_runs(self.now_ms) {
            return 0;
        }
        let asleep = matches!(self.run_state(), Some(STATE_SLEEPING | STATE_BOOT));
        let held = self.start == Start::Hold && asleep;
        match self.requested {
            ControllerTarget::Run { current_a } if !held => u32::from(current_a) * 1000,
            ControllerTarget::Run { .. } | ControllerTarget::Pause => 0,
        }
    }

    /// Moves the load shedding cap to `now_ms`.
    fn shed(&mut self, commanded_ma: u32) {
        let snapshot = self.link.snapshot();
        let turn = shedder::Turn {
            now_ms: self.now_ms,
            meter: snapshot.meter.map(|o| Observed {
                value: o.value.current_ma,
                observed_at_ms: o.observed_at_ms,
            }),
            commanded_ma,
            voltage_mv: self.effective_voltage().value_mv,
            phases: self.cfg.installer_phases,
        };
        self.shedder.evaluate(&turn);
    }

    /// Works out who decides now (`m2-schedule-boost` D1), without a Boost whose time has passed.
    /// Returns whether the clock, the goal or the end of a Boost hands the charge to the sun, not a
    /// mode that the user chose (D6).
    fn who_decides(&mut self) -> bool {
        self.slotted
            .follow(self.user.known_unix_s(self.now_ms), self.cfg.schedule_seed);
        if self.run.user_pause() {
            self.start_sent_ms = None;
        }
        self.boost = self.boost.filter(|boost| boost.runs(self.now_ms));
        let mode = self.user.settings.mode;
        let mut decision = self.decision_now();
        let (last_mode, last) = self.decided;
        if decision == Decision::Full && self.short.active() {
            self.short.end();
        }
        let was_full = matches!(last, Decision::Full | Decision::Short);
        let ends = match last {
            // The sun, chosen by the user, holds the current of a start by its own rules.
            Decision::Full | Decision::Short if decision == Decision::Sun => mode == last_mode,
            Decision::Full | Decision::Short | Decision::Sun => decision == Decision::Wait,
            Decision::Wait => false,
        };
        // Solar charging disabled has no current to hold a start at.
        let holds = was_full || self.solar.enabled();
        if ends && holds && self.starting() {
            // A start finishes first (D6b). It only keeps what was: it makes no decision Full.
            decision = last;
        }
        if last == Decision::Short && decision != Decision::Short {
            self.wake.short_ended(self.now_ms);
        }
        self.decided = (mode, decision);
        was_full && decision == Decision::Sun && mode == last_mode
    }

    /// The table of D1 at the last minute read.
    fn decision_now(&self) -> Decision {
        let facts = self
            .slotted
            .now(self.energy.session(), self.solar.enabled());
        let decision = decide(self.user.settings.mode, self.boost.is_some(), facts);
        if self.short.active() && decision != Decision::Full {
            Decision::Short
        } else {
            decision
        }
    }

    /// A start of Nova's is in progress.
    fn starting(&self) -> bool {
        self.start_sent_ms
            .is_some_and(|at| self.now_ms.saturating_sub(at) < START_MAX_MS)
    }

    /// Moves the solar cap to `now_ms`, with the readings of the shedder's evaluation.
    fn follow_sun(&mut self, asked_ma: u32, handed_over: bool) {
        let state = self.run_state();
        let starting = self.starting();
        // A 0x00 read on the way of a wake starts the off time: nothing is held for that.
        let asked_ma = match self.requested {
            ControllerTarget::Run { current_a } if starting => u32::from(current_a) * 1000,
            _ => asked_ma,
        };
        let turn = solar::Turn {
            now_ms: self.now_ms,
            selected: self.decided.1 == Decision::Sun,
            handed_over,
            asked_ma,
            charge: match state {
                _ if starting => Charge::Starting,
                Some(run_state::STATE_NO_VEHICLE) => Charge::NoVehicle,
                Some(state) if run_state::is_active(state) => Charge::Running,
                _ => Charge::None,
            },
            voltage_mv: self.effective_voltage().value_mv,
            phases: self.cfg.installer_phases,
        };
        let (inputs, ev) = self.shedder.measured();
        self.solar.evaluate(&turn, inputs, ev);
    }

    /// Nova only waits, for the sun or for the schedule (`m2-solar-divert` D6b, `m2-schedule-boost`
    /// D5): a resume is then accepted, and waits. Not in mode Solar with the option off, when no sun
    /// ever counts. Pure.
    ///
    /// While the sun does not decide there is no solar cap: with every other cap high enough, the
    /// gate "below minimum" is then open.
    fn only_waits(&self, r: &Resolution) -> bool {
        let others_allow = r
            .caps
            .iter()
            .filter(|cap| cap.source != CapSource::Solar)
            .filter_map(|cap| cap.state.value_ma())
            .all(|ma| ma >= MIN_CHARGE_MA);
        let closes = |gate| r.closed.iter().eq([gate]);
        others_allow
            && (closes(Gate::Schedule) || (self.solar.enabled() && closes(Gate::BelowMinimum)))
    }

    /// The closed gates of `r` that are more than a wait: neither a reached session limit nor a
    /// wait for the sun or the schedule. A resume ends the first and waits for the second. Pure.
    fn gates_beyond_waits(&self, r: &Resolution) -> Gates {
        let closed = r.closed.without(Gate::SessionLimit);
        if self.only_waits(&Resolution { closed, ..*r }) {
            return Gates::NONE;
        }
        closed
    }

    /// The boot lock may go while the controller sleeps: it would hide, for as long as the pause
    /// lasts, that the car left (`m2-session-limits` D4b, `m4-unlock-every-pause` D3). Under the
    /// lock a press starts nothing, so it stays while one could act.
    fn pause_unlocks(&self) -> bool {
        !keeps_the_lock(self.resolution.closed)
            && self.no_local_press()
            && self.now_ms >= self.run.min_off_end_ms()
    }

    /// The resolution at `now_ms` from the current snapshot and settings, with the load
    /// shedding and solar caps and the decision of the last evaluation. Pure.
    fn resolve_now(&self) -> Resolution {
        self.resolve_as(self.decided.1)
    }

    /// [`Charger::resolve_now`] if this were the decision.
    fn resolve_as(&self, decision: Decision) -> Resolution {
        let mut inputs = resolver_inputs(
            self.link.snapshot(),
            self.link.health(),
            self.ages,
            self.now_ms,
            self.cfg.installer_max_ma,
            self.user.limit(),
            self.user.settings.mode == Mode::Off,
        );
        inputs.firmware_update = self.update_hold_in_force();
        inputs.session_limit_reached = self.user.session_limit_reached();
        inputs.waits_for_schedule = decision == Decision::Wait;
        inputs.needs_badge = self.rfid.needs_badge(self.now_ms);
        inputs.needs_start = self.needs_start();
        inputs.load_shedding = self.shedder.cap();
        if decision == Decision::Sun {
            inputs.solar = self.solar.cap();
        }
        resolve(&inputs)
    }

    fn update(&mut self) {
        if self.button_resume_spent() {
            self.button_resume_undo = None;
        }
        self.evaluate();
        self.check_button();
        let kind = match self.requested {
            ControllerTarget::Run { current_a } => TargetKind::Run {
                current_a,
                start: self.start,
            },
            ControllerTarget::Pause if self.pause_unlocks() => TargetKind::PauseUnlock,
            ControllerTarget::Pause => TargetKind::Pause,
        };
        let generation = self.link.snapshot().sync_generation;
        self.link
            .set_target(self.now_ms, Target { generation, kind });
        self.link.set_console_limits(self.console_limits());
        self.next_refresh_ms = after(self.now_ms, REFRESH_MS);
        // `set_target` may report a stale target; take it now.
        self.observe();
        self.emit_changes();
    }

    // ---- badge access (change `m4-rfid`, design D2, D3) -------------------------------

    /// A known badge was presented: the table of D2, right after an evaluation.
    fn on_tap(&mut self, tap: BadgeTap) -> TapEffect {
        if self.rfid.is_free() || tap.slot >= BADGE_SLOTS {
            return TapEffect::Ignored;
        }
        let may_start = self.tap_may_start(tap);
        match self.rfid.holder(self.now_ms) {
            Some(Holder::Badge(slot)) if slot != tap.slot => TapEffect::Ignored,
            Some(_) if !(may_start && self.asleep_until_a_resume()) => {
                self.stop_by_badge();
                TapEffect::Stopped
            }
            _ if may_start && self.start_by_badge(tap) => TapEffect::Started,
            _ => TapEffect::Ignored,
        }
    }

    /// The tap and what Nova knows of the controller are recent enough for a start. The age of the
    /// state is the one of the fault gate.
    fn tap_may_start(&self, tap: BadgeTap) -> bool {
        !self.local_resume_held
            && self.link.health() == Health::Up
            && self.resolution.controller_fault != FaultStatus::Stale
            && self.now_ms.saturating_sub(tap.at_ms) <= TAP_MAX_AGE_MS
            && self.rfid.can_read_badges(self.now_ms)
    }

    /// Only a resume ends the pause, and the relay is open: with it still closed, or a wake whose
    /// outcome is not read yet, a tap is a stop.
    fn asleep_until_a_resume(&self) -> bool {
        matches!(self.run_state(), Some(STATE_SLEEPING | STATE_BOOT))
            && !self.run.wake_unread()
            && (self.run.user_pause() || self.user.session_limit_reached())
    }

    /// Never refused: with the link down the pause follows when it is back. The gate that closes
    /// cancels a pending start.
    fn stop_by_badge(&mut self) {
        self.rfid.revoke();
        self.short.end();
        self.boost = None;
        self.resume_waits = false;
    }

    /// Permission and resume together, or neither.
    fn start_by_badge(&mut self, tap: BadgeTap) -> bool {
        let Ok(resumes) = self.badge_check(&self.resolution) else {
            return false;
        };
        self.button_resume_undo = None;
        let vehicle_seen = self.vehicle_seen();
        self.rfid
            .grant(Holder::Badge(tap.slot), tap.at_ms, vehicle_seen);
        self.wake.user_resume();
        self.end_reached_limit();
        if resumes {
            self.decide_resume();
        }
        true
    }

    /// A badge start, or a manual one, is a resume judged with its permission, and that waits for the
    /// current as it does for the schedule. The minimum off time defers it. `Ok(false)`: nothing to
    /// resume. Pure.
    fn badge_check(&self, r: &Resolution) -> Result<bool, Rejected> {
        let closed = r.closed.without(Gate::Schedule).without(Gate::BelowMinimum);
        match self.permitted_resume_check(&Resolution { closed, ..*r }) {
            Err(Rejected::TooSoon { .. }) => Ok(true),
            answer => answer,
        }
    }

    /// [`Charger::resume_check`] as if the permission were given. The gate may have closed with its
    /// `$FS` sent and not read yet: like a reached limit, the minimum off time counts all the same.
    /// Pure.
    fn permitted_resume_check(&self, r: &Resolution) -> Result<bool, Rejected> {
        let closed = r.closed.without(Gate::Rfid).without(Gate::ManualStart);
        let resumes = self.resume_check(&Resolution { closed, ..*r })?;
        match self.run.too_soon_s(self.now_ms) {
            0 => Ok(resumes),
            retry_after_s => Err(Rejected::TooSoon { retry_after_s }),
        }
    }

    /// A remote Resume stands for a badge: allowed by the installer, for a vehicle that is there,
    /// with a reader that works. Judged on `r`. Pure.
    fn remote_start_grants(&self, r: &Resolution) -> bool {
        r.closed.contains(Gate::Rfid)
            && !self.local_resume_held
            && self.rfid.remote_may_grant(self.now_ms)
            && self.vehicle_seen()
    }

    /// [`Charger::resume_check`] of a `Resume` command, which may bring its own permission. Pure.
    fn command_resume_check(&self, r: &Resolution) -> Result<bool, Rejected> {
        if self.remote_start_grants(r) {
            self.permitted_resume_check(r)
        } else {
            self.start_or_resume_check(r)
        }
    }

    /// A vehicle is there, by a fresh reading with the link up, and no unplug is pending. The
    /// presence alone survives a link cut: it could be of a car that left.
    fn vehicle_seen(&self) -> bool {
        let counters = self.energy.counters();
        counters.presence == Some(true)
            && counters.settled
            && self.vehicle_connected(self.now_ms) == Some(true)
    }

    // ---- manual start (change `m5-manual-start`, design D1 to D6) ---------------------

    /// The option is in use: with a badge required, the badge is the start (D3).
    fn armed(&self) -> bool {
        self.manual_start && self.rfid.is_free()
    }

    /// Whether or not a car is there: its relay then never closes at the plug-in (D1).
    fn needs_start(&self) -> bool {
        self.armed()
            && self.user.settings.mode == Mode::Normal
            && !self.user.is_started(self.now_ms)
    }

    /// No vehicle, and the last reading confirms it: under the boot lock an old absence tells
    /// nothing (D2).
    fn known_absent(&self) -> bool {
        let counters = self.energy.counters();
        counters.presence == Some(false) && counters.settled
    }

    fn set_manual_start(&mut self, on: bool) {
        if self.manual_start == on {
            return;
        }
        if !self.started {
            // As stored: no change of the option.
            self.manual_start = on;
            self.resolve_first();
            return;
        }
        // One left from before the option was off is no start of this car.
        self.end_start();
        self.manual_start = on;
        if self.armed() {
            // Not armed until now, and no badge required now: none was missing before either.
            self.count_as_started(true);
        }
    }

    /// The wait takes effect: a car that may be there goes on, unless a badge was missing (D6). The
    /// kept presence is enough to have seen it: a charge must go on through a link cut.
    fn count_as_started(&mut self, had_access: bool) {
        if had_access && !self.known_absent() {
            self.give_start(self.energy.counters().presence == Some(true));
        }
    }

    /// A Resume or a short press is the start of the car that waits, or that may be there (D2). Pure.
    fn may_give_start(&self, r: &Resolution) -> bool {
        r.closed.contains(Gate::ManualStart) && !self.local_resume_held && !self.known_absent()
    }

    /// [`Charger::resume_check`] of a Resume or a short press, which may be the start of the car. Pure.
    fn start_or_resume_check(&self, r: &Resolution) -> Result<bool, Rejected> {
        if self.may_give_start(r) {
            self.badge_check(r)
        } else {
            self.resume_check(r)
        }
    }

    /// The start of an accepted Resume or press. As for a badge start, a vehicle that did not wake is
    /// tried again; an automation that repeats Resume gives no second start.
    fn start_by_hand(&mut self) {
        self.wake.user_resume();
        self.give_start(self.vehicle_seen());
        self.user.start_waits_for_wake();
    }

    fn give_start(&mut self, car_seen: bool) {
        if self.user.give_start(self.now_ms, car_seen) {
            self.settings_changed();
        }
    }

    fn end_start(&mut self) {
        if self.user.end_start() {
            self.settings_changed();
        }
    }

    /// The start to store with the user settings, under the same [`ChargerState::settings_rev`]: true
    /// once it was given to a car that Nova saw. The gate tells whether a car waits.
    pub fn start_given(&self) -> bool {
        self.user.start_given()
    }

    /// A command about the stored settings was accepted since the boot, even one that asked for what
    /// they already were: an Off over the Off of an unreadable record must still be stored
    /// (`m6-github-update` 2.7). Never undone.
    pub fn settings_asked(&self) -> bool {
        self.user.asked
    }

    // ---- button (D6) ------------------------------------------------------------------

    /// `$GE` shows the button state: `Some(true)` enabled (presses act locally).
    fn button_enabled(&self) -> Option<bool> {
        let snap = self.link.snapshot();
        let family = snap.family();
        let flags = snap.settings.as_ref()?.value.flags;
        variant::feature_enabled(family, flags, Feature::ButtonEnable)
    }

    fn firmware_string(&self) -> Option<heapless::String<24>> {
        let snap = self.link.snapshot();
        Some(snap.version.as_ref()?.value.firmware.clone())
    }

    fn button_owned(&self) -> bool {
        self.button_enabled() == Some(false)
    }

    /// The controller has no front button: in this sync generation it refused `$FF B 0`, which it
    /// compiles together with the button code. Before generation 8 the refusal may only mean that
    /// the command does not exist yet (`m3-restart-without-button` D1 to D3).
    fn button_absent(&self) -> bool {
        let snap = self.link.snapshot();
        self.button_refused_gen != 0
            && self.button_refused_gen == snap.sync_generation
            && matches!(
                snap.variant(),
                Variant::Known {
                    generation: 8..,
                    ..
                }
            )
    }

    /// No press at the controller can act on it, unlike when nothing is known of the button.
    fn no_local_press(&self) -> bool {
        self.button_owned() || self.button_absent()
    }

    /// The controller answered `$FF B 0` and kept its button, in this sync generation or before.
    fn button_kept(&self) -> bool {
        self.button_failed_on.is_some() && self.button_failed_on == self.firmware_string()
    }

    /// A wake is taken for a press only on a button known to act on the controller: while nothing
    /// is known of it, a user pause stays (`m5-unseen-wake-keeps-pause` D2).
    fn press_can_wake(&self) -> bool {
        self.button_kept() && !self.no_local_press()
    }

    /// Once per sync generation: take the button over with a read-verified `$FF B 0`.
    fn check_button(&mut self) {
        let generation = self.link.snapshot().sync_generation;
        if self.link.health() != Health::Up || generation == self.button_checked_gen {
            return;
        }
        self.button_checked_gen = generation;
        let owned = match self.button_enabled() {
            Some(false) => true,
            Some(true) if self.button_kept() => false,
            Some(true) => {
                match self
                    .link
                    .request_feature(self.now_ms, Feature::ButtonEnable, false)
                {
                    Ok(id) => {
                        self.button_request = Some(id);
                        return;
                    }
                    Err(_) => false,
                }
            }
            None => false,
        };
        self.button_ownership(owned);
    }

    /// Warn when presses start to act on the controller (or may), once until they no longer do.
    fn button_ownership(&mut self, no_local_press: bool) {
        if no_local_press {
            self.button_warned = false;
        } else if !self.button_warned {
            self.button_warned = true;
            self.emit(EventKind::Warning(Warning::ButtonNotOwned));
        }
    }

    /// The state for the run control, by [`run_state_of`].
    fn run_state(&self) -> Option<u8> {
        let snap = self.link.snapshot();
        snap.state.map(|o| run_state_of(snap, o.value))
    }

    fn on_button(&mut self, long_press: bool) -> ButtonAction {
        if long_press {
            return ButtonAction::Reported;
        }
        if self.user.settings.mode == Mode::Off {
            return ButtonAction::IgnoredModeOff;
        }
        let state = self.run_state();
        let held_boot = state == Some(STATE_BOOT) && self.start == Start::Hold;
        match state {
            Some(0x02 | 0x03) => {
                self.pause_by_user();
                ButtonAction::Paused
            }
            // Sleeping covers a Nova pause in its dwell or behind a closed gate.
            Some(STATE_SLEEPING) => self.button_resume(),
            Some(STATE_BOOT) if held_boot => self.button_resume(),
            // Unplugged, a fault, 0x00 about to be released, or no fresh state.
            _ => ButtonAction::Reported,
        }
    }

    /// A pause by command or by the button; it ends a Boost.
    fn pause_by_user(&mut self) {
        self.short.end();
        self.boost = None;
        self.run.pause();
    }

    /// An accepted resume decision.
    fn decide_resume(&mut self) {
        self.run.resume();
        self.resume_waits = false;
    }

    /// An accepted resume, or the end of mode Off, comes with no limit left if it was reached (change
    /// `m2-session-limits`, design D3). The resolution in force then no longer holds its gate.
    fn end_reached_limit(&mut self) {
        if self.user.end_reached_limit() {
            self.wake.user_resume();
            self.settings_changed();
            self.resolution = self.resolve_now();
        }
    }

    /// The charge waits for the sun or the schedule because an earlier press ended a user pause:
    /// the next press takes that back (`m2-solar-divert` D6b).
    fn press_stays_paused(&self) -> bool {
        self.resume_waits
            && !self.run.user_pause()
            && self.button_resume_undo == Some(UserIntent::Pause)
    }

    fn button_resume(&mut self) -> ButtonAction {
        if self.local_resume_held {
            return ButtonAction::ResumeHeld;
        }
        if self.press_stays_paused() {
            self.pause_by_user();
            return ButtonAction::Paused;
        }
        let starts = self.may_give_start(&self.resolution);
        match self.start_or_resume_check(&self.resolution) {
            Ok(something) => {
                if starts {
                    self.start_by_hand();
                }
                if something {
                    // A second press before the frame is taken keeps the first one's undo:
                    // it is what the hold must restore.
                    self.button_resume_undo = self.button_resume_undo.or(self.run.before_resume());
                    self.end_reached_limit();
                    self.wake.user_resume();
                    self.decide_resume();
                }
                ButtonAction::Resumed
            }
            Err(Rejected::GateClosed(gates)) => ButtonAction::ResumeRefused(gates),
            Err(Rejected::TooSoon { .. }) => ButtonAction::ResumeRefusedTooSoon,
            Err(_) => ButtonAction::Reported,
        }
    }

    /// The press's effect is over, so the hold has nothing to take back: a new user pause
    /// or a sleep that Nova cannot explain replaced it, or the controller was seen active (the
    /// resume is consumed, charge-control D5; a press resumes only from 0xFE or 0x00).
    /// The other ends are events: the wake frame taken, `Resume`, Off → Normal. A cancelled
    /// decision (closing gate, controller reboot) does not end it: the user pause it replaced
    /// stays gone, so the charge would start by itself (safety re-pass of 3.2).
    fn button_resume_spent(&self) -> bool {
        self.run.user_pause()
            || self
                .obs
                .last_state
                .is_some_and(|o| run_state::is_active(o.value))
    }

    /// `Resume` (D8, D11) against `r`: refused in Off, on a disabled controller, with a
    /// closed gate or inside the minimum off time; `Ok(false)`: an accepted no-op, nothing
    /// to resume. Pure.
    ///
    /// A reached session limit is a pause that the resume ends: its gate does not count, and the
    /// answer is the one that would be given without the limit (`m2-session-limits` D3). The caller
    /// drops the limit when it accepts.
    fn resume_check(&self, r: &Resolution) -> Result<bool, Rejected> {
        if self.user.settings.mode == Mode::Off {
            return Err(Rejected::ModeOff);
        }
        let state = self.run_state();
        if state == Some(STATE_DISABLED) {
            return Err(Rejected::ControllerDisabled);
        }
        let closed = self.gates_beyond_waits(r);
        if !closed.is_empty() {
            return Err(Rejected::GateClosed(closed));
        }
        let paused_state = matches!(state, Some(STATE_SLEEPING | STATE_BOOT));
        let run = &self.run;
        // Reached with its `$FS` sent and not read yet: the minimum off time counts all the same.
        let limit_reached = self.user.session_limit_reached();
        if !(run.user_pause() || run.nova_paused || paused_state || limit_reached) {
            return Ok(false);
        }
        let retry_after_s = run.too_soon_s(self.now_ms);
        if retry_after_s > 0 {
            return Err(Rejected::TooSoon { retry_after_s });
        }
        Ok(true)
    }

    /// `Boost` (`m2-schedule-boost` D7): a resume judged as if the Boost already ran, so on a
    /// resolution without the solar cap and the schedule gate that it passes over. The minimum off
    /// time defers it. `Ok(false)`: nothing to resume, the Boost runs all the same. Pure.
    fn boost_check(&self, duration_s: Option<u32>) -> Result<bool, Rejected> {
        Boost::check(duration_s)?;
        if self.user.settings.mode == Mode::Normal {
            return Err(Rejected::BoostNotNeeded);
        }
        match self.resume_check(&self.resolve_as(Decision::Full)) {
            Err(Rejected::TooSoon { .. }) => Ok(true),
            answer => answer,
        }
    }

    /// Off → Normal is a resume decision (D5, D6): every gate but Off open and the
    /// controller not disabled, the conditions of `Resume` apart from the minimum off time,
    /// which defers it instead. Read with the new mode already set, whose wait for a start is in no
    /// resolution yet.
    fn off_to_normal_resumes(&self) -> bool {
        let state = self.run_state();
        self.other_gates_closed().is_empty() && state != Some(STATE_DISABLED) && !self.needs_start()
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

    fn dwell_end_ms(&self) -> Option<u64> {
        self.gates_open_since_ms
            .map(|t| after(t, self.cfg.resume_dwell_ms))
    }

    fn dwell_passed(&self, now_ms: u64) -> bool {
        self.dwell_end_ms().is_some_and(|end| now_ms >= end)
    }

    /// When Nova will end the pause it holds, if it will without a new command: the later
    /// of the minimum off time and, for its own pause, the dwell (D5, D11). This also
    /// covers a controller held in 0x00 only by the minimum off time, e.g. at power-on.
    fn resume_at_ms(&self, now_ms: u64) -> Option<u64> {
        let r = &self.run;
        let open = self.user.settings.mode.allows_charging() && self.resolution.closed.is_empty();
        if !open || r.user_pause() {
            return None;
        }
        let state = self.run_state();
        let held_boot = state == Some(STATE_BOOT) && self.start == Start::Hold;
        let mut due = if r.user_resume() || r.nova_paused || held_boot {
            r.min_off_end_ms()
        } else {
            return None;
        };
        if r.nova_paused && !r.user_resume() {
            due = due.max(self.dwell_end_ms()?);
        }
        (due > now_ms).then_some(due)
    }

    /// Why the controller is held (state 0xFE, or 0x00 under `Hold`/pause), D9:
    /// - mode Off, a user pause, a closed gate: as named;
    /// - Nova's pause waiting for the dwell or the minimum off time: whichever ends later;
    /// - otherwise a resume is under way (`$FE` not answered yet, or its outcome not read).
    fn pause_cause(&self, now_ms: u64) -> PauseCause {
        let r = &self.run;
        if self.user.settings.mode == Mode::Off {
            PauseCause::ModeOff
        } else if r.user_pause() {
            PauseCause::UserPause
        } else if !self.other_gates_closed().is_empty() {
            PauseCause::Gate
        } else {
            let min_off_end = r.min_off_end_ms();
            let dwell_running = self
                .dwell_end_ms()
                .is_some_and(|end| now_ms < end && end >= min_off_end);
            if r.nova_paused && !r.user_resume() && dwell_running {
                PauseCause::Gate
            } else if now_ms < min_off_end {
                PauseCause::MinOffTime
            } else {
                PauseCause::Resuming
            }
        }
    }

    fn link_status(&self) -> LinkStatus {
        match self.link.health() {
            Health::Syncing => LinkStatus::Syncing,
            Health::Up => LinkStatus::Up,
            Health::Down => LinkStatus::Down,
            Health::Unsupported => LinkStatus::Unsupported,
        }
    }

    /// The status to publish: [`Self::run_status`], except that a pause which only waits to wake
    /// the controller, with the vehicle gone, is a free charger (change `m5-plug-visible`, D1).
    /// Under its boot lock the controller does not read its pilot: a car may be there.
    fn status(&self, now_ms: u64) -> ChargeStatus {
        match self.run_status(now_ms) {
            ChargeStatus::Paused {
                cause: PauseCause::Gate | PauseCause::MinOffTime | PauseCause::Resuming,
            } if self.resolution.closed.is_empty()
                && boot_lock_released(self.link.snapshot())
                && self.vehicle_connected(now_ms) == Some(false) =>
            {
                ChargeStatus::Disconnected
            }
            status => status,
        }
    }

    /// D5/D9 status mapping. Unknown before the first resync, while the link is down and
    /// on a state reading older than its maximum age.
    fn run_status(&self, now_ms: u64) -> ChargeStatus {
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
        match run_state_of(snap, o.value) {
            STATE_BOOT if held => ChargeStatus::Paused {
                cause: self.pause_cause(now_ms),
            },
            0x01 => ChargeStatus::Disconnected,
            0x02 => ChargeStatus::Connected,
            0x03 => ChargeStatus::Charging,
            s if is_fault_state(s) => ChargeStatus::Fault { state: s },
            STATE_SLEEPING => ChargeStatus::Paused {
                cause: self.pause_cause(now_ms),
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
        let permitted_ma = self.permitted_ma();
        if self.emitted.limit != Some((permitted_ma, r.binding)) {
            self.emitted.limit = Some((permitted_ma, r.binding));
            self.emit(EventKind::Limit {
                permitted_ma,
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

/// The resolution before any input: no reading, no sun proven, no schedule.
// Always inline, for the boot stack of the firmware: `control::build` is 2,288 B with it, 4,416 B without.
#[inline(always)]
fn first_resolution(
    cfg: &ChargerConfig,
    ages: MaxAges,
    link: &Link,
    user: &UserState,
    rfid: &Access,
    needs_start: bool,
) -> Resolution {
    let mut inputs = resolver_inputs(
        link.snapshot(),
        link.health(),
        ages,
        0,
        cfg.installer_max_ma,
        user.limit(),
        user.settings.mode == Mode::Off,
    );
    inputs.session_limit_reached = user.session_limit_reached();
    inputs.waits_for_schedule = user.settings.mode == Mode::Scheduled;
    inputs.needs_badge = rfid.needs_badge(0);
    inputs.needs_start = needs_start;
    if user.settings.mode == Mode::Solar {
        inputs.solar = CapState::Fresh { value_ma: 0 };
    }
    resolve(&inputs)
}

/// The reading tells the outcome of a `$FE` or `$SB` sent before it. Not 0x00, which a wake passes
/// through; nor a reading taken while the `$FE` waits for its reply, nor a sleep after one that got
/// none: they may predate the wake, or the `$FE` was lost and is sent again.
fn shows_start_outcome(state: u8, rc: Option<RunCommand>) -> bool {
    let enable = rc.filter(|c| c.op == RunOp::Enable).map(|c| c.outcome);
    state != STATE_BOOT
        && enable != Some(RunOutcome::Pending)
        && !(state == STATE_SLEEPING && enable == Some(RunOutcome::Unconfirmed))
}

/// `state` for the run control: the 0xFF of Nova's own switch-off counts as asleep
/// (`m3-disable-while-paused` D6). Presence, the confirmation of a pause and the hand-over take the
/// reading as it is.
fn run_state_of(snapshot: &Snapshot, state: u8) -> u8 {
    if state == STATE_DISABLED && snapshot.own_disabled {
        STATE_SLEEPING
    } else {
        state
    }
}

/// `$FS`, whatever its sequence id (`$FS :SS^XK\r`).
fn is_sleep_frame(frame: &Frame) -> bool {
    matches!(frame.as_bytes(), [b'$', b'F', b'S', b' ' | b'^', ..])
}

/// The boot lock stays while Nova does not know the state or the limits of what it would release,
/// and during an update, after which Nova restarts and could not pause again meanwhile.
fn keeps_the_lock(closed: Gates) -> bool {
    [
        Gate::ControllerFault,
        Gate::HeartbeatUnavailable,
        Gate::UnsupportedController,
        Gate::InstallerConfigInvalid,
        Gate::FirmwareUpdate,
    ]
    .iter()
    .any(|gate| closed.contains(*gate))
}

/// `$FE`, whatever its sequence id.
fn is_enable_frame(frame: &Frame) -> bool {
    matches!(frame.as_bytes(), [b'$', b'F', b'E', b' ' | b'^', ..])
}

/// `$FE` or `$SB`: either may close the relay before Nova reads the new state.
fn is_wake_frame(frame: &Frame) -> bool {
    matches!(
        frame.as_bytes(),
        [b'$', b'F', b'E', b' ' | b'^', ..] | [b'$', b'S', b'B', b' ' | b'^', ..]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The link refuses every target while the controller is unsupported, so no wire sequence
    /// shows that gate alone.
    #[test]
    fn only_the_ordinary_gates_release_the_boot_lock() {
        for gate in Gate::ALL {
            let mut closed = Gates::NONE;
            closed.insert(gate);
            let releases = matches!(
                gate,
                Gate::ModeOff
                    | Gate::BelowMinimum
                    | Gate::SessionLimit
                    | Gate::Schedule
                    | Gate::Rfid
                    | Gate::ManualStart
            );
            assert_eq!(keeps_the_lock(closed), !releases, "{gate:?}");
        }
    }

    /// A state reading always comes with its vflags, so no wire sequence reaches `None`.
    #[test]
    fn unknown_vflags_do_not_show_a_released_boot_lock() {
        let released = |vflags: Option<u16>| {
            boot_lock_released(&Snapshot {
                vflags: vflags.map(|value| Observed {
                    value,
                    observed_at_ms: 0,
                }),
                ..Snapshot::default()
            })
        };
        const VFLAG_EV_CONNECTED: u16 = 0x0100;
        assert!(!released(None));
        assert!(!released(Some(VFLAG_BOOT_LOCK | VFLAG_EV_CONNECTED)));
        assert!(released(Some(VFLAG_EV_CONNECTED)));
    }
}
