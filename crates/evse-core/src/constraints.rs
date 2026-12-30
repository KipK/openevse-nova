//! Constraint resolver (spec `charge-constraints`, design D12).
//!
//! Current caps are min-combined, permission gates are AND-ed, and every measured input carries
//! its own observation time and maximum age. [`resolve`] is a pure function of [`Inputs`]: time
//! is injected as `now_ms` (monotonic), nothing is cached between calls.
//!
//! Adding a source (shedding, solar ceiling, OCPP profile) = one [`CapSource`] or [`Gate`]
//! variant, one [`Inputs`] field and one entry in the caps array of [`resolve`]. The exhaustive
//! matches flag every other place to update.

/// J1772 minimum pilot current. Below it the controller target is [`ControllerTarget::Pause`].
pub const MIN_CHARGE_MA: u32 = 6000;

/// Safe value of a stale controller maximum or cable cap.
pub const SAFE_CAP_MA: u32 = 6000;

/// Cap applied while the RAPI link is down: the controller's heartbeat fallback current.
pub const COMMS_LOSS_CAP_MA: u32 = 6000;

/// Number of cap sources, i.e. the length of [`Resolution::caps`].
pub const CAP_COUNT: usize = 7;

/// A measured value with its observation time and the maximum age it may be used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading<T> {
    pub value: T,
    /// Monotonic time of the observation, same clock as [`Inputs::now_ms`].
    pub observed_at_ms: u64,
    pub max_age_ms: u32,
}

impl<T> Reading<T> {
    /// Fresh means observed at or before `now_ms` and at most `max_age_ms` ago. An observation
    /// time in the future is a clock fault and counts as stale.
    pub fn is_fresh(&self, now_ms: u64) -> bool {
        match now_ms.checked_sub(self.observed_at_ms) {
            Some(age_ms) => age_ms <= u64::from(self.max_age_ms),
            None => false,
        }
    }
}

/// A temporary user limit, in force while `now_ms < until_ms` (monotonic, design D13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TemporaryLimit {
    pub limit_ma: u32,
    pub until_ms: u64,
}

/// The user's current limit: the temporary one while it runs, the permanent one otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserLimit {
    pub permanent_ma: u32,
    pub temporary: Option<TemporaryLimit>,
}

impl UserLimit {
    pub fn effective_ma(&self, now_ms: u64) -> u32 {
        match self.temporary {
            Some(temporary) if now_ms < temporary.until_ms => temporary.limit_ma,
            _ => self.permanent_ma,
        }
    }
}

/// Everything the resolver needs, gathered by the caller at `now_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Inputs {
    pub now_ms: u64,
    /// Configured installer maximum. Mandatory; below [`MIN_CHARGE_MA`] it closes
    /// [`Gate::InstallerConfigInvalid`].
    pub installer_max_ma: u32,
    /// Controller maximum (`$GC`). `None` = never observed = stale.
    pub controller_max_ma: Option<Reading<u32>>,
    /// Cable (PP) cap. Outer `None` = never observed = stale; inner `None` = observed, no cable
    /// limit reported (unplugged or PP not active).
    pub cable_cap_ma: Option<Reading<Option<u32>>>,
    pub user: UserLimit,
    pub link_up: bool,
    /// Controller fault state, `true` = fault present. `None` = never observed = stale.
    pub controller_fault: Option<Reading<bool>>,
    /// The link's per-boot heartbeat verification (design D7).
    pub heartbeat_available: bool,
    /// `false` after the controller rejected a mandatory resync read.
    pub controller_supported: bool,
    pub mode_off: bool,
    /// A firmware update hold is in force within its bound (change
    /// `m2-ota-not-while-charging`, design D2): closes [`Gate::FirmwareUpdate`].
    pub firmware_update: bool,
    /// The session limit is reached (change `m2-session-limits`, design D1): closes
    /// [`Gate::SessionLimit`].
    pub session_limit_reached: bool,
    /// The schedule lets nothing charge now (change `m2-schedule-boost`, design D1): closes
    /// [`Gate::Schedule`].
    pub waits_for_schedule: bool,
    /// A badge is required and nobody gave a permission (change `m4-rfid`, design D2): closes
    /// [`Gate::Rfid`].
    pub needs_badge: bool,
    /// A car waits for its start and nobody gave one (change `m5-manual-start`, design D1): closes
    /// [`Gate::ManualStart`].
    pub needs_start: bool,
    /// Load shedding cap, already judged for freshness by the shedder (change
    /// `m2-load-shedding`, design D5). Below [`MIN_CHARGE_MA`] it pauses like any other cap.
    pub load_shedding: CapState,
    /// Solar cap (change `m2-solar-divert`), already judged for freshness; absent unless the sun
    /// decides. Below [`MIN_CHARGE_MA`] it pauses like any other cap.
    pub solar: CapState,
}

/// Source of a current cap. The declaration order is the tie order: when several caps share the
/// lowest value, the earliest variant is reported as binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CapSource {
    CommsLoss,
    Cable,
    ControllerMax,
    Installer,
    User,
    LoadShedding,
    /// Last, so that load shedding wins a tie.
    Solar,
}

impl CapSource {
    /// All sources in tie order, the order of [`Resolution::caps`].
    pub const ALL: [CapSource; CAP_COUNT] = [
        CapSource::CommsLoss,
        CapSource::Cable,
        CapSource::ControllerMax,
        CapSource::Installer,
        CapSource::User,
        CapSource::LoadShedding,
        CapSource::Solar,
    ];

    /// Limiting reason shown to the user.
    pub fn reason(self) -> &'static str {
        match self {
            CapSource::CommsLoss => "controller link lost (heartbeat fallback)",
            CapSource::Cable => "cable",
            CapSource::ControllerMax => "controller maximum",
            CapSource::Installer => "installer maximum",
            CapSource::User => "user limit",
            CapSource::LoadShedding => "load shedding",
            CapSource::Solar => "solar",
        }
    }
}

/// State and value of one cap after freshness rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapState {
    /// Active with a fresh (or configured) value.
    Fresh { value_ma: u32 },
    /// Active with the source's safe value, because the reading is stale.
    Stale { value_ma: u32 },
    /// Not active in this resolution (no cable limit reported, link up for comms loss).
    Absent,
}

impl CapState {
    /// Value that enters the minimum, `None` when absent.
    pub fn value_ma(self) -> Option<u32> {
        match self {
            CapState::Fresh { value_ma } | CapState::Stale { value_ma } => Some(value_ma),
            CapState::Absent => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapStatus {
    pub source: CapSource,
    pub state: CapState,
}

/// A permission gate. Charging runs only when every gate is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gate {
    ModeOff,
    ControllerFault,
    HeartbeatUnavailable,
    UnsupportedController,
    InstallerConfigInvalid,
    BelowMinimum,
    FirmwareUpdate,
    SessionLimit,
    Schedule,
    Rfid,
    ManualStart,
}

impl Gate {
    pub const ALL: [Gate; 11] = [
        Gate::ModeOff,
        Gate::ControllerFault,
        Gate::HeartbeatUnavailable,
        Gate::UnsupportedController,
        Gate::InstallerConfigInvalid,
        Gate::BelowMinimum,
        Gate::FirmwareUpdate,
        Gate::SessionLimit,
        Gate::Schedule,
        Gate::Rfid,
        Gate::ManualStart,
    ];

    /// Reason shown to the user while the gate is closed.
    pub fn reason(self) -> &'static str {
        match self {
            Gate::ModeOff => "mode off",
            Gate::ControllerFault => "controller fault",
            Gate::HeartbeatUnavailable => "heartbeat unavailable",
            Gate::UnsupportedController => "unsupported controller",
            Gate::InstallerConfigInvalid => "installer configuration invalid",
            Gate::BelowMinimum => "below minimum current",
            Gate::FirmwareUpdate => "firmware update",
            Gate::SessionLimit => "session limit reached",
            Gate::Schedule => "waiting for the schedule",
            Gate::Rfid => "RFID access required",
            Gate::ManualStart => "waiting for a manual start",
        }
    }

    fn bit(self) -> u16 {
        match self {
            Gate::ModeOff => 1 << 0,
            Gate::ControllerFault => 1 << 1,
            Gate::HeartbeatUnavailable => 1 << 2,
            Gate::UnsupportedController => 1 << 3,
            Gate::InstallerConfigInvalid => 1 << 4,
            Gate::BelowMinimum => 1 << 5,
            Gate::FirmwareUpdate => 1 << 6,
            Gate::SessionLimit => 1 << 7,
            Gate::Schedule => 1 << 8,
            Gate::Rfid => 1 << 9,
            Gate::ManualStart => 1 << 10,
        }
    }
}

/// Set of closed gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Gates {
    bits: u16,
}

impl Gates {
    pub const NONE: Gates = Gates { bits: 0 };

    pub fn insert(&mut self, gate: Gate) {
        self.bits |= gate.bit();
    }

    /// The set as it would be with `gate` open.
    pub fn without(self, gate: Gate) -> Gates {
        Gates {
            bits: self.bits & !gate.bit(),
        }
    }

    pub fn contains(self, gate: Gate) -> bool {
        self.bits & gate.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.bits == 0
    }

    /// Closed gates in [`Gate::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = Gate> {
        Gate::ALL
            .into_iter()
            .filter(move |gate| self.contains(*gate))
    }
}

/// Controller fault state after freshness rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultStatus {
    Clear,
    Present,
    /// Not observed within its maximum age: treated as "fault present".
    Stale,
}

/// What the controller should do. `Run` always carries 6..=255 A.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControllerTarget {
    Run { current_a: u8 },
    Pause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolution {
    /// Minimum of every active cap, equal to the binding cap's value.
    pub permitted_ma: u32,
    pub binding: CapSource,
    /// Every cap in [`CapSource::ALL`] order.
    pub caps: [CapStatus; CAP_COUNT],
    pub closed: Gates,
    pub controller_fault: FaultStatus,
    pub target: ControllerTarget,
}

impl Resolution {
    pub fn charging_allowed(&self) -> bool {
        self.closed.is_empty()
    }

    pub fn cap(&self, source: CapSource) -> CapStatus {
        self.caps
            .iter()
            .find(|cap| cap.source == source)
            .copied()
            .unwrap_or(CapStatus {
                source,
                state: CapState::Absent,
            })
    }
}

/// Resolve the permitted current, closed gates and controller target. Total: never panics.
pub fn resolve(inputs: &Inputs) -> Resolution {
    let now_ms = inputs.now_ms;
    let user_ma = inputs.user.effective_ma(now_ms);
    let caps = [
        CapStatus {
            source: CapSource::CommsLoss,
            state: if inputs.link_up {
                CapState::Absent
            } else {
                CapState::Fresh {
                    value_ma: COMMS_LOSS_CAP_MA,
                }
            },
        },
        CapStatus {
            source: CapSource::Cable,
            state: cable_state(inputs.cable_cap_ma, now_ms),
        },
        CapStatus {
            source: CapSource::ControllerMax,
            state: measured_cap_state(inputs.controller_max_ma, now_ms),
        },
        CapStatus {
            source: CapSource::Installer,
            state: CapState::Fresh {
                value_ma: inputs.installer_max_ma,
            },
        },
        CapStatus {
            source: CapSource::User,
            state: CapState::Fresh { value_ma: user_ma },
        },
        CapStatus {
            source: CapSource::LoadShedding,
            state: clamp_stale(inputs.load_shedding),
        },
        CapStatus {
            source: CapSource::Solar,
            state: clamp_stale(inputs.solar),
        },
    ];

    // Lowest value wins; on a tie the lowest `CapSource` (declaration order) wins. The installer
    // and user caps are always present, so the fallback is never used.
    let (permitted_ma, binding) = caps
        .iter()
        .filter_map(|cap| cap.state.value_ma().map(|value| (value, cap.source)))
        .min()
        .unwrap_or((inputs.installer_max_ma, CapSource::Installer));

    let controller_fault = fault_status(inputs.controller_fault, now_ms);

    let mut closed = Gates::NONE;
    if inputs.mode_off {
        closed.insert(Gate::ModeOff);
    }
    if controller_fault != FaultStatus::Clear {
        closed.insert(Gate::ControllerFault);
    }
    if !inputs.heartbeat_available {
        closed.insert(Gate::HeartbeatUnavailable);
    }
    if !inputs.controller_supported {
        closed.insert(Gate::UnsupportedController);
    }
    if inputs.installer_max_ma < MIN_CHARGE_MA {
        closed.insert(Gate::InstallerConfigInvalid);
    }
    if permitted_ma < MIN_CHARGE_MA {
        closed.insert(Gate::BelowMinimum);
    }
    if inputs.firmware_update {
        closed.insert(Gate::FirmwareUpdate);
    }
    if inputs.session_limit_reached {
        closed.insert(Gate::SessionLimit);
    }
    if inputs.waits_for_schedule {
        closed.insert(Gate::Schedule);
    }
    if inputs.needs_badge {
        closed.insert(Gate::Rfid);
    }
    if inputs.needs_start {
        closed.insert(Gate::ManualStart);
    }

    let target = if closed.is_empty() {
        // Floor to whole amps, never round up; saturate at the RAPI maximum.
        let current_a = u8::try_from(permitted_ma / 1000).unwrap_or(u8::MAX);
        ControllerTarget::Run { current_a }
    } else {
        ControllerTarget::Pause
    };

    Resolution {
        permitted_ma,
        binding,
        caps,
        closed,
        controller_fault,
        target,
    }
}

/// A stale value is replaced by the safe value, but never by more than the last observed value:
/// ageing a reading must never raise the result (spec "Resolver invariants").
fn stale_value(last_ma: Option<u32>) -> CapState {
    let value_ma = match last_ma {
        Some(last) => last.min(SAFE_CAP_MA),
        None => SAFE_CAP_MA,
    };
    CapState::Stale { value_ma }
}

/// A stale cap is never above the safe value, whatever its producer passes.
fn clamp_stale(state: CapState) -> CapState {
    match state {
        CapState::Stale { value_ma } => stale_value(Some(value_ma)),
        state => state,
    }
}

fn measured_cap_state(reading: Option<Reading<u32>>, now_ms: u64) -> CapState {
    match reading {
        Some(reading) if reading.is_fresh(now_ms) => CapState::Fresh {
            value_ma: reading.value,
        },
        Some(reading) => stale_value(Some(reading.value)),
        None => stale_value(None),
    }
}

fn cable_state(reading: Option<Reading<Option<u32>>>, now_ms: u64) -> CapState {
    match reading {
        Some(reading) if reading.is_fresh(now_ms) => match reading.value {
            Some(value_ma) => CapState::Fresh { value_ma },
            None => CapState::Absent,
        },
        Some(reading) => stale_value(reading.value),
        None => stale_value(None),
    }
}

fn fault_status(reading: Option<Reading<bool>>, now_ms: u64) -> FaultStatus {
    match reading {
        Some(reading) if reading.is_fresh(now_ms) => {
            if reading.value {
                FaultStatus::Present
            } else {
                FaultStatus::Clear
            }
        }
        _ => FaultStatus::Stale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(observed_at_ms: u64, max_age_ms: u32) -> Reading<()> {
        Reading {
            value: (),
            observed_at_ms,
            max_age_ms,
        }
    }

    #[test]
    fn age_equal_to_max_age_is_fresh() {
        assert!(reading(1000, 500).is_fresh(1500));
        assert!(!reading(1000, 500).is_fresh(1501));
    }

    #[test]
    fn future_observation_is_stale_even_with_large_max_age() {
        assert!(!reading(1001, u32::MAX).is_fresh(1000));
    }

    #[test]
    fn extreme_times_do_not_overflow() {
        assert!(reading(u64::MAX, 0).is_fresh(u64::MAX));
        assert!(!reading(0, u32::MAX).is_fresh(u64::MAX));
        assert!(!reading(u64::MAX, u32::MAX).is_fresh(0));
    }

    #[test]
    fn temporary_limit_applies_strictly_before_end() {
        let user = UserLimit {
            permanent_ma: 32000,
            temporary: Some(TemporaryLimit {
                limit_ma: 10000,
                until_ms: 100,
            }),
        };
        assert_eq!(user.effective_ma(99), 10000);
        assert_eq!(user.effective_ma(100), 32000);
    }

    #[test]
    fn gates_set_reports_inserted_gates_in_order() {
        let mut gates = Gates::NONE;
        assert!(gates.is_empty());
        gates.insert(Gate::BelowMinimum);
        gates.insert(Gate::ModeOff);
        gates.insert(Gate::ModeOff);
        assert!(gates.contains(Gate::ModeOff));
        assert!(!gates.contains(Gate::ControllerFault));
        let mut iter = gates.iter();
        assert_eq!(iter.next(), Some(Gate::ModeOff));
        assert_eq!(iter.next(), Some(Gate::BelowMinimum));
        assert_eq!(iter.next(), None);
    }

    #[test]
    fn gate_bits_are_distinct() {
        let mut all = 0u16;
        for gate in Gate::ALL {
            assert_eq!(all & gate.bit(), 0);
            all |= gate.bit();
        }
    }

    #[test]
    fn stale_value_never_exceeds_last_observation() {
        assert_eq!(stale_value(Some(20000)).value_ma(), Some(SAFE_CAP_MA));
        assert_eq!(stale_value(Some(5000)).value_ma(), Some(5000));
        assert_eq!(stale_value(None).value_ma(), Some(SAFE_CAP_MA));
    }

    #[test]
    fn caps_are_listed_in_tie_order() {
        let inputs = Inputs {
            now_ms: 0,
            installer_max_ma: 32000,
            controller_max_ma: None,
            cable_cap_ma: None,
            user: UserLimit {
                permanent_ma: 32000,
                temporary: None,
            },
            link_up: true,
            controller_fault: None,
            heartbeat_available: true,
            controller_supported: true,
            mode_off: false,
            firmware_update: false,
            session_limit_reached: false,
            waits_for_schedule: false,
            needs_badge: false,
            needs_start: false,
            load_shedding: CapState::Absent,
            solar: CapState::Absent,
        };
        let resolution = resolve(&inputs);
        for (cap, source) in resolution.caps.iter().zip(CapSource::ALL) {
            assert_eq!(cap.source, source);
        }
    }
}
