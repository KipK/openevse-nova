//! `GET /api/v1/state` and `GET /api/v1/info` documents (design D5, D6). Monotonic times become
//! `age_ms` / `resume_in_ms` against the `now_ms` the state was read at; a reading never
//! observed is `null`. Wire types here, domain types untouched.

use config::clock::ClockStatus;
use config::{Pages, PinStatus, Warnings};
use evse_core::charger::{
    BoostView, ChargeStatus, Charger, ChargerState, ControllerHealth, LimitValue, LinkStatus, Mode,
    PauseCause, RfidAccess, ScheduleStatus, SessionLimitView, Value, VehicleStatus, VehicleValue,
    VehicleWake,
};
use evse_core::constraints::{CapSource, CapStatus, ControllerTarget};
use evse_core::energy::Meter;
use evse_core::grid::{EffectiveVoltage, VoltageSource};
use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::shedding::inputs::InputStatus;
use evse_core::shedding::shedder::{InputView, Reason, SheddingState, SheddingStatus, INPUTS};
use evse_core::shedding::Fallback;
use evse_core::solar::{self, SolarStatus};
use heapless::{String, Vec};
use rapi::link::CheckState;
use rapi::typed::FaultCounters;
use serde::{Serialize, Serializer};

use crate::render::{gate_name, GATE_COUNT};

/// `info.api_version`: `1.<minor>`, additive within v1 (design D5).
pub const API_VERSION: &str = "1.1";

/// What the state document takes besides the charger's own state: the config layer's view.
#[derive(Debug, Clone, Copy)]
pub struct StateContext {
    pub clock: ClockStatus,
    /// `jump_count() > 0` of the clock, not `jump_warning()`, which clears on the next sample
    /// (design D6).
    pub clock_jumped: bool,
    /// The settings storage is read-only until the next restart (absent, corrupted, or latched
    /// by a storage fault): changes apply but are not saved.
    pub storage_read_only: bool,
    /// The previous firmware update failed and this image is the one it fell back to
    /// (`m1-ota` D7, `nvs_map::Standing::last_update_failed`): sticky until the next switch.
    pub last_update_failed: bool,
    /// `Charger::controller_health().safety_check_disabled()` as core 1 last published it: lasting,
    /// so kept while the snapshot is outdated.
    pub safety_check_disabled: bool,
    pub pin_status: PinStatus,
    /// An installer record is present.
    pub commissioned: bool,
    pub warnings: Warnings,
    /// The update in progress, if any (`m1-ota` D2): progress atomics of the upload task.
    pub firmware_update: Option<FirmwareProgress>,
    /// `installer.limits_rev` and `installer.system_rev` (`m1-web-ui` A10): the counters of the
    /// two revision observers, read by the glue when it builds the context.
    pub limits_rev: u32,
    pub system_rev: u32,
    /// `installer.shedding_rev`, like `limits_rev`.
    pub shedding_rev: u32,
    /// The per-input view of load shedding, read from its cross-core cell.
    pub shedding: SheddingView,
    /// `installer.solar_rev`, like `limits_rev`.
    pub solar_rev: u32,
    /// What solar charging does, read from its cross-core cell.
    pub solar: SolarView,
    /// `Charger::session_limit()` of the same publish as the [`Snapshot`], from its own
    /// cross-core cell (`m2-session-limits` D6).
    pub session_limit: Option<SessionLimitView>,
    /// Whether the schedule is on: core 0 owns the document.
    pub schedule_enabled: bool,
    /// `schedule.rev`, the counter of the `GET /api/v1/schedule` document, like `limits_rev`.
    pub schedule_rev: u32,
    /// What the schedule and the Boost do, read from their cross-core cell, of the same publish
    /// as the [`Snapshot`].
    pub schedule: ScheduleView,
    /// The values of the car, read from their cross-core cell, of the same publish as the
    /// [`Snapshot`].
    pub vehicle: VehicleView,
    /// The access by badge (`m4-rfid`).
    pub rfid: RfidView,
    /// Nova's meter as of this read (`m2-phases-energy-meter` D10): core 0 owns it, so it is
    /// taken with the config view, not from the snapshot.
    pub energy: EnergyView,
}

/// What load shedding sees, per input: grid power, then L1, L2 and L3, `None` for one not
/// needed. Beside the [`Snapshot`], not in it, so that the snapshot stays small on the main stack
/// (`m2-load-shedding` D10): core 1 fills it when it publishes, and it has its own cross-core
/// cell. Receive times, not ages: the ages are those of the serve time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheddingView(pub [Option<InputView>; INPUTS]);

impl SheddingView {
    /// Nothing published, or shedding disabled.
    pub const EMPTY: SheddingView = SheddingView([None; INPUTS]);

    /// Core 1: read the charger's view, in the turn that publishes the [`Snapshot`].
    pub fn read(charger: &Charger) -> SheddingView {
        SheddingView(charger.shedding_inputs())
    }
}

/// What solar charging does, beside its cap in the [`Snapshot`]. Like [`SheddingView`], filled by
/// core 1 when it publishes and held in its own cross-core cell: it is not in [`ChargerState`],
/// which each stream client keeps a copy of (`m2-solar-divert` D10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SolarView(pub SolarStatus);

impl SolarView {
    /// Nothing published: the option is off.
    pub const EMPTY: SolarView = SolarView(SolarStatus {
        enabled: false,
        state: solar::State::Off,
        hold_until_ms: None,
        grid_power_w: None,
        battery_power_w: None,
        solar_power_w: None,
    });

    /// Core 1: read the charger's view, in the turn that publishes the [`Snapshot`].
    pub fn read(charger: &Charger) -> SolarView {
        SolarView(charger.solar_status())
    }
}

/// What the schedule and the Boost do, beside the gate in the [`Snapshot`]. Like [`SolarView`],
/// filled by core 1 when it publishes and held in its own cross-core cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScheduleView {
    pub status: ScheduleStatus,
    pub boost: Option<BoostView>,
}

impl ScheduleView {
    /// Nothing published: the time is unknown and no Boost runs.
    pub const EMPTY: ScheduleView = ScheduleView {
        status: ScheduleStatus {
            in_slot: None,
            goal_reached: false,
            now_minute: None,
            next_minute: None,
        },
        boost: None,
    };

    /// Core 1: read the charger's view, in the turn that publishes the [`Snapshot`].
    pub fn read(charger: &Charger) -> ScheduleView {
        ScheduleView {
            status: charger.schedule_status(),
            boost: charger.boost(),
        }
    }
}

/// The values of the car (`m3-vehicle-data` D6), beside the [`Snapshot`]. Like [`SolarView`],
/// filled by core 1 when it publishes and held in its own cross-core cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VehicleView {
    /// The values of the car that have a source, MQTT or HTTP, one bit per [`Quantity::index`].
    pub sources: u16,
    pub status: VehicleStatus,
}

impl VehicleView {
    /// Nothing published: no value of the car has a source.
    pub const EMPTY: VehicleView = VehicleView {
        sources: 0,
        status: VehicleStatus {
            range_unit: RangeUnit::Km,
            soc_pct: None,
            range: None,
            charge_ends_at_ms: None,
            charge_limit_pct: None,
        },
    };

    /// Core 1: read the charger's view at `now_ms`, in the turn that publishes the [`Snapshot`].
    /// `configured` is that of the readings the charger took last
    /// ([`crate::mqtt::dispatch::Snapshot::configured`]).
    pub fn read(charger: &Charger, configured: u16, now_ms: u64) -> VehicleView {
        VehicleView {
            sources: configured & Quantity::VEHICLE_BITS,
            status: charger.vehicle_status(now_ms),
        }
    }
}

pub use evse_core::screen::UNKNOWN_BADGE_MS;

/// The access by badge as the state shows it (`m4-rfid` D6). No name, no number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RfidView {
    /// `Charger::rfid_access`, of the same publish as the [`Snapshot`].
    pub access: RfidAccess,
    /// The stored option.
    pub remote_start: bool,
    /// When the reader task last refused an unknown badge, outside an addition; `None` once a
    /// known one is presented.
    pub unknown_badge_at_ms: Option<u64>,
}

impl RfidView {
    /// Free access, no remote start.
    pub const FREE: RfidView = RfidView {
        access: RfidAccess::Free,
        remote_start: false,
        unknown_badge_at_ms: None,
    };

    /// The `rfid` of the state document at `now_ms`.
    pub(crate) fn name(&self, now_ms: u64) -> &'static str {
        match self.access {
            RfidAccess::Free => "off",
            RfidAccess::Granted => "granted",
            RfidAccess::Waiting => {
                // A time later than `now_ms` (the other core's clock read) has age 0.
                let refused = self
                    .unknown_badge_at_ms
                    .is_some_and(|at| now_ms.saturating_sub(at) < UNKNOWN_BADGE_MS);
                if refused {
                    "unknown_badge"
                } else {
                    "waiting"
                }
            }
            RfidAccess::ReaderError => "reader_error",
            RfidAccess::SettingsError => "settings_error",
        }
    }
}

/// The meter's values the state shows: Wh, seconds and the open flag, never the controller's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct EnergyView {
    pub session_wh: u64,
    pub session_charge_time_s: u32,
    pub session_open: bool,
    pub total_wh: u64,
}

impl EnergyView {
    pub fn of(meter: &Meter) -> Self {
        Self {
            session_wh: meter.session_wh(),
            session_charge_time_s: meter.session_charge_time_s(),
            session_open: meter.session_open(),
            total_wh: meter.total_wh(),
        }
    }
}

/// `firmware_update` of the state document while an update runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct FirmwareProgress {
    pub received_bytes: u32,
    pub total_bytes: u32,
}

#[derive(Serialize)]
pub struct StateDoc {
    seq: u32,
    pub(crate) link: &'static str,
    pub(crate) status: StatusDoc,
    pub(crate) mode: &'static str,
    pub(crate) limits: LimitsDoc,
    settings_rev: u32,
    pub(crate) session_limit: Option<SessionLimitDoc>,
    pub(crate) vehicle: Option<VehicleDoc>,
    pub(crate) boost: Option<BoostDoc>,
    pub(crate) schedule: ScheduleDoc,
    pub(crate) closed_gates: Vec<&'static str, GATE_COUNT>,
    pub(crate) rfid: &'static str,
    pub(crate) remote_start: bool,
    requested: RequestedDoc,
    pub(crate) measurements: MeasurementsDoc,
    pub(crate) energy: EnergyView,
    pub(crate) vehicle_connected: Option<bool>,
    vehicle_wake: Option<&'static str>,
    pub(crate) resume_in_ms: Option<u64>,
    button_owned: bool,
    events_dropped: u32,
    clock: ClockDoc,
    installer: InstallerDoc,
    pub(crate) shedding: SheddingDoc,
    pub(crate) solar: SolarDoc,
    pub(crate) warnings: Vec<&'static str, WARNING_COUNT>,
    firmware_update: Option<FirmwareProgress>,
}

#[derive(Serialize)]
pub(crate) struct StatusDoc {
    pub(crate) kind: &'static str,
    pub(crate) paused_by: Option<&'static str>,
    pub(crate) fault_state: Option<u8>,
}

#[derive(Serialize)]
pub(crate) struct LimitsDoc {
    pub(crate) permanent_ma: u32,
    pub(crate) temporary: Option<TemporaryDoc>,
    user_limit_ma: u32,
    pub(crate) installer_max_ma: u32,
    /// The controller's stored maximum (`$GC`), `null` until read.
    controller_max_ma: Option<u32>,
    pub(crate) permitted_ma: u32,
    pub(crate) binding: &'static str,
    pub(crate) caps: CapsDoc,
    #[serde(skip_serializing_if = "Option::is_none")]
    cable_at_least_ma: Option<u32>,
    /// Not a cap: the controller decides it (`m3-controller-health` D4).
    temperature_ma: Option<u32>,
}

/// A cap as the controller can be told: `$SC` takes whole amperes, rounded down.
pub(crate) fn whole_amps(ma: u32) -> u32 {
    ma / 1000 * 1000
}

/// `limits.caps`: the value that entered the minimum, in whole amperes, `null` when the cap is
/// absent.
#[derive(Serialize)]
pub(crate) struct CapsDoc {
    comms_loss: Option<u32>,
    cable: Option<u32>,
    controller_max: Option<u32>,
    installer: Option<u32>,
    user: Option<u32>,
    pub(crate) load_shedding: Option<u32>,
    pub(crate) solar: Option<u32>,
}

impl CapsDoc {
    fn of(caps: &[CapStatus]) -> CapsDoc {
        let ma = |source: CapSource| {
            caps.iter()
                .find(|c| c.source == source)
                .and_then(|c| c.state.value_ma())
                .map(whole_amps)
        };
        CapsDoc {
            comms_loss: ma(CapSource::CommsLoss),
            cable: ma(CapSource::Cable),
            controller_max: ma(CapSource::ControllerMax),
            installer: ma(CapSource::Installer),
            user: ma(CapSource::User),
            load_shedding: ma(CapSource::LoadShedding),
            solar: ma(CapSource::Solar),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct TemporaryDoc {
    pub(crate) limit_ma: u32,
    pub(crate) until_unix_s: u64,
}

/// The members of the limit's kind; the others are absent. A limit by a value of the car counts
/// nothing.
#[derive(Serialize)]
pub(crate) struct SessionLimitDoc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) target_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) used_s: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) target_wh: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) used_wh: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) target_soc_pct: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) target_range_km: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) target_range_mi: Option<u32>,
    pub(crate) reached: bool,
}

impl SessionLimitDoc {
    fn of(view: SessionLimitView) -> Self {
        let mut doc = SessionLimitDoc {
            target_s: None,
            used_s: None,
            target_wh: None,
            used_wh: None,
            target_soc_pct: None,
            target_range_km: None,
            target_range_mi: None,
            reached: view.limit.reached,
        };
        match view.limit.value {
            LimitValue::DurationS(s) => {
                doc.target_s = Some(s);
                doc.used_s = Some(view.used.min(s));
            }
            LimitValue::EnergyWh(wh) => {
                doc.target_wh = Some(wh);
                doc.used_wh = Some(view.used.min(wh));
            }
            LimitValue::SocPct(pct) => doc.target_soc_pct = Some(pct),
            LimitValue::RangeKm(km) => doc.target_range_km = Some(km),
            LimitValue::RangeMi(mi) => doc.target_range_mi = Some(mi),
        }
        doc
    }
}

/// `None`: the member is absent, its value has no source. `Some(None)`: `null`, no value available.
type Member = Option<Option<u32>>;

/// The `vehicle` object: the members of the values that have a source. An age is `null` too when it
/// is not known, for a retained message.
#[derive(Serialize)]
pub(crate) struct VehicleDoc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) soc_pct: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) range_km: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) range_mi: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) charge_time_left_s: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) charge_limit_pct: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    soc_age_s: Member,
    #[serde(skip_serializing_if = "Option::is_none")]
    range_age_s: Member,
}

impl VehicleDoc {
    /// The range, whichever its unit; `None` when it is not available.
    pub(crate) fn range(&self) -> Option<u32> {
        self.range_km.or(self.range_mi).flatten()
    }
}

/// The `vehicle` object, not inlined, like [`shedding_doc`]; `None` when no value has a source.
#[inline(never)]
fn vehicle_doc(view: &VehicleView, now_ms: u64) -> Option<VehicleDoc> {
    if view.sources == 0 {
        return None;
    }
    let status = &view.status;
    let member = |quantity: Quantity, value: Option<u32>| {
        (view.sources & (1 << quantity.index()) != 0).then_some(value)
    };
    let value = |v: Option<VehicleValue>| v.map(|v| v.value);
    let age_s = |v: Option<VehicleValue>| v.and_then(|v| v.age_s(now_ms));
    let range = member(Quantity::VehicleRange, value(status.range));
    let (range_km, range_mi) = match status.range_unit {
        RangeUnit::Km => (range, None),
        RangeUnit::Mi => (None, range),
    };
    Some(VehicleDoc {
        soc_pct: member(Quantity::VehicleSoc, value(status.soc_pct)),
        range_km,
        range_mi,
        charge_time_left_s: member(
            Quantity::VehicleChargeTimeLeft,
            status.charge_time_left_s(now_ms),
        ),
        charge_limit_pct: member(Quantity::VehicleChargeLimit, value(status.charge_limit_pct)),
        soc_age_s: member(Quantity::VehicleSoc, age_s(status.soc_pct)),
        range_age_s: member(Quantity::VehicleRange, age_s(status.range)),
    })
}

/// `left_s` is `null` for a Boost that lasts until unplug; a started second counts as left.
#[derive(Serialize)]
pub(crate) struct BoostDoc {
    pub(crate) left_s: Option<u32>,
}

impl BoostDoc {
    fn of(view: BoostView, now_ms: u64) -> Self {
        BoostDoc {
            left_s: view.until_ms.map(|until_ms| {
                let left_s = until_ms.saturating_sub(now_ms).div_ceil(1000);
                u32::try_from(left_s).unwrap_or(u32::MAX)
            }),
        }
    }
}

#[derive(Serialize)]
pub(crate) struct ScheduleDoc {
    pub(crate) enabled: bool,
    rev: u32,
    pub(crate) in_slot: Option<bool>,
    pub(crate) goal_reached: bool,
    pub(crate) now_minute: Option<u16>,
    pub(crate) next_minute: Option<u32>,
}

/// The `schedule` object, not inlined, like [`shedding_doc`].
#[inline(never)]
fn schedule_doc(ctx: &StateContext) -> ScheduleDoc {
    let ScheduleStatus {
        in_slot,
        goal_reached,
        now_minute,
        next_minute,
    } = ctx.schedule.status;
    ScheduleDoc {
        enabled: ctx.schedule_enabled,
        rev: ctx.schedule_rev,
        in_slot,
        goal_reached,
        now_minute,
        next_minute,
    }
}

#[derive(Serialize)]
struct RequestedDoc {
    kind: &'static str,
    current_ma: Option<u32>,
}

#[derive(Serialize)]
pub(crate) struct MeasurementDoc {
    pub(crate) value: i64,
    age_ms: u64,
    pub(crate) stale: bool,
}

#[derive(Serialize)]
pub(crate) struct MeasurementsDoc {
    pub(crate) current_ma: Option<MeasurementDoc>,
    /// The effective voltage (`m2-grid-voltage` D4): never null.
    pub(crate) voltage_mv: MeasurementDoc,
    voltage_source: &'static str,
    pub(crate) temperature_ddegc: Option<MeasurementDoc>,
    /// Charging power over every phase of the charger (core 1, `m2-phases-energy-meter` D2).
    pub(crate) power_w: Option<MeasurementDoc>,
    controller_capacity_ma: Option<MeasurementDoc>,
}

#[derive(Serialize)]
struct ClockDoc {
    state: &'static str,
    last_sync_age_s: Option<u32>,
}

#[derive(Serialize)]
struct InstallerDoc {
    pin_status: &'static str,
    commissioned: bool,
    limits_rev: u32,
    system_rev: u32,
    shedding_rev: u32,
    solar_rev: u32,
}

#[derive(Serialize)]
pub(crate) struct SheddingDoc {
    pub(crate) state: &'static str,
    fallback: Option<&'static str>,
    pub(crate) reason: Option<&'static str>,
    pub(crate) power_limit_w: Option<u32>,
    pub(crate) inputs: SheddingInputsDoc,
}

/// One member per needed input.
#[derive(Serialize)]
pub(crate) struct SheddingInputsDoc {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) grid_power: Option<SheddingInputDoc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid_current_l1: Option<SheddingInputDoc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid_current_l2: Option<SheddingInputDoc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    grid_current_l3: Option<SheddingInputDoc>,
}

#[derive(Serialize)]
pub(crate) struct SheddingInputDoc {
    pub(crate) status: &'static str,
    pub(crate) value_milli: Option<i32>,
    age_ms: Option<u64>,
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    retained: bool,
}

fn input_status_name(s: InputStatus) -> &'static str {
    match s {
        InputStatus::Missing => "missing",
        InputStatus::Waiting => "waiting",
        InputStatus::Live => "live",
        InputStatus::Stale => "stale",
        InputStatus::Error => "error",
    }
}

fn reason_name(r: Reason) -> &'static str {
    match r {
        Reason::SettingsUnreadable => "settings_unreadable",
        Reason::NoSource => "no_source",
        Reason::InputMissing => "input_missing",
        Reason::InputError => "input_error",
        Reason::InputStale => "input_stale",
        Reason::WaitingReadings => "waiting_readings",
    }
}

/// The wire name of a fallback, in the state document and in `installer/shedding`.
pub(crate) fn fallback_name(f: Fallback) -> &'static str {
    match f {
        Fallback::Stop => "stop",
        Fallback::Min => "min",
    }
}

/// The `shedding` object. Not inlined: it stays out of the frame of the state render, which is
/// on the main stack (`m2-load-shedding` D10).
#[inline(never)]
fn shedding_doc(status: SheddingStatus, view: &SheddingView, now_ms: u64) -> SheddingDoc {
    let (state, fallback, reason) = match status.state {
        SheddingState::Off => ("off", None, None),
        SheddingState::Active => ("active", None, None),
        SheddingState::Fallback { kind, reason } => (
            "fallback",
            Some(fallback_name(kind)),
            Some(reason_name(reason)),
        ),
    };
    let [grid_power, grid_current_l1, grid_current_l2, grid_current_l3] = view.0.map(|input| {
        input.map(|i| SheddingInputDoc {
            status: input_status_name(i.status),
            value_milli: i.reading.map(|(value, _)| value),
            age_ms: i.reading.map(|(_, at_ms)| now_ms.saturating_sub(at_ms)),
            retained: i.retained,
        })
    });
    SheddingDoc {
        state,
        fallback,
        // The meter values would else be blamed for what the signal does (`m5-overrun-signal` D7).
        reason: if status.overrun_signal {
            Some("overrun_signal")
        } else {
            reason
        },
        power_limit_w: status.power_limit_w,
        inputs: SheddingInputsDoc {
            grid_power,
            grid_current_l1,
            grid_current_l2,
            grid_current_l3,
        },
    }
}

#[derive(Serialize)]
pub(crate) struct SolarDoc {
    pub(crate) enabled: bool,
    pub(crate) state: &'static str,
    pub(crate) reason: Option<&'static str>,
    pub(crate) hold_left_ms: Option<u64>,
    pub(crate) grid_power_w: Option<i32>,
    pub(crate) battery_power_w: Option<i32>,
    pub(crate) solar_power_w: Option<i32>,
}

/// The `solar` object, not inlined, like [`shedding_doc`]. The readings of an outdated snapshot
/// are not live: core 1 stopped, so they are `null`.
#[inline(never)]
fn solar_doc(view: &SolarView, now_ms: u64, snapshot_old: bool) -> SolarDoc {
    let s = view.0;
    let (state, reason) = match s.state {
        solar::State::Off => ("off", None),
        solar::State::Waiting => ("waiting", None),
        solar::State::Following => ("following", None),
        solar::State::Holding => ("holding", None),
        solar::State::NoData(solar::Reason::OptionOff) => ("no_data", Some("option_off")),
        solar::State::NoData(solar::Reason::Input(r)) => ("no_data", Some(reason_name(r))),
    };
    let held = matches!(s.state, solar::State::Holding | solar::State::NoData(_));
    let live = |w: Option<i32>| w.filter(|_| !snapshot_old);
    SolarDoc {
        enabled: s.enabled,
        state,
        reason,
        hold_left_ms: s
            .hold_until_ms
            .filter(|_| held)
            .map(|until_ms| until_ms.saturating_sub(now_ms)),
        grid_power_w: live(s.grid_power_w),
        battery_power_w: live(s.battery_power_w),
        solar_power_w: live(s.solar_power_w),
    }
}

/// A measured voltage ages from its receive time and never expires; a nominal one has age 0.
/// Only an outdated snapshot makes either stale (`m2-grid-voltage` D4).
fn voltage_doc(v: EffectiveVoltage, now_ms: u64, snapshot_old: bool) -> MeasurementDoc {
    let age_ms = match v.source {
        VoltageSource::Measured { received_at_ms } => now_ms.saturating_sub(received_at_ms),
        VoltageSource::Nominal => 0,
    };
    MeasurementDoc {
        value: v.value_mv.into(),
        age_ms,
        stale: snapshot_old,
    }
}

fn measurement<T: Into<i64> + Copy>(v: Option<Value<T>>, now_ms: u64) -> Option<MeasurementDoc> {
    v.map(|v| MeasurementDoc {
        value: v.value.into(),
        age_ms: now_ms.saturating_sub(v.observed_at_ms),
        stale: v.stale,
    })
}

pub(crate) fn status(s: ChargeStatus) -> StatusDoc {
    let (kind, paused_by, fault_state) = match s {
        ChargeStatus::Unknown => ("unknown", None, None),
        ChargeStatus::Disconnected => ("disconnected", None, None),
        ChargeStatus::Connected => ("connected", None, None),
        ChargeStatus::Charging => ("charging", None, None),
        ChargeStatus::Paused { cause } => ("paused", Some(paused_by(cause)), None),
        ChargeStatus::Disabled => ("disabled", None, None),
        ChargeStatus::Fault { state } => ("fault", None, Some(state)),
    };
    StatusDoc {
        kind,
        paused_by,
        fault_state,
    }
}

/// `gate` covers a closed gate and the dwell after it reopened; the minimum off time and a
/// resume waiting for the controller's answer have their own values (contract `Status`).
fn paused_by(cause: PauseCause) -> &'static str {
    match cause {
        PauseCause::ModeOff => "mode_off",
        PauseCause::UserPause => "user_pause",
        PauseCause::Gate => "gate",
        PauseCause::MinOffTime => "min_off_time",
        PauseCause::Resuming => "resuming",
    }
}

pub(crate) fn link_name(l: LinkStatus) -> &'static str {
    names!(l, LinkStatus {
        Syncing => "syncing",
        Up => "up",
        Down => "down",
        Unsupported => "unsupported",
    })
}

pub(crate) fn mode_name(m: Mode) -> &'static str {
    names!(m, Mode {
        Normal => "normal",
        Off => "off",
        Solar => "solar",
        Scheduled => "scheduled",
    })
}

pub(crate) fn cap_name(c: CapSource) -> &'static str {
    names!(c, CapSource {
        CommsLoss => "comms_loss",
        Cable => "cable",
        ControllerMax => "controller_max",
        Installer => "installer",
        User => "user",
        LoadShedding => "load_shedding",
        Solar => "solar",
    })
}

const WARNING_COUNT: usize = 16;

/// The first ones survive the 255 bytes that MQTT keeps of the list.
fn warning_names(
    ctx: &StateContext,
    temperature_limited: bool,
    voltage_check_disabled: bool,
) -> Vec<&'static str, WARNING_COUNT> {
    let mut out = Vec::new();
    // Destructured without `..`: a new `Warnings` field fails to compile here until it has a
    // wire name.
    let Warnings {
        installer_unreadable,
        user_settings_lost,
        system_unreadable,
        extra_host_names_dropped,
        settings_not_saved,
        installer_not_saved,
        reset_stalled,
        ap_password_default,
        energy_meter_unreadable,
        mqtt_config_unreadable,
    } = ctx.warnings;
    let flags: [(bool, &str); WARNING_COUNT] = [
        (temperature_limited, "temperature_limited"),
        (ctx.safety_check_disabled, "safety_check_disabled"),
        (installer_unreadable, "installer_config_unreadable"),
        (installer_not_saved, "installer_config_not_saved"),
        (user_settings_lost, "user_settings_lost"),
        (settings_not_saved, "settings_not_saved"),
        (system_unreadable, "system_config_unreadable"),
        (extra_host_names_dropped, "extra_host_names_dropped"),
        (ctx.clock_jumped, "clock_jump"),
        (reset_stalled, "reset_stalled"),
        (ap_password_default, "ap_password_default"),
        (ctx.storage_read_only, "storage_read_only"),
        (ctx.last_update_failed, "last_update_failed"),
        (energy_meter_unreadable, "energy_meter_unreadable"),
        (mqtt_config_unreadable, "mqtt_config_unreadable"),
        (voltage_check_disabled, "voltage_check_disabled"),
    ];
    for (on, name) in flags {
        if on {
            // Cannot fail: as many flags as capacity.
            let _ = out.push(name);
        }
    }
    out
}

/// How often core 1 publishes a [`Snapshot`] (design D1).
pub const PUBLISH_PERIOD_MS: u64 = 500;
/// A snapshot older than this when served is not shown as current: core 1 has stalled or
/// stopped publishing, so everything reads as stale and the status as unknown.
pub const SNAPSHOT_MAX_AGE_MS: u64 = 2 * PUBLISH_PERIOD_MS;
// The status LEDs show a snapshot as current for as long as the state does (`m4-status-led`).
const _: () = assert!(SNAPSHOT_MAX_AGE_MS == evse_core::status_led::STATE_MAX_AGE_MS);

/// What core 1 publishes for the GET handlers on core 0 (design D1): the charger's state, the
/// time it was read at and the installer maximum in force, all from one [`Snapshot::read`]. The
/// `stale` flags are those of `read_at_ms`; `state_doc` ages every reading and countdown to the
/// time it is served, so a snapshot that core 1 stopped refreshing cannot look fresh.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot {
    pub state: ChargerState,
    pub read_at_ms: u64,
    /// `Charger::config().installer_max_ma`: 0 before commissioning or with an unreadable record.
    pub installer_max_ma: u32,
}

impl Snapshot {
    /// Core 1: read the charger once, at `now_ms`.
    pub fn read(charger: &Charger, now_ms: u64) -> Snapshot {
        Snapshot {
            state: charger.state(now_ms),
            read_at_ms: now_ms,
            installer_max_ma: charger.config().installer_max_ma,
        }
    }
}

fn outdated<T>(v: Option<Value<T>>) -> Option<Value<T>> {
    v.map(|v| Value { stale: true, ..v })
}

/// The state document of a published snapshot, served at `now_ms`. Ages and `resume_in_ms` run
/// from `now_ms`. When the snapshot is more than [`SNAPSHOT_MAX_AGE_MS`] old, every measurement
/// is `stale: true` and the status is `unknown`, as for a link that is down; the other fields
/// (`link`, `requested`, `permitted_ma`, gates) stay as of that last snapshot, and `status:
/// unknown` overrides them (see the contract).
///
/// Not inlined: the HTTP render and the MQTT observation share the one copy.
#[inline(never)]
pub fn state_doc(snapshot: &Snapshot, now_ms: u64, ctx: &StateContext) -> StateDoc {
    let Snapshot {
        state: mut s,
        read_at_ms,
        installer_max_ma,
    } = *snapshot;
    let snapshot_old = now_ms.saturating_sub(read_at_ms) > SNAPSHOT_MAX_AGE_MS;
    if snapshot_old {
        s.status = ChargeStatus::Unknown;
        s.measured_current_ma = outdated(s.measured_current_ma);
        s.temperature_dc = outdated(s.temperature_dc);
        s.power_w = outdated(s.power_w);
        // A vehicle seen by a snapshot that core 1 stopped refreshing is not a vehicle seen now
        // (F45): unknown, like the status.
        s.vehicle_connected = None;
        s.vehicle_wake = None;
        s.controller_capacity_ma = outdated(s.controller_capacity_ma);
        s.temperature_limited_a = None;
        s.cable_at_least_a = None;
    }
    // The same rule at serve time: the reading behind the flag may age out between the snapshot
    // and now, within the snapshot's own age bound. A flag without a bound is not shown.
    if s.vehicle_fresh_until_ms.is_none_or(|until| now_ms > until) {
        s.vehicle_connected = None;
        s.cable_at_least_a = None;
    }
    let mut closed_gates = Vec::new();
    for gate in s.closed.iter() {
        // Cannot fail: the vector holds every gate.
        let _ = closed_gates.push(gate_name(gate));
    }
    let (requested_kind, requested_ma) = match s.requested {
        ControllerTarget::Run { current_a } => ("run", Some(u32::from(current_a) * 1000)),
        ControllerTarget::Pause => ("pause", None),
    };
    let (clock_state, last_sync_age_s) = match ctx.clock {
        ClockStatus::Unset => ("unset", None),
        ClockStatus::Synced { last_sync_age_s } => ("synced", Some(last_sync_age_s)),
    };
    StateDoc {
        seq: s.seq,
        link: link_name(s.link),
        status: status(s.status),
        mode: mode_name(s.settings.mode),
        limits: LimitsDoc {
            permanent_ma: s.settings.permanent_ma,
            temporary: s.settings.temporary.map(|t| TemporaryDoc {
                limit_ma: t.limit_ma,
                until_unix_s: t.until_unix_s,
            }),
            user_limit_ma: s.user_limit_ma,
            installer_max_ma,
            controller_max_ma: s.controller_max_ma.map(|v| v.value),
            permitted_ma: whole_amps(s.permitted_ma),
            binding: cap_name(s.binding),
            caps: CapsDoc::of(&s.caps),
            cable_at_least_ma: s.cable_at_least_a.map(|a| u32::from(a) * 1000),
            temperature_ma: s.temperature_limited_a.map(|a| u32::from(a) * 1000),
        },
        settings_rev: s.settings_rev,
        session_limit: ctx.session_limit.map(SessionLimitDoc::of),
        vehicle: vehicle_doc(&ctx.vehicle, now_ms),
        boost: ctx.schedule.boost.map(|b| BoostDoc::of(b, now_ms)),
        schedule: schedule_doc(ctx),
        closed_gates,
        rfid: ctx.rfid.name(now_ms),
        remote_start: ctx.rfid.remote_start,
        requested: RequestedDoc {
            kind: requested_kind,
            current_ma: requested_ma,
        },
        measurements: MeasurementsDoc {
            current_ma: measurement(s.measured_current_ma, now_ms),
            voltage_mv: voltage_doc(s.voltage, now_ms, snapshot_old),
            voltage_source: match s.voltage.source {
                VoltageSource::Measured { .. } => "measured",
                VoltageSource::Nominal => "nominal",
            },
            temperature_ddegc: measurement(s.temperature_dc, now_ms),
            power_w: measurement(s.power_w, now_ms),
            controller_capacity_ma: measurement(s.controller_capacity_ma, now_ms),
        },
        energy: ctx.energy,
        vehicle_connected: s.vehicle_connected,
        vehicle_wake: s.vehicle_wake.map(|wake| match wake {
            VehicleWake::Waking => "waking",
            VehicleWake::NoAnswer => "no_answer",
            VehicleWake::Short => "short",
        }),
        resume_in_ms: s.resume_at_ms.map(|t| t.saturating_sub(now_ms)),
        button_owned: s.button_owned,
        events_dropped: s.events_dropped,
        clock: ClockDoc {
            state: clock_state,
            last_sync_age_s,
        },
        installer: InstallerDoc {
            pin_status: match ctx.pin_status {
                PinStatus::Unclaimed => "unclaimed",
                PinStatus::Claimed => "claimed",
                PinStatus::RecoveryRequired => "recovery_required",
            },
            commissioned: ctx.commissioned,
            limits_rev: ctx.limits_rev,
            system_rev: ctx.system_rev,
            shedding_rev: ctx.shedding_rev,
            solar_rev: ctx.solar_rev,
        },
        shedding: shedding_doc(s.shedding, &ctx.shedding, now_ms),
        solar: solar_doc(&ctx.solar, now_ms, snapshot_old),
        warnings: warning_names(
            ctx,
            s.temperature_limited_a.is_some(),
            s.voltage_check_disabled,
        ),
        firmware_update: ctx.firmware_update,
    }
}

/// Flash sector erases since boot, by partition (change `m1-firmware-integration` task 7.2): RAM
/// counters, never stored, so a unit shows its wear rate. `other` is every sector outside the
/// three (the test images' flash churn).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct FlashErases {
    pub nvs: u32,
    pub otadata: u32,
    pub app: u32,
    pub other: u32,
}

/// `info.controller`: the version strings of the last `$GV` reading (`m1-web-ui` A5) and the health
/// of the same publish (`m3-controller-health` D3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ControllerVersion<'a> {
    pub firmware: &'a str,
    pub rapi: &'a str,
    #[serde(serialize_with = "health_doc")]
    pub health: ControllerHealth,
}

#[derive(Serialize)]
struct HealthDoc {
    fault_counts: Option<FaultCountsDoc>,
    safety_checks: SafetyChecksDoc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct FaultCountsDoc {
    gfci: u32,
    ground: u32,
    stuck_relay: u32,
}

impl From<FaultCounters> for FaultCountsDoc {
    fn from(c: FaultCounters) -> Self {
        Self {
            gfci: c.gfi_trips,
            ground: c.no_ground_trips,
            stuck_relay: c.stuck_relay_trips,
        }
    }
}

/// `true` on, `false` off, `null` not reported.
pub(crate) fn check_value(state: CheckState) -> Option<bool> {
    match state {
        CheckState::On => Some(true),
        CheckState::Off => Some(false),
        CheckState::NotReported => None,
    }
}

/// The names are those of the `warning` event.
#[derive(Serialize)]
struct SafetyChecksDoc {
    diode: Option<bool>,
    vent: Option<bool>,
    ground: Option<bool>,
    stuck_relay: Option<bool>,
    gfi_self_test: Option<bool>,
    temperature: Option<bool>,
    over_current: Option<bool>,
    boot_lock: Option<bool>,
}

fn health_doc<S: Serializer>(health: &ControllerHealth, serializer: S) -> Result<S::Ok, S::Error> {
    // In `SafetyCheck::ALL` order, which `ControllerHealth::checks` keeps.
    let [diode, vent, ground, stuck_relay, gfi_self_test, temperature, over_current, boot_lock] =
        health.checks.map(|(_, state)| check_value(state));
    HealthDoc {
        fault_counts: health.fault_counters.map(FaultCountsDoc::from),
        safety_checks: SafetyChecksDoc {
            diode,
            vent,
            ground,
            stuck_relay,
            gfi_self_test,
            temperature,
            over_current,
            boot_lock,
        },
    }
    .serialize(serializer)
}

/// The station link as the `wifi` task last published it (`m1-web-ui` A6). `ssid` is what the
/// installer stored (valid UTF-8, at most 32 bytes by `config`'s validation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationLink<'a> {
    pub ssid: &'a str,
    pub ipv4: [u8; 4],
    pub rssi_dbm: i8,
}

/// The access point while it is up: its generated SSID and the stations associated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AccessPointLink<'a> {
    pub ssid: &'a str,
    pub clients: u8,
}

/// Why a Wi-Fi join failed (`m1-setup-network` D5), as `info.network.join.reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinReason {
    NotFound,
    WrongPassword,
    NoAddress,
    NotSaved,
    Failed,
}

/// The latest Wi-Fi join of this boot as the `wifi` task published it. The number and the state
/// are one value, so an outcome can never be shown under another join's number (I9), and only a
/// failure has a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinView {
    Joining { join: u32 },
    Joined { join: u32 },
    Failed { join: u32, reason: JoinReason },
}

impl From<config::wifi::JoinReason> for JoinReason {
    fn from(reason: config::wifi::JoinReason) -> Self {
        use config::wifi::JoinReason as R;
        match reason {
            R::NotFound => JoinReason::NotFound,
            R::WrongPassword => JoinReason::WrongPassword,
            R::NoAddress => JoinReason::NoAddress,
            R::NotSaved => JoinReason::NotSaved,
            R::Failed => JoinReason::Failed,
        }
    }
}

/// The `wifi` task's join status (`config::wifi::JoinMailbox::status`), read as one value.
impl From<config::wifi::JoinStatus> for JoinView {
    fn from(status: config::wifi::JoinStatus) -> Self {
        use config::wifi::JoinState as S;
        let join = status.n;
        match status.state {
            S::Joining => JoinView::Joining { join },
            S::Joined => JoinView::Joined { join },
            S::Failed(reason) => JoinView::Failed {
                join,
                reason: reason.into(),
            },
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum JoinStateDoc {
    Joining,
    Joined,
    Failed,
}

#[derive(Serialize)]
struct JoinDoc {
    join: u32,
    state: JoinStateDoc,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<JoinReason>,
}

impl From<JoinView> for JoinDoc {
    fn from(view: JoinView) -> Self {
        let (join, state, reason) = match view {
            JoinView::Joining { join } => (join, JoinStateDoc::Joining, None),
            JoinView::Joined { join } => (join, JoinStateDoc::Joined, None),
            JoinView::Failed { join, reason } => (join, JoinStateDoc::Failed, Some(reason)),
        };
        JoinDoc {
            join,
            state,
            reason,
        }
    }
}

/// What `info.network` shows. There is no field for a password, by construction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetworkView<'a> {
    pub station: Option<StationLink<'a>>,
    pub access_point: Option<AccessPointLink<'a>>,
    /// `None` until a join is requested in this boot.
    pub join: Option<JoinView>,
}

#[derive(Serialize)]
struct StationDoc<'a> {
    ssid: &'a str,
    ipv4: String<15>,
    rssi_dbm: i8,
}

#[derive(Serialize)]
struct NetworkDoc<'a> {
    station: Option<StationDoc<'a>>,
    access_point: Option<AccessPointLink<'a>>,
    join: Option<JoinDoc>,
}

/// What `info` shows of the settings, so that a page needs no route of another page for it
/// (`m3-settings-by-subject` D6, D9).
#[derive(Debug, Clone, Copy)]
pub struct SettingsView<'a> {
    pub hostname: &'a str,
    /// The pages open now: `InstallerAuth::open_pages`.
    pub open_pages: Pages,
    /// `ConfigManager::chosen_phases`.
    pub phases: Option<u8>,
}

fn page_names<S: Serializer>(pages: &Pages, s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(pages.names())
}

/// `GET /api/v1/info`.
#[derive(Serialize)]
pub struct InfoDoc<'a> {
    api_version: &'static str,
    firmware_version: &'a str,
    build: &'a str,
    device_id: String<12>,
    hostname: &'a str,
    flash_erases: FlashErases,
    controller: Option<ControllerVersion<'a>>,
    network: NetworkDoc<'a>,
    #[serde(serialize_with = "page_names")]
    open_pages: Pages,
    phases: Option<u8>,
    /// Absent until the packs of the flash were read (`m6-language-packs` D2).
    #[serde(skip_serializing_if = "Option::is_none")]
    languages: Option<&'a [LanguageDoc]>,
}

/// One language that Nova keeps: a copy, the list can change while the document is rendered.
#[derive(Serialize)]
pub struct LanguageDoc {
    pub code: &'static str,
    /// `info.build` of the image that stored it.
    pub version: String<48>,
}

impl<'a> InfoDoc<'a> {
    /// With the languages kept; `None` while they are not read.
    pub fn with_languages(mut self, languages: Option<&'a [LanguageDoc]>) -> Self {
        self.languages = languages;
        self
    }
}

fn ipv4_text(octets: [u8; 4]) -> String<15> {
    use core::fmt::Write;
    let mut out = String::new();
    // Cannot fail: four numbers of at most three digits and three dots are 15 bytes.
    let _ = write!(
        out,
        "{}.{}.{}.{}",
        octets[0], octets[1], octets[2], octets[3]
    );
    out
}

/// `mac` is the factory MAC, shown as 12 lowercase hex digits (design D3).
pub fn info_doc<'a>(
    firmware_version: &'a str,
    build: &'a str,
    mac: [u8; 6],
    settings: SettingsView<'a>,
    flash_erases: FlashErases,
    controller: Option<ControllerVersion<'a>>,
    network: NetworkView<'a>,
) -> InfoDoc<'a> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut device_id = String::new();
    for byte in mac {
        for nibble in [byte >> 4, byte & 0xf] {
            // Cannot fail: six bytes give twelve digits, the capacity.
            let _ = device_id.push(char::from(HEX[usize::from(nibble)]));
        }
    }
    InfoDoc {
        api_version: API_VERSION,
        firmware_version,
        build,
        device_id,
        hostname: settings.hostname,
        flash_erases,
        controller,
        network: NetworkDoc {
            station: network.station.map(|s| StationDoc {
                ssid: s.ssid,
                ipv4: ipv4_text(s.ipv4),
                rssi_dbm: s.rssi_dbm.clamp(
                    crate::wifi_scan::RSSI_MIN_DBM,
                    crate::wifi_scan::RSSI_MAX_DBM,
                ),
            }),
            access_point: network.access_point,
            join: network.join.map(JoinDoc::from),
        },
        open_pages: settings.open_pages,
        phases: settings.phases,
        languages: None,
    }
}
