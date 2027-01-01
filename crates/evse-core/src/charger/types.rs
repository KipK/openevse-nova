//! Boundary types of the charger (change `m1-charge-control`, design D8–D10): plain,
//! `Copy`, fixed-size data with integer units. No allocator, no serialisation yet; the API
//! and config changes add their formats without changing these types.
use rapi::link::{LinkConfig, SafetyCheck};

use super::energy::EnergyCounters;

use crate::constraints::{CapSource, CapStatus, ControllerTarget, Gates, CAP_COUNT, MIN_CHARGE_MA};
use crate::grid::EffectiveVoltage;
use crate::measurement::RangeUnit;
use crate::shedding::shedder::SheddingStatus;

/// Lowest user limit: the J1772 minimum.
pub const MIN_LIMIT_MA: u32 = MIN_CHARGE_MA;
/// Duration range of a temporary limit (design D7).
pub const TEMPORARY_MIN_S: u32 = 60;
pub const TEMPORARY_MAX_S: u32 = 86_400;
/// Ranges of a session limit (change `m2-session-limits`): charging time, energy.
pub const SESSION_LIMIT_MIN_S: u32 = 300;
pub const SESSION_LIMIT_MAX_S: u32 = 86_400;
pub const SESSION_LIMIT_MIN_WH: u32 = 1_000;
pub const SESSION_LIMIT_MAX_WH: u32 = 200_000;
/// Ranges of a session limit by the car's values (change `m3-vehicle-data`): state of charge in %,
/// range in km or miles.
pub const SESSION_LIMIT_MIN_SOC_PCT: u32 = 1;
pub const SESSION_LIMIT_MAX_SOC_PCT: u32 = 100;
pub const SESSION_LIMIT_MIN_RANGE: u32 = 10;
pub const SESSION_LIMIT_MAX_RANGE: u32 = 1_000;
/// Longest time without a message for which a value of the car is available (change
/// `m3-vehicle-data`, design D2): a car that sleeps may say nothing for a night.
pub const VEHICLE_MAX_AGE_S: u32 = 86_400;
/// Duration range of a Boost with a time (change `m2-schedule-boost`, design D7).
pub const BOOST_MIN_S: u32 = 900;
pub const BOOST_MAX_S: u32 = 86_400;
/// Default dwell before an automatic resume (design D5; tuning is an open question).
pub const DEFAULT_RESUME_DWELL_MS: u32 = 30_000;
/// Capacity of the event queue (design D10).
pub const EVENT_QUEUE_CAP: usize = 32;
/// Minimum time between the relay opening and any resume (design D11): no `$FE`, and no
/// `$SB` while a pause is held, within this window. A constant, not configurable in M1.
pub const MIN_OFF_MS: u64 = 30_000;
/// Longest time a firmware update hold closes its gate, from the moment the charger first
/// saw its upload number (change `m2-ota-not-while-charging`, design D4, I4): a hold whose
/// drop never happens (a bug, a wedged task) stops pausing the charger after it.
pub const HOLD_MAX_MS: u64 = 400_000;
/// Longest time from the charger's creation to its first state observation for an update
/// hand-over hint to count (change `m2-ota-not-while-charging`, design D5, I7).
pub const HANDOVER_MAX_MS: u64 = 15_000;
/// Earliest plausible wall clock, 2026-01-01T00:00:00Z (design D7).
pub const PLAUSIBLE_UNIX_S: u64 = 1_767_225_600;

/// Installer configuration read by the core; owned and persisted by the config change.
/// The installer maximum changes in place with
/// [`Charger::set_installer`](super::Charger::set_installer) (design D12); other
/// fields apply at a Nova restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargerConfig {
    pub installer_max_ma: u32,
    /// Phases of the charger, 1 or 3 (`m2-phases-energy-meter` D9): scales power and energy, and
    /// load shedding counts with them (`m2-load-shedding` D4).
    pub installer_phases: u8,
    pub link: LinkConfig,
    /// Every gate must have stayed open this long before Nova resumes a pause it made
    /// itself. Pauses never wait.
    pub resume_dwell_ms: u32,
    /// Spreads the random start of the schedule between chargers (`m3-schedule-random-start` D2).
    pub schedule_seed: u32,
}

impl ChargerConfig {
    /// Default link tuning and dwell.
    pub fn new(installer_max_ma: u32) -> ChargerConfig {
        ChargerConfig {
            installer_max_ma,
            installer_phases: 1,
            link: LinkConfig::default(),
            resume_dwell_ms: DEFAULT_RESUME_DWELL_MS,
            schedule_seed: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Persistent "do not charge": the target is a pause.
    Off,
    /// Charges with spare solar power, under the solar cap.
    Solar,
    /// Charges in the slots of the schedule, and with the sun outside them if the schedule says so
    /// (change `m2-schedule-boost`).
    Scheduled,
}

impl Mode {
    /// Whether this mode lets the charger charge, gates and caps permitting.
    pub const fn allows_charging(self) -> bool {
        !matches!(self, Mode::Off)
    }
}

/// A temporary user limit as persisted: wall-clock bounds (design D7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporarySetting {
    pub limit_ma: u32,
    /// Wall-clock time the limit was set; a clock earlier than this is not plausible.
    pub set_at_unix_s: u64,
    pub until_unix_s: u64,
}

/// User settings, persisted by the config change whenever
/// [`ChargerState::settings_rev`] changes. A user pause is not part of them; the session limit is
/// published apart, under the same revision ([`SessionLimitView`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserSettings {
    pub mode: Mode,
    pub permanent_ma: u32,
    pub temporary: Option<TemporarySetting>,
}

impl UserSettings {
    /// Normal, the installer maximum, no temporary limit.
    pub fn defaults(cfg: &ChargerConfig) -> UserSettings {
        UserSettings {
            mode: Mode::Normal,
            permanent_ma: cfg.installer_max_ma,
            temporary: None,
        }
    }
}

/// What a session limit counts, and how much of it; or the value of the car that reaches it (change
/// `m3-vehicle-data`, design D4), which counts nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LimitValue {
    /// Charging time.
    DurationS(u32),
    EnergyWh(u32),
    /// State of charge.
    SocPct(u32),
    /// The range keeps the unit it was set in.
    RangeKm(u32),
    RangeMi(u32),
}

/// The session limit as persisted (change `m2-session-limits`, design D2, D6). Not in
/// [`UserSettings`], which every settings event carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionLimit {
    pub value: LimitValue,
    /// The session when the limit was set, in the unit of `value`: 0 with no vehicle. For a limit
    /// by a value of the car: 1 if it was set with a vehicle connected, 0 if it waits for one.
    pub from: u32,
    /// The whole value was counted, or the car got there: stays so until the limit ends.
    pub reached: bool,
}

/// The session limit in force, a view of its own beside [`ChargerState`]
/// ([`Charger::session_limit`](super::Charger::session_limit)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionLimitView {
    pub limit: SessionLimit,
    /// Counted so far, in the unit of the limit and never above its value; 0 for a limit by a value
    /// of the car.
    pub used: u32,
}

/// A value of the car that is available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VehicleValue {
    /// Whole units, rounded down.
    pub value: u32,
    /// `None` for a retained message: its true age is unknown.
    pub received_at_ms: Option<u64>,
}

impl VehicleValue {
    /// Seconds since its reception; `None` when unknown.
    pub fn age_s(&self, now_ms: u64) -> Option<u32> {
        let age_s = now_ms.saturating_sub(self.received_at_ms?) / 1000;
        // Longer only in a snapshot read late: the value was available when it was taken.
        Some(u32::try_from(age_s).map_or(VEHICLE_MAX_AGE_S, |s| s.min(VEHICLE_MAX_AGE_S)))
    }
}

/// The values of the car (change `m3-vehicle-data`, design D2), a view of its own beside
/// [`ChargerState`] ([`Charger::vehicle_status`](super::Charger::vehicle_status)). `None`: not
/// available, or its topic not set, which only the hand-off knows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VehicleStatus {
    /// The unit of `range`.
    pub range_unit: RangeUnit,
    pub soc_pct: Option<VehicleValue>,
    pub range: Option<VehicleValue>,
    /// When the car expects its charge to end, on the charger's clock.
    pub charge_ends_at_ms: Option<u64>,
    /// The car's own charge limit, only shown.
    pub charge_limit_pct: Option<VehicleValue>,
}

impl VehicleStatus {
    /// Remaining charge time, `None` once it runs out.
    pub fn charge_time_left_s(&self, now_ms: u64) -> Option<u32> {
        let left_s = self.charge_ends_at_ms?.saturating_sub(now_ms) / 1000;
        u32::try_from(left_s).ok().filter(|s| *s > 0)
    }
}

/// The schedule now (change `m2-schedule-boost`), a view of its own beside [`ChargerState`]
/// ([`Charger::schedule_status`](super::Charger::schedule_status)). All but `goal_reached` are
/// `None` while the schedule is off or the time is unknown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScheduleStatus {
    /// Whatever the goal. `false` during the random delay of a start.
    pub in_slot: Option<bool>,
    pub goal_reached: bool,
    /// Local minutes from Monday 00:00 of this week.
    pub now_minute: Option<u16>,
    /// When `in_slot` changes next, on the same scale: past the week for a later one. `None` too if
    /// it never does.
    pub next_minute: Option<u32>,
}

/// A Boost that runs (change `m2-schedule-boost`, design D7), a view of its own beside
/// [`ChargerState`] ([`Charger::boost`](super::Charger::boost)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoostView {
    /// Its end on the charger's clock; `None`: when the vehicle is unplugged.
    pub until_ms: Option<u64>,
}

/// What the previous run left for this start (changes `m2-ota-not-while-charging` D5 and
/// `m2-pause-across-restart` D2), or what the reset cause says of it (`m5-manual-start` D11), given
/// with the charger's creation time ([`Charger::set_start_hint`](super::Charger::set_start_hint)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartHint {
    /// A valid hand-over note: right before the restart, planned or not, the controller slept
    /// by Nova's own gate pause ([`Charger::own_pause_to_hand_over`](super::Charger::own_pause_to_hand_over)).
    OwnPause,
    /// Nova lost its supply, and maybe the controller did not (reset cause power-on or brown-out).
    /// It says something of a charge that was started by hand only.
    SupplyDip,
}

/// The firmware update hold in force (change `m2-ota-not-while-charging`, design D2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateHold {
    /// The upload number core 0 gave.
    pub upload: u32,
    /// When the charger first saw that number (its clock).
    pub since_ms: u64,
}

/// A user command (design D8). Transports must not retain or replay them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    SetMode(Mode),
    SetPermanentLimit {
        limit_ma: u32,
    },
    SetTemporaryLimit {
        limit_ma: u32,
        duration_s: u32,
    },
    ClearTemporaryLimit,
    /// Replaces the session limit in force, reached or not, and counts from now. One by a value of
    /// the car needs that value; asked again once reached, it changes nothing (change
    /// `m3-vehicle-data`, design D4).
    SetSessionLimit(LimitValue),
    ClearSessionLimit,
    /// Transient: pause until a resume, never persisted.
    Pause,
    /// Transient: end a user pause, or a sleep that Nova cannot explain.
    Resume,
    /// Transient: a resume, then the charge of mode Normal in mode Solar or Scheduled, for this long;
    /// `None`: until the vehicle is unplugged. Replaces the Boost that runs.
    Boost {
        duration_s: Option<u32>,
    },
    /// Gives the charge back to the mode; accepted without a Boost too.
    StopBoost,
}

impl Command {
    /// Whether it sets what is stored with the user settings, and not for the moment only.
    pub(crate) const fn is_stored(self) -> bool {
        match self {
            Command::SetMode(_)
            | Command::SetPermanentLimit { .. }
            | Command::SetTemporaryLimit { .. }
            | Command::ClearTemporaryLimit
            | Command::SetSessionLimit(_)
            | Command::ClearSessionLimit => true,
            Command::Pause | Command::Resume | Command::Boost { .. } | Command::StopBoost => false,
        }
    }
}

/// The intent is recorded and applied to the target; the controller state confirms it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub settings_rev: u32,
}

/// Why a command changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    LimitOutOfRange {
        min_ma: u32,
        max_ma: u32,
    },
    DurationOutOfRange {
        min_s: u32,
        max_s: u32,
    },
    EnergyOutOfRange {
        min_wh: u32,
        max_wh: u32,
    },
    SocOutOfRange {
        min_pct: u32,
        max_pct: u32,
    },
    RangeOutOfRange {
        unit: RangeUnit,
        min: u32,
        max: u32,
    },
    /// The value of the car that a session limit needs is not available in its unit.
    VehicleValueUnavailable,
    /// A temporary limit needs the wall clock (owner decision Q2).
    ClockNotSet,
    ModeOff,
    /// Mode Solar while the solar option is off.
    SolarOff,
    /// Mode Scheduled while the schedule is off.
    ScheduleOff,
    /// A Boost in mode Normal, which waits for nothing.
    BoostNotNeeded,
    /// The listed gates are closed.
    GateClosed(Gates),
    ControllerDisabled,
    /// A resume inside the minimum off time (design D11): retry after this many seconds.
    TooSoon {
        retry_after_s: u32,
    },
}

/// Link health as reported to users.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStatus {
    Syncing,
    Up,
    Down,
    Unsupported,
}

/// Why Nova holds the controller paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseCause {
    ModeOff,
    /// Held until a resume: asked by the user, or a sleep of the controller that Nova cannot
    /// explain (change `m4-unlock-every-pause` D1).
    UserPause,
    /// A closed gate, or the dwell after it reopened (`resume_at_ms` while it runs).
    Gate,
    /// The minimum off time (design D11) after Nova's last pause, or after Nova's start:
    /// `resume_at_ms` is its end. At power-on with the boot lock this holds the
    /// controller in 0x00 for up to 60000 ms.
    MinOffTime,
    /// Nova decided to resume: until the controller answers `$FE`, and then until the next reading
    /// shows whether it woke.
    Resuming,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeStatus {
    /// Before the first resync, link down, or state reading too old.
    Unknown,
    Disconnected,
    Connected,
    Charging,
    Paused {
        cause: PauseCause,
    },
    /// State 0xFF (`$FD` by someone else).
    Disabled,
    Fault {
        state: u8,
    },
}

/// A measured value with its observation time; `stale` is computed at the time the state
/// is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value<T> {
    pub value: T,
    pub observed_at_ms: u64,
    pub stale: bool,
}

/// Canonical charger state (design D9), read by the API and the config layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargerState {
    /// Sequence number of the last event emitted.
    pub seq: u32,
    pub link: LinkStatus,
    pub status: ChargeStatus,
    /// What Nova does for a vehicle that does not start (`m3-disable-while-paused` D8). `None` when a
    /// gate, a pause or the option itself holds it.
    pub vehicle_wake: Option<super::VehicleWake>,
    pub settings: UserSettings,
    pub settings_rev: u32,
    /// Load shedding, beside its cap in `caps` (`m2-load-shedding` D10).
    pub shedding: SheddingStatus,
    /// The user limit entering the resolver now: the temporary limit while it runs, the
    /// lower of both while a restored one waits for a plausible clock (design D7).
    pub user_limit_ma: u32,
    /// The lowest of `caps`, and no more than 8 A during a short charge at plug-in.
    pub permitted_ma: u32,
    pub binding: CapSource,
    /// Every cap of the resolution, in [`CapSource::ALL`] order (`m1-web-ui` A4).
    pub caps: [CapStatus; CAP_COUNT],
    pub closed: Gates,
    pub requested: ControllerTarget,
    pub controller_capacity_ma: Option<Value<u32>>,
    /// The controller's stored maximum from `$GC` (`controller_max_a`), `None` until read. Shown
    /// next to the installer maximum in the foreign-image confirmation (`m1-ota` D2).
    pub controller_max_ma: Option<Value<u32>>,
    /// The least that the cable plugged in carries, in A, when the controller read it and it limits
    /// nothing; its rating is then unknown. A display, never a cap.
    pub cable_at_least_a: Option<u8>,
    /// The current applied, in A, while the controller lowers it because it is hot (warning
    /// `temperature_limited`; change `m3-controller-health`). A display, never a cap: it is not
    /// Nova's decision, so `caps` does not have it.
    pub temperature_limited_a: Option<u8>,
    pub measured_current_ma: Option<Value<i32>>,
    /// The grid voltage the meter and the controller use, and where it comes from
    /// (`m2-grid-voltage` D4). Always present: the nominal voltage exists from boot.
    pub voltage: EffectiveVoltage,
    /// The link's loop breaker tripped: no voltage re-send until Nova restarts (warning
    /// `voltage_check_disabled`, `m2-grid-voltage` D3).
    pub voltage_check_disabled: bool,
    /// Charging power in W: effective voltage × current × phases. The age and staleness of the
    /// current reading; `None` when it is absent, negative or above 80000 mA.
    pub power_w: Option<Value<i32>>,
    /// Counters and debounced presence for core 0's meter (`m2-phases-energy-meter` D1). Its
    /// counted plug-ins also give the short charge its one opportunity per vehicle.
    pub energy: EnergyCounters,
    pub temperature_dc: Option<Value<i16>>,
    /// A vehicle is plugged in (`m1-web-ui` A3, F14): state B or C, or the EV-connected flag in
    /// state A or sleeping, on fresh state and vflags readings with the link up. `None` when
    /// unknown, never a guess.
    pub vehicle_connected: Option<bool>,
    /// The last time (inclusive, the charger's clock) at which `vehicle_connected` is still
    /// backed by fresh state and vflags readings: the older of the two, plus the state maximum
    /// age. `Some` exactly when `vehicle_connected` is. A snapshot is served up to its own age
    /// later, so a reader re-checks it at serve time (`m1-web-ui` F45).
    pub vehicle_fresh_until_ms: Option<u64>,
    /// When a pending resume is due (dwell end or end of the minimum off time).
    pub resume_at_ms: Option<u64>,
    /// `$GE` shows the controller button disabled (`$FF B 0`): presses arrive as `$AN`. False for
    /// a controller without a button too.
    pub button_owned: bool,
    pub events_dropped: u32,
    /// When the latest state reading was received, if it shows the controller asleep (0xFE)
    /// and came, in wire order, after the controller accepted Nova's latest run command of
    /// this controller boot, a `$FS`. `None` otherwise: no such `$FS`, a `$FS` or `$FE` sent
    /// and not answered yet, or a reading from before the answer (it may predate the `$FS`,
    /// or a `$FE` the controller is still processing). The factory reset erases only on this
    /// proof (`m1-api-v1` D3).
    pub pause_confirmed_at_ms: Option<u64>,
    /// The firmware update hold, while it closes the gate "firmware update" (within
    /// [`HOLD_MAX_MS`] of `since_ms`); `None` otherwise, an expired hold included.
    pub update_hold: Option<UpdateHold>,
}

/// One event; `seq` is one greater than the previous event's (design D10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub seq: u32,
    pub at_ms: u64,
    pub kind: EventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Status(ChargeStatus),
    Limit {
        permitted_ma: u32,
        binding: CapSource,
    },
    Gates(Gates),
    Settings(UserSettings),
    Link(LinkStatus),
    ControllerRebooted {
        lost_notice: bool,
    },
    HeartbeatMissed {
        while_away: bool,
    },
    ControllerFault(ControllerFault),
    Button {
        long_press: bool,
        action: ButtonAction,
    },
    Warning(Warning),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControllerFault {
    /// `$AB` with a POST-failure postcode.
    PostFailed { postcode: u8 },
    /// A fault state (0x04..=0x11) was entered.
    State { state: u8 },
}

/// What a front-button press did (design D6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonAction {
    Paused,
    Resumed,
    /// A resume refused because these gates are closed.
    ResumeRefused(Gates),
    /// A resume refused inside the minimum off time (design D11).
    ResumeRefusedTooSoon,
    /// A resume refused because the local button is held back (a factory reset is
    /// running); a pause press still pauses.
    ResumeHeld,
    /// A resume decided by an earlier press and taken back before its `$FE` was sent,
    /// because the local button was then held back.
    ResumeCancelled,
    /// Mode Off is authoritative: the press does nothing.
    IgnoredModeOff,
    /// Reported only (unplugged, fault, long press).
    Reported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    SafetyCheckDisabled(SafetyCheck),
    UntestedController,
    TargetStale,
    BootLockRefused,
    /// A restored setting was out of range and was clamped.
    SettingsClamped,
    /// `$FF B 0` failed, or an old controller refused it: local presses act on the controller.
    ButtonNotOwned,
}
