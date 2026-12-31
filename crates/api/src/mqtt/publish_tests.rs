//! Scenarios of the spec `mqtt` for the topics, and properties of the scheduler.

use std::string::{String, ToString};
use std::vec::Vec;

use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::{
    BoostView, ChargeStatus, Charger, ChargerConfig, LimitValue, LinkStatus, PauseCause,
    RfidAccess, ScheduleStatus, SessionLimit, SessionLimitView, TemporarySetting, UserSettings,
    Value, VehicleStatus, VehicleValue,
};
use evse_core::constraints::{Gate, Gates};
use evse_core::schedule::{Schedule, Slot, Slots};
use evse_core::solar::{self, SolarStatus};
use proptest::prelude::*;

use super::*;
use crate::state::{
    EnergyView, RfidView, ScheduleView, SheddingView, SolarView, VehicleView, SNAPSHOT_MAX_AGE_MS,
};

/// What core 1 publishes and core 0 knows, from which each step observes.
struct Rig {
    snapshot: Snapshot,
    ctx: StateContext,
    schedule: Schedule,
    unix_s: Option<u64>,
    held_above_ma: Option<u32>,
    scheduler: Scheduler,
}

impl Rig {
    fn new() -> Rig {
        let cfg = ChargerConfig::new(32_000);
        let mut snapshot = Snapshot::read(&Charger::new(cfg, UserSettings::defaults(&cfg)), 0);
        snapshot.state.status = ChargeStatus::Connected;
        snapshot.state.link = LinkStatus::Up;
        snapshot.state.closed = Gates::NONE;
        Rig {
            snapshot,
            ctx: StateContext {
                clock: ClockStatus::Unset,
                clock_jumped: false,
                storage_read_only: false,
                pin_status: PinStatus::Claimed,
                commissioned: true,
                warnings: Warnings::default(),
                firmware_update: None,
                last_update_failed: false,
                safety_check_disabled: false,
                limits_rev: 0,
                system_rev: 0,
                shedding_rev: 0,
                shedding: SheddingView::EMPTY,
                solar_rev: 0,
                solar: SolarView::EMPTY,
                session_limit: None,
                schedule_enabled: false,
                schedule_rev: 0,
                schedule: ScheduleView::EMPTY,
                vehicle: VehicleView::EMPTY,
                energy: EnergyView::default(),
                rfid: RfidView::FREE,
            },
            schedule: Schedule::default(),
            unix_s: None,
            held_above_ma: None,
            scheduler: Scheduler::new(),
        }
    }

    /// The observation at `now_ms` of a snapshot just published.
    fn observe(&mut self, now_ms: u64) -> Observation {
        self.snapshot.read_at_ms = now_ms;
        self.observe_as_is(now_ms)
    }

    fn observe_as_is(&self, now_ms: u64) -> Observation {
        let mut o = observe(
            &self.snapshot,
            now_ms,
            &self.ctx,
            &self.schedule,
            self.unix_s,
            Some(-60),
        );
        o.current_limit_max_ma = self.held_above_ma;
        o
    }

    fn drain_obs(&mut self, now_ms: u64, o: &Observation) -> Vec<(Topic, String)> {
        let mut out = Vec::new();
        while let Some(topic) = self.scheduler.next_due(now_ms, o) {
            let mut payload = String::new();
            self.scheduler
                .write(topic, now_ms, o, &mut payload)
                .unwrap();
            out.push((topic, payload));
            assert!(out.len() <= TOPICS.len(), "{topic:?} is due again at once");
        }
        out
    }

    /// Everything due at `now_ms`.
    fn drain(&mut self, now_ms: u64) -> Vec<(Topic, String)> {
        let o = self.observe(now_ms);
        self.drain_obs(now_ms, &o)
    }

    /// The payloads of `topic` published by a step every `step_ms` over `[from, to)`.
    fn publications_of(
        &mut self,
        topic: Topic,
        from: u64,
        to: u64,
        step_ms: u64,
    ) -> Vec<(u64, String)> {
        (from..to)
            .step_by(step_ms as usize)
            .flat_map(|now| {
                self.drain(now)
                    .into_iter()
                    .filter(|(t, _)| *t == topic)
                    .map(move |(_, p)| (now, p))
            })
            .collect()
    }

    fn payload(&mut self, topic: Topic) -> String {
        let o = self.observe(0);
        let mut s = String::new();
        write_payload(topic, &o, &mut s).unwrap();
        s
    }

    fn current(&mut self, ma: i32) {
        self.snapshot.state.measured_current_ma = Some(Value {
            value: ma,
            observed_at_ms: 0,
            stale: false,
        });
    }
}

fn get(out: &[(Topic, String)], topic: Topic) -> Option<&str> {
    out.iter()
        .find(|(t, _)| *t == topic)
        .map(|(_, p)| p.as_str())
}

#[test]
fn scenario_fast_changing_current() {
    let mut rig = Rig::new();
    let mut published = 0;
    for second in 0..60 {
        rig.current(6_000 + second);
        let now = second as u64 * 1000;
        published += get(&rig.drain(now), Topic::CurrentMa).iter().count();
    }
    assert_eq!(published, 12);
}

#[test]
fn scenario_two_limits_in_a_row() {
    let mut rig = Rig::new();
    rig.drain(0);
    // The first command at 10 s, the second 2 s later, each freeing the settings.
    for (at, limit) in [(10_000, 16_000), (12_000, 20_000)] {
        rig.snapshot.state.settings.permanent_ma = limit;
        rig.scheduler.free_settings();
        let out = rig.publications_of(Topic::CurrentLimitMa, at, at + 2_000, 100);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0].1, limit.to_string());
    }
}

#[test]
fn a_freed_setting_waits_a_second_and_is_free_once() {
    let mut rig = Rig::new();
    rig.drain(0);
    rig.scheduler.free_settings();
    rig.snapshot.state.settings.permanent_ma = 7_000;
    assert_eq!(get(&rig.drain(999), Topic::CurrentLimitMa), None);
    rig.scheduler.free_settings();
    assert_eq!(get(&rig.drain(1_000), Topic::CurrentLimitMa), Some("7000"));
    rig.snapshot.state.settings.permanent_ma = 8_000;
    assert_eq!(get(&rig.drain(5_999), Topic::CurrentLimitMa), None);
    assert_eq!(get(&rig.drain(6_000), Topic::CurrentLimitMa), Some("8000"));
}

#[test]
fn scenario_stale_snapshot() {
    let mut rig = Rig::new();
    rig.current(16_000);
    rig.snapshot.state.status = ChargeStatus::Charging;
    rig.snapshot.state.temperature_dc = Some(Value {
        value: 250,
        observed_at_ms: 0,
        stale: false,
    });
    rig.ctx.energy.session_wh = 7;
    let o = rig.observe_as_is(SNAPSHOT_MAX_AGE_MS + 1);
    let out = rig.drain_obs(SNAPSHOT_MAX_AGE_MS + 1, &o);
    assert_eq!(out[0], (Topic::Status, "unknown".to_string()));
    for topic in [
        Topic::PauseReason,
        Topic::ResumeIn,
        Topic::VehicleConnected,
        Topic::CurrentMa,
        Topic::PowerW,
        Topic::VoltageMv,
        Topic::TemperatureDdegc,
    ] {
        assert_eq!(get(&out, topic), Some("None"), "{topic:?}");
    }
    // The settings and what was counted keep their value.
    assert_eq!(get(&out, Topic::Mode), Some("normal"));
    assert_eq!(get(&out, Topic::SessionWh), Some("7"));
}

#[test]
fn a_status_unknown_with_a_fresh_snapshot_keeps_the_voltage() {
    let mut rig = Rig::new();
    rig.current(16_000);
    rig.snapshot.state.status = ChargeStatus::Unknown;
    assert_eq!(rig.payload(Topic::CurrentMa), "None");
    assert_ne!(rig.payload(Topic::VoltageMv), "None");
}

#[test]
fn scenario_value_known_again() {
    let mut rig = Rig::new();
    assert_eq!(get(&rig.drain(0), Topic::CurrentMa), Some("None"));
    rig.current(16_000);
    assert_eq!(get(&rig.drain(5_000), Topic::CurrentMa), Some("16000"));
}

#[test]
fn scenario_paused_by_the_user() {
    let mut rig = Rig::new();
    rig.snapshot.state.status = ChargeStatus::Paused {
        cause: PauseCause::UserPause,
    };
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::Status), Some("paused"));
    assert_eq!(get(&out, Topic::PauseReason), Some("user_pause"));
}

#[test]
fn scenario_charging() {
    let mut rig = Rig::new();
    rig.snapshot.state.status = ChargeStatus::Charging;
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::PauseReason), Some("none"));
    assert_eq!(get(&out, Topic::ClosedGates), Some("none"));
}

#[test]
fn scenario_boost_until_unplugged() {
    let mut rig = Rig::new();
    rig.ctx.schedule.boost = Some(BoostView { until_ms: None });
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::Boost), Some("ON"));
    assert_eq!(get(&out, Topic::BoostLeftS), Some("None"));
}

fn session_limit(value: LimitValue, used: u32) -> Option<SessionLimitView> {
    Some(SessionLimitView {
        limit: SessionLimit {
            value,
            from: 0,
            reached: false,
        },
        used,
    })
}

#[test]
fn scenario_time_limit() {
    let mut rig = Rig::new();
    rig.ctx.session_limit = session_limit(LimitValue::DurationS(7_200), 1_800);
    let out = rig.drain(0);
    for (topic, payload) in [
        (Topic::SessionLimitKind, "time"),
        (Topic::SessionLimitS, "7200"),
        (Topic::SessionLimitUsedS, "1800"),
        (Topic::SessionLimitWh, "0"),
        (Topic::SessionLimitUsedWh, "0"),
        (Topic::SessionLimitReached, "OFF"),
    ] {
        assert_eq!(get(&out, topic), Some(payload), "{topic:?}");
    }
}

/// A limit or a Boost that is not in force, and a temporary limit.
#[test]
fn limits_not_in_force_read_zero_and_the_temporary_limit_needs_the_clock() {
    let mut rig = Rig::new();
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::TemporaryLimitMa), Some("0"));
    assert_eq!(get(&out, Topic::TemporaryLimitLeftS), Some("0"));
    assert_eq!(get(&out, Topic::Boost), Some("OFF"));
    assert_eq!(get(&out, Topic::BoostLeftS), Some("0"));
    assert_eq!(get(&out, Topic::SessionLimitKind), Some("none"));

    rig.snapshot.state.settings.temporary = Some(TemporarySetting {
        limit_ma: 10_000,
        set_at_unix_s: 1_000,
        until_unix_s: 2_000,
    });
    assert_eq!(rig.payload(Topic::TemporaryLimitLeftS), "None");
    rig.unix_s = Some(1_400);
    assert_eq!(rig.payload(Topic::TemporaryLimitLeftS), "600");
    assert_eq!(rig.payload(Topic::TemporaryLimitMa), "10000");
}

/// The topics of `quantities` are set, and no value of the car is available yet.
fn car(quantities: &[Quantity], range_unit: RangeUnit) -> VehicleView {
    VehicleView {
        sources: quantities.iter().fold(0, |bits, q| bits | 1 << q.index()),
        status: VehicleStatus {
            range_unit,
            ..VehicleStatus::default()
        },
    }
}

fn told(value: u32) -> Option<VehicleValue> {
    Some(VehicleValue {
        value,
        received_at_ms: Some(0),
    })
}

const VEHICLE_TOPICS: [Topic; 6] = [
    Topic::VehicleSocPct,
    Topic::VehicleRange,
    Topic::VehicleChargeTimeLeftS,
    Topic::VehicleChargeLimitPct,
    Topic::SessionLimitSocPct,
    Topic::SessionLimitRange,
];

/// `62.4` on the topic of the car is 62 in the charger's view (`evse-core`).
#[test]
fn scenario_limit_at_eighty_percent() {
    let mut rig = Rig::new();
    rig.ctx.vehicle = car(&[Quantity::VehicleSoc], RangeUnit::Km);
    rig.ctx.vehicle.status.soc_pct = told(62);
    rig.ctx.session_limit = session_limit(LimitValue::SocPct(80), 0);
    let out = rig.drain(0);
    for (topic, payload) in [
        (Topic::SessionLimitKind, "soc"),
        (Topic::SessionLimitSocPct, "80"),
        (Topic::VehicleSocPct, "62"),
        (Topic::SessionLimitWh, "0"),
        (Topic::SessionLimitUsedWh, "0"),
        (Topic::SessionLimitS, "0"),
        (Topic::SessionLimitUsedS, "0"),
    ] {
        assert_eq!(get(&out, topic), Some(payload), "{topic:?}");
    }
}

/// The charger's view has no value any more after 86400 s (`evse-core`).
#[test]
fn scenario_car_silent() {
    let mut rig = Rig::new();
    rig.ctx.vehicle = car(&Quantity::VEHICLE, RangeUnit::Km);
    let out = rig.drain(0);
    for topic in [
        Topic::VehicleSocPct,
        Topic::VehicleRange,
        Topic::VehicleChargeTimeLeftS,
        Topic::VehicleChargeLimitPct,
    ] {
        assert_eq!(get(&out, topic), Some("None"), "{topic:?}");
    }
    // The limits are settings: none is in force.
    assert_eq!(get(&out, Topic::SessionLimitSocPct), Some("0"));
    assert_eq!(get(&out, Topic::SessionLimitRange), Some("0"));
}

#[test]
fn scenario_nothing_set() {
    let mut rig = Rig::new();
    // A limit that was set before its topic was emptied brings no topic back.
    rig.ctx.session_limit = session_limit(LimitValue::SocPct(80), 0);
    let out = rig.drain(0);
    assert!(out.iter().all(|(t, _)| !VEHICLE_TOPICS.contains(t)));
    assert_eq!(get(&out, Topic::SessionLimitKind), Some("soc"));
}

#[test]
fn each_topic_of_the_car_exists_with_its_own_setting() {
    for (quantity, topics) in [
        (
            Quantity::VehicleSoc,
            &[Topic::VehicleSocPct, Topic::SessionLimitSocPct][..],
        ),
        (
            Quantity::VehicleRange,
            &[Topic::VehicleRange, Topic::SessionLimitRange],
        ),
        (
            Quantity::VehicleChargeTimeLeft,
            &[Topic::VehicleChargeTimeLeftS],
        ),
        (
            Quantity::VehicleChargeLimit,
            &[Topic::VehicleChargeLimitPct],
        ),
    ] {
        let mut rig = Rig::new();
        rig.ctx.vehicle = car(&[quantity], RangeUnit::Km);
        let mut got: Vec<Topic> = rig.drain(0).into_iter().map(|(t, _)| t).collect();
        got.retain(|t| VEHICLE_TOPICS.contains(t));
        got.sort_by_key(|t| *t as usize);
        assert_eq!(got, topics, "{quantity:?}");
    }
}

/// The unit may have changed since the limit was set: never a number of the other unit.
#[test]
fn a_limit_in_range_reads_in_its_own_unit_only() {
    for (unit, limit, expected) in [
        (RangeUnit::Km, LimitValue::RangeKm(300), "300"),
        (RangeUnit::Mi, LimitValue::RangeMi(200), "200"),
        (RangeUnit::Mi, LimitValue::RangeKm(300), "None"),
        (RangeUnit::Km, LimitValue::RangeMi(200), "None"),
    ] {
        let mut rig = Rig::new();
        rig.ctx.vehicle = car(&[Quantity::VehicleRange], unit);
        rig.ctx.vehicle.status.range = told(150);
        rig.ctx.session_limit = session_limit(limit, 0);
        let out = rig.drain(0);
        assert_eq!(get(&out, Topic::SessionLimitKind), Some("range"));
        assert_eq!(get(&out, Topic::SessionLimitRange), Some(expected));
        assert_eq!(get(&out, Topic::VehicleRange), Some("150"));
    }
}

#[test]
fn the_charge_time_left_of_the_car_is_refreshed_not_followed() {
    let mut rig = Rig::new();
    rig.ctx.vehicle = car(&[Quantity::VehicleChargeTimeLeft], RangeUnit::Km);
    let topic = Topic::VehicleChargeTimeLeftS;
    rig.ctx.vehicle.status.charge_ends_at_ms = Some(3_600_000);
    let out = rig.publications_of(topic, 0, 60_000, 500);
    assert_eq!(out, [(0, "3600".to_string())]);
    // The car tells another end, then nothing: `None`, not the `0` of the other remaining times.
    rig.ctx.vehicle.status.charge_ends_at_ms = Some(1_860_000);
    assert_eq!(get(&rig.drain(60_000), topic), Some("1800"));
    rig.ctx.vehicle.status.charge_ends_at_ms = None;
    assert_eq!(get(&rig.drain(65_000), topic), Some("None"));
    // The same once the time has run out.
    rig.ctx.vehicle.status.charge_ends_at_ms = Some(70_000);
    assert_eq!(rig.drain(70_000).len(), 0);
}

#[test]
fn scenario_options_off() {
    let mut rig = Rig::new();
    let out = rig.drain(0);
    let optional: Vec<_> = Topic::ALL
        .into_iter()
        .filter(|t| TOPICS[*t as usize].cond != Cond::Always)
        .collect();
    assert_eq!(optional.len(), 24);
    assert!(out.iter().all(|(t, _)| !optional.contains(t)), "{out:?}");
    assert_eq!(out.len(), TOPICS.len() - optional.len());
}

fn solar_on() -> SolarView {
    SolarView(SolarStatus {
        enabled: true,
        state: solar::State::Following,
        hold_until_ms: None,
        grid_power_w: Some(-1_200),
        battery_power_w: None,
        solar_power_w: Some(1_200),
    })
}

#[test]
fn solar_shedding_and_schedule_topics_follow_their_options() {
    use evse_core::shedding::inputs::InputStatus;
    use evse_core::shedding::shedder::{InputView, SheddingState, SheddingStatus};

    let mut rig = Rig::new();
    rig.ctx.solar = solar_on();
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::SolarState), Some("following"));
    assert_eq!(get(&out, Topic::SolarReason), Some("none"));
    assert_eq!(get(&out, Topic::SolarHoldLeftS), Some("0"));
    assert_eq!(get(&out, Topic::SolarCurrentMa), Some("None"));
    assert_eq!(get(&out, Topic::GridPowerW), Some("-1200"));
    assert_eq!(get(&out, Topic::BatteryPowerW), Some("None"));
    assert_eq!(get(&out, Topic::SheddingState), None);

    // Load shedding alone: the grid power is that of its input, and only while it is live.
    let mut rig = Rig::new();
    rig.snapshot.state.shedding = SheddingStatus {
        state: SheddingState::Active,
        power_limit_w: Some(9_000),
        overrun_signal: false,
    };
    rig.ctx.shedding.0[0] = Some(InputView {
        status: InputStatus::Live,
        reading: Some((2_500_000, 0)),
        retained: false,
    });
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::SheddingState), Some("active"));
    assert_eq!(get(&out, Topic::SheddingPowerLimitW), Some("9000"));
    assert_eq!(get(&out, Topic::GridPowerW), Some("2500"));
    assert_eq!(get(&out, Topic::SolarState), None);
    let o = rig.observe_as_is(SNAPSHOT_MAX_AGE_MS + 1);
    let mut s = String::new();
    write_payload(Topic::GridPowerW, &o, &mut s).unwrap();
    assert_eq!(s, "None");
    // Solar on without a live grid reading of its own: still that of load shedding.
    rig.ctx.solar = solar_on();
    rig.ctx.solar.0.grid_power_w = None;
    assert_eq!(rig.payload(Topic::GridPowerW), "2500");
    rig.ctx.shedding.0[0] = Some(InputView {
        status: InputStatus::Stale,
        reading: Some((2_500_000, 0)),
        retained: false,
    });
    assert_eq!(rig.payload(Topic::GridPowerW), "None");
    rig.snapshot.state.shedding.overrun_signal = true;
    assert_eq!(rig.payload(Topic::SheddingReason), "overrun_signal");
}

/// A value of its own for every source: a topic that reads the source of another one fails.
#[test]
fn every_topic_publishes_its_own_source() {
    use evse_core::constraints::{CapSource, CapState, CapStatus};
    use evse_core::shedding::shedder::{Reason, SheddingState, SheddingStatus};
    use evse_core::shedding::Fallback;

    fn fresh<T>(value: T) -> Option<Value<T>> {
        Some(Value {
            value,
            observed_at_ms: 0,
            stale: false,
        })
    }
    let mut rig = Rig::new();
    let s = &mut rig.snapshot.state;
    s.status = ChargeStatus::Fault { state: 6 };
    s.link = LinkStatus::Syncing;
    s.settings = UserSettings {
        mode: evse_core::charger::Mode::Scheduled,
        permanent_ma: 21_000,
        temporary: Some(TemporarySetting {
            limit_ma: 11_000,
            set_at_unix_s: 500,
            until_unix_s: 1_500,
        }),
    };
    s.shedding = SheddingStatus {
        state: SheddingState::Fallback {
            kind: Fallback::Stop,
            reason: Reason::InputMissing,
        },
        power_limit_w: Some(9_100),
        overrun_signal: false,
    };
    s.permitted_ma = 13_000;
    s.binding = CapSource::Cable;
    for (source, ma) in [
        (CapSource::LoadShedding, 14_000),
        (CapSource::Solar, 15_000),
    ] {
        let cap = s.caps.iter_mut().find(|c| c.source == source).unwrap();
        *cap = CapStatus {
            source,
            state: CapState::Fresh { value_ma: ma },
        };
    }
    s.closed.insert(Gate::ControllerFault);
    s.measured_current_ma = fresh(16_100);
    s.power_w = fresh(3_700);
    s.voltage.value_mv = 231_000;
    s.temperature_dc = fresh(255);
    s.vehicle_connected = Some(true);
    s.vehicle_fresh_until_ms = Some(u64::MAX);
    s.resume_at_ms = Some(41_500);
    rig.snapshot.installer_max_ma = 25_000;
    rig.ctx.clock_jumped = true;
    rig.ctx.energy = EnergyView {
        session_wh: 101,
        session_charge_time_s: 102,
        session_open: true,
        total_wh: 103,
    };
    rig.ctx.session_limit = session_limit(LimitValue::EnergyWh(8_000), 104);
    rig.ctx.schedule.boost = Some(BoostView {
        until_ms: Some(105_000),
    });
    rig.ctx.solar = SolarView(SolarStatus {
        enabled: true,
        state: solar::State::NoData(solar::Reason::OptionOff),
        hold_until_ms: Some(106_000),
        grid_power_w: Some(107),
        battery_power_w: Some(108),
        solar_power_w: Some(109),
    });
    scheduled(&mut rig, 100, 102);
    rig.ctx.schedule.status.in_slot = Some(true);
    rig.schedule.goal_wh = Some(5_000);
    rig.unix_s = Some(1_390);
    rig.ctx.vehicle = car(&Quantity::VEHICLE, RangeUnit::Mi);
    rig.ctx.vehicle.status.soc_pct = told(62);
    rig.ctx.vehicle.status.range = told(312);
    rig.ctx.vehicle.status.charge_ends_at_ms = Some(111_000);
    rig.ctx.vehicle.status.charge_limit_pct = told(90);
    rig.ctx.rfid.access = RfidAccess::Granted;

    let out = rig.drain(0);
    let warnings = state_doc(&rig.snapshot, 0, &rig.ctx).warnings.join(",");
    let expected = [
        (Topic::Status, "fault"),
        (Topic::PauseReason, "none"),
        (Topic::ChargeEnabled, "ON"),
        (Topic::ResumeIn, "42"),
        (Topic::VehicleConnected, "ON"),
        (Topic::ClosedGates, "controller_fault"),
        (Topic::FaultCode, "6"),
        (Topic::Link, "syncing"),
        (Topic::Warnings, warnings.as_str()),
        (Topic::CurrentMa, "16100"),
        (Topic::PowerW, "3700"),
        (Topic::VoltageMv, "231000"),
        (Topic::TemperatureDdegc, "255"),
        (Topic::SessionWh, "101"),
        (Topic::SessionChargeTimeS, "102"),
        (Topic::TotalWh, "103"),
        (Topic::WifiRssiDbm, "-60"),
        (Topic::Mode, "scheduled"),
        (Topic::CurrentLimitMa, "21000"),
        (Topic::TemporaryLimitMa, "11000"),
        (Topic::TemporaryLimitLeftS, "110"),
        (Topic::PermittedMa, "13000"),
        (Topic::LimitedBy, "cable"),
        (Topic::InstallerMaxMa, "25000"),
        (Topic::Boost, "ON"),
        (Topic::BoostLeftS, "105"),
        (Topic::SessionLimitKind, "energy"),
        (Topic::SessionLimitWh, "8000"),
        (Topic::SessionLimitUsedWh, "104"),
        (Topic::SessionLimitS, "0"),
        (Topic::SessionLimitUsedS, "0"),
        (Topic::SessionLimitReached, "OFF"),
        (Topic::SolarState, "no_data"),
        (Topic::SolarReason, "option_off"),
        (Topic::SolarHoldLeftS, "106"),
        (Topic::SolarCurrentMa, "15000"),
        (Topic::SolarPowerW, "109"),
        (Topic::BatteryPowerW, "108"),
        (Topic::SheddingState, "fallback"),
        (Topic::SheddingReason, "input_missing"),
        (Topic::SheddingCurrentMa, "14000"),
        (Topic::SheddingPowerLimitW, "9100"),
        (Topic::GridPowerW, "107"),
        (Topic::ScheduleInSlot, "ON"),
        (Topic::ScheduleGoalReached, "OFF"),
        (Topic::ScheduleGoalWh, "5000"),
        (Topic::ScheduleNextChangeS, "120"),
        (Topic::ScheduleSlots, "none"),
        (Topic::Rfid, "granted"),
        (Topic::RemoteStart, "OFF"),
        (Topic::VehicleSocPct, "62"),
        (Topic::VehicleRange, "312"),
        (Topic::VehicleChargeTimeLeftS, "111"),
        (Topic::VehicleChargeLimitPct, "90"),
        (Topic::SessionLimitSocPct, "0"),
        (Topic::SessionLimitRange, "0"),
    ];
    assert_eq!(expected.map(|(t, _)| t), Topic::ALL);
    for (topic, payload) in expected {
        assert_eq!(get(&out, topic), Some(payload), "{topic:?}");
    }
    assert!(warnings.contains("clock"), "{warnings}");

    // The two flags that read `OFF` above.
    rig.ctx.schedule.status.goal_reached = true;
    rig.ctx.session_limit.as_mut().unwrap().limit.reached = true;
    assert_eq!(rig.payload(Topic::ScheduleGoalReached), "ON");
    assert_eq!(rig.payload(Topic::SessionLimitReached), "ON");
    assert_eq!(rig.payload(Topic::ChargeEnabled), "OFF");
}

/// A schedule that is on, with no slot running and the next one in `next_in_min`.
fn scheduled(rig: &mut Rig, now_minute: u16, next_minute: u32) {
    rig.ctx.schedule_enabled = true;
    rig.ctx.schedule.status = ScheduleStatus {
        in_slot: Some(false),
        goal_reached: false,
        now_minute: Some(now_minute),
        next_minute: Some(next_minute),
    };
}

#[test]
fn scenario_next_slot() {
    let mut rig = Rig::new();
    scheduled(&mut rig, 100, 220);
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::ScheduleInSlot), Some("OFF"));
    assert_eq!(get(&out, Topic::ScheduleNextChangeS), Some("7200"));
    assert_eq!(get(&out, Topic::ScheduleGoalReached), Some("OFF"));
    assert_eq!(get(&out, Topic::ScheduleGoalWh), Some("0"));
}

/// 22:05 in a slot from 22:00 whose start is delayed to 22:17.
#[test]
fn scenario_random_delay_of_a_start() {
    let mut rig = Rig::new();
    scheduled(&mut rig, 22 * 60 + 5, 22 * 60 + 17);
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::ScheduleInSlot), Some("OFF"));
    assert_eq!(get(&out, Topic::ScheduleNextChangeS), Some("720"));
}

/// Elapsing minute by minute is not a change; another end is.
#[test]
fn the_next_schedule_change_is_refreshed_not_followed() {
    let mut rig = Rig::new();
    let mut published = Vec::new();
    for second in 0..600u32 {
        scheduled(&mut rig, 100 + (second / 60) as u16, 220);
        published.extend(
            get(
                &rig.drain(u64::from(second) * 1000),
                Topic::ScheduleNextChangeS,
            )
            .map(|_| second),
        );
    }
    assert_eq!(published.len(), 10, "{published:?}");
    scheduled(&mut rig, 110, 225);
    assert_eq!(
        get(&rig.drain(600_000), Topic::ScheduleNextChangeS),
        Some("6900")
    );
}

#[test]
fn scenario_nights_and_week_end() {
    let mut rig = Rig::new();
    rig.schedule.slots = Slots::new(&[
        Slot {
            days: 0b001_1111,
            start_minute: 22 * 60,
            end_minute: 6 * 60,
        },
        Slot {
            days: 0b110_0000,
            start_minute: 0,
            end_minute: 0,
        },
    ])
    .unwrap();
    assert_eq!(
        rig.payload(Topic::ScheduleSlots),
        "12345 22:00-06:00,67 00:00-00:00"
    );
    rig.schedule.slots = Slots::default();
    assert_eq!(rig.payload(Topic::ScheduleSlots), "none");
}

#[test]
fn scenario_two_gates_closed() {
    let mut rig = Rig::new();
    rig.snapshot.state.closed.insert(Gate::ModeOff);
    rig.snapshot.state.closed.insert(Gate::HeartbeatUnavailable);
    assert_eq!(
        rig.payload(Topic::ClosedGates),
        "mode_off,heartbeat_unavailable"
    );
}

/// `m4-rfid`, "Permission missing": the switch can ask for On.
#[test]
fn scenario_permission_missing() {
    let mut rig = Rig::new();
    assert_eq!(rig.payload(Topic::ChargeEnabled), "ON");
    rig.snapshot.state.closed.insert(Gate::Rfid);
    assert_eq!(rig.payload(Topic::ChargeEnabled), "OFF");
    assert_eq!(rig.payload(Topic::ClosedGates), "rfid");
    rig.snapshot.state.status = ChargeStatus::Unknown;
    assert_eq!(rig.payload(Topic::ChargeEnabled), "None");
}

/// `m5-manual-start`, "Waiting for a manual start": the switch can ask for On.
#[test]
fn scenario_waiting_for_a_manual_start() {
    let mut rig = Rig::new();
    rig.snapshot.state.closed.insert(Gate::ManualStart);
    assert_eq!(rig.payload(Topic::ChargeEnabled), "OFF");
    assert_eq!(rig.payload(Topic::ClosedGates), "manual_start");
    rig.snapshot.state.status = ChargeStatus::Unknown;
    assert_eq!(rig.payload(Topic::ChargeEnabled), "None");
}

/// `m4-mqtt-badge-access`, "Start without a badge allowed", "Reader failed" and "Free access".
#[test]
fn scenario_topics_of_the_access_by_badge() {
    for (access, remote_start, expected) in [
        (RfidAccess::Free, false, None),
        (RfidAccess::Waiting, true, Some(("waiting", "ON"))),
        (RfidAccess::Waiting, false, Some(("waiting", "OFF"))),
        (RfidAccess::Granted, true, Some(("granted", "ON"))),
        (RfidAccess::ReaderError, true, Some(("reader_error", "ON"))),
        (
            RfidAccess::SettingsError,
            false,
            Some(("settings_error", "OFF")),
        ),
    ] {
        let mut rig = Rig::new();
        rig.ctx.rfid = RfidView {
            access,
            remote_start,
            unknown_badge_at_ms: None,
        };
        let out = rig.drain(0);
        assert_eq!(get(&out, Topic::Rfid), expected.map(|(code, _)| code));
        assert_eq!(get(&out, Topic::RemoteStart), expected.map(|(_, on)| on));
    }
    let mut rig = Rig::new();
    rig.ctx.rfid.access = RfidAccess::Waiting;
    rig.ctx.rfid.unknown_badge_at_ms = Some(0);
    assert_eq!(rig.payload(Topic::Rfid), "unknown_badge");
}

#[test]
fn scenario_every_warning_at_once() {
    let mut rig = Rig::new();
    rig.ctx.warnings = Warnings {
        installer_unreadable: true,
        user_settings_lost: true,
        system_unreadable: true,
        extra_host_names_dropped: true,
        settings_not_saved: true,
        installer_not_saved: true,
        reset_stalled: true,
        ap_password_default: true,
        energy_meter_unreadable: true,
        mqtt_config_unreadable: true,
    };
    rig.ctx.clock_jumped = true;
    rig.ctx.storage_read_only = true;
    rig.ctx.last_update_failed = true;
    rig.snapshot.state.voltage_check_disabled = true;
    let payload = rig.payload(Topic::Warnings);
    assert!(payload.len() <= CODES_MAX, "{}", payload.len());
    let codes: Vec<&str> = payload.split(',').collect();
    let all = state_doc(&rig.snapshot, 0, &rig.ctx).warnings;
    assert_eq!(all.len(), 14);
    assert_eq!(codes.last(), Some(&"more"));
    assert_eq!(codes[..codes.len() - 1], all[..codes.len() - 1]);
    // As many as fit: the next one would not.
    assert!(payload.len() + 1 + all[codes.len() - 1].len() > CODES_MAX);
}

/// Every length of list: whole codes, `more` only when the list is cut, never above 255 bytes.
#[test]
fn a_list_of_codes_is_cut_only_when_it_does_not_fit() {
    for (n, len) in (1..40).flat_map(|n| (1..30).map(move |len| (n, len))) {
        let code = "x".repeat(len);
        let list: Vec<&str> = core::iter::repeat_n(code.as_str(), n).collect();
        let mut out = String::new();
        codes(&mut out, &list).unwrap();
        assert!(out.len() <= CODES_MAX);
        let whole = list.join(",");
        if whole.len() <= CODES_MAX {
            assert_eq!(out, whole);
        } else {
            let kept = out.strip_suffix(",more").unwrap();
            assert!(kept.split(',').all(|c| c == code));
        }
    }
}

#[test]
fn scenario_boost_of_one_hour() {
    let mut rig = Rig::new();
    rig.drain(0);
    let mut published = Vec::new();
    for now in (10_000..3_700_000u64).step_by(500) {
        rig.ctx.schedule.boost = (now < 3_610_000).then_some(BoostView {
            until_ms: Some(3_610_000),
        });
        published.extend(get(&rig.drain(now), Topic::BoostLeftS).map(str::to_string));
    }
    assert!(published.len() <= 62, "{}", published.len());
    assert_eq!(published.first().map(String::as_str), Some("3600"));
    // The last of the Boost: the refreshes of the idle `0` go on every 60 s after it.
    let end = published.iter().position(|p| p == "0").unwrap();
    assert!(end < 62);
    assert!(published[end..].iter().all(|p| p == "0"));
}

#[test]
fn a_remaining_time_is_published_when_its_end_moves() {
    let mut rig = Rig::new();
    rig.ctx.schedule.boost = Some(BoostView {
        until_ms: Some(600_000),
    });
    rig.drain(0);
    let mut at = |until_ms, now| {
        rig.ctx.schedule.boost = Some(BoostView {
            until_ms: Some(until_ms),
        });
        get(&rig.drain(now), Topic::BoostLeftS).map(str::to_string)
    };
    assert_eq!(at(605_000, 10_000), None);
    assert_eq!(at(606_000, 15_000), Some("591".to_string()));
    assert_eq!(at(600_000, 20_000), Some("580".to_string()));
}

#[test]
fn scenario_charging_time() {
    let mut rig = Rig::new();
    rig.snapshot.state.status = ChargeStatus::Charging;
    let mut published = 0;
    for second in 0..600 {
        rig.ctx.energy.session_charge_time_s = second;
        let now = u64::from(second) * 1000;
        published += get(&rig.drain(now), Topic::SessionChargeTimeS)
            .iter()
            .count();
    }
    assert!((10..=11).contains(&published), "{published}");
    // The charge stops, then starts again: both are published, 5 s apart at least.
    for (now, status) in [
        (605_000, ChargeStatus::Connected),
        (610_000, ChargeStatus::Charging),
    ] {
        rig.snapshot.state.status = status;
        assert!(get(&rig.drain(now), Topic::SessionChargeTimeS).is_some());
    }
}

/// A count that goes down is a change; its refresh would show the old one for up to 60 s.
#[test]
fn a_time_limit_cleared_during_a_charge_reads_zero_within_5_s() {
    for next in [None, session_limit(LimitValue::DurationS(3_600), 0)] {
        let mut rig = Rig::new();
        rig.snapshot.state.status = ChargeStatus::Charging;
        rig.ctx.session_limit = session_limit(LimitValue::DurationS(7_200), 1_800);
        let out = rig.drain(0);
        assert_eq!(get(&out, Topic::SessionLimitUsedS), Some("1800"));
        rig.ctx.session_limit = session_limit(LimitValue::DurationS(7_200), 1_806);
        assert_eq!(get(&rig.drain(6_000), Topic::SessionLimitUsedS), None);
        rig.ctx.session_limit = next;
        let out = rig.publications_of(Topic::SessionLimitUsedS, 6_100, 11_100, 100);
        assert_eq!(out, [(6_100, "0".to_string())]);
    }
}

#[test]
fn a_round_starts_with_status_and_is_complete_once_every_topic_left() {
    let mut rig = Rig::new();
    let o = rig.observe(0);
    assert!(!rig.scheduler.round_complete(&o));
    assert_eq!(rig.scheduler.next_due(0, &o), Some(Topic::Status));
    let n = rig.drain_obs(0, &o).len();
    assert!(rig.scheduler.round_complete(&o));
    // A new session: `status` was published 2 s before, so the round waits for it.
    rig.drain(58_000);
    rig.snapshot.state.status = ChargeStatus::Charging;
    rig.drain(63_000);
    rig.scheduler.reset();
    assert!(rig.drain(65_000).is_empty());
    let out = rig.drain(68_000);
    assert_eq!(out[0].0, Topic::Status);
    assert_eq!(out.len(), n);
}

/// A broker so slow that one message goes out per second, and values that change all the time.
struct SlowBroker {
    rig: Rig,
    second: u32,
    /// When each topic last went out, and the longest it was silent, in s.
    last: [u32; COUNT],
    silent: [u32; COUNT],
}

impl SlowBroker {
    fn new() -> SlowBroker {
        let mut rig = Rig::new();
        rig.ctx.solar = solar_on();
        rig.snapshot.state.status = ChargeStatus::Charging;
        SlowBroker {
            rig,
            second: 0,
            last: [0; COUNT],
            silent: [0; COUNT],
        }
    }

    fn step(&mut self) -> Option<Topic> {
        let n = self.second;
        let rig = &mut self.rig;
        rig.current(6_000 + n as i32);
        rig.snapshot.state.permitted_ma = 6_000 + n;
        rig.snapshot.state.temperature_dc = Some(Value {
            value: n as i16,
            observed_at_ms: 0,
            stale: false,
        });
        rig.ctx.energy.session_wh = u64::from(n);
        rig.ctx.energy.total_wh = u64::from(n);
        rig.ctx.solar.0.grid_power_w = Some(n as i32);
        rig.ctx.solar.0.battery_power_w = Some(n as i32);
        rig.ctx.solar.0.solar_power_w = Some(n as i32);
        let now = u64::from(n) * 1000;
        let o = rig.observe(now);
        let topic = rig.scheduler.next_due(now, &o);
        if let Some(topic) = topic {
            let i = topic as usize;
            rig.scheduler
                .write(topic, now, &o, &mut String::new())
                .unwrap();
            self.silent[i] = self.silent[i].max(n - self.last[i]);
            self.last[i] = n;
        }
        self.second += 1;
        topic
    }

    /// The topic that was silent for the longest, the time since its last publication included.
    fn worst(&self) -> (u32, Topic) {
        Topic::ALL
            .into_iter()
            .filter(|t| matches!(TOPICS[*t as usize].cond, Cond::Always | Cond::Solar))
            .map(|t| {
                let i = t as usize;
                (self.silent[i].max(self.second - self.last[i]), t)
            })
            .max_by_key(|(s, _)| *s)
            .unwrap()
    }
}

#[test]
fn with_a_slow_broker_every_topic_goes_out_in_a_bounded_time() {
    let mut broker = SlowBroker::new();
    for _ in 0..1_800 {
        broker.step();
    }
    // The refresh time, plus at most one turn of the topics.
    let (silent_s, topic) = broker.worst();
    assert!(silent_s <= 60 + COUNT as u32, "{topic:?}: {silent_s} s");
}

/// The answer to a command does not wait for a turn, and commands without end starve nothing.
#[test]
fn with_a_slow_broker_a_freed_setting_passes_first_but_not_twice_in_a_row() {
    let mut broker = SlowBroker::new();
    let mut passed = false;
    for n in 0..1_800 {
        if n > 100 {
            broker.rig.snapshot.state.settings.permanent_ma = 6_000 + n;
            broker.rig.scheduler.free_settings();
        }
        let is_limit = broker.step() == Some(Topic::CurrentLimitMa);
        assert!(!(is_limit && passed), "twice in a row at {n} s");
        passed = is_limit;
    }
    let (silent_s, topic) = broker.worst();
    assert!(silent_s <= 60 + 2 * COUNT as u32, "{topic:?}: {silent_s} s");
    // One command, while the others are all due.
    for _ in 0..30 {
        broker.step();
    }
    broker.rig.snapshot.state.settings.mode = evse_core::charger::Mode::Solar;
    broker.rig.scheduler.free_settings();
    let next = [broker.step(), broker.step(), broker.step()];
    assert!(next.contains(&Some(Topic::Mode)), "{next:?}");
}

/// The other settings, freed by the same command, do not delay the one it changed when all are due.
#[test]
fn a_changed_setting_passes_before_the_unchanged_ones() {
    let mut rig = Rig::new();
    rig.drain(0);
    rig.scheduler.repeat();
    rig.snapshot.state.settings.permanent_ma = 10_000;
    rig.scheduler.free_settings();
    let o = rig.observe(6_000);
    let mut next = || {
        let topic = rig.scheduler.next_due(6_000, &o).unwrap();
        let mut payload = String::new();
        rig.scheduler.write(topic, 6_000, &o, &mut payload).unwrap();
        (topic, payload)
    };
    assert_eq!(next().0, Topic::Status);
    assert_eq!(next(), (Topic::CurrentLimitMa, "10000".to_string()));
}

/// `status` passes before every other topic whenever it is due, not only at the start of a round.
#[test]
fn a_status_that_changes_does_not_wait_for_a_turn() {
    let mut broker = SlowBroker::new();
    for _ in 0..100 {
        broker.step();
    }
    while broker.second - broker.last[Topic::Status as usize] < 6 {
        broker.step();
    }
    broker.rig.snapshot.state.status = ChargeStatus::Connected;
    assert_eq!(broker.step(), Some(Topic::Status));
}

/// INV7: a limit above the maximum last announced waits, and the round does not wait for it.
#[test]
fn current_limit_waits_while_it_is_above_the_announced_maximum() {
    let mut rig = Rig::new();
    rig.snapshot.state.settings.permanent_ma = 32_000;
    rig.held_above_ma = Some(0);
    let out = rig.drain(0);
    assert_eq!(get(&out, Topic::CurrentLimitMa), None);
    let o = rig.observe(0);
    assert!(rig.scheduler.round_complete(&o));
    // Held between `next_due` and `write`: nothing is written.
    let mut s = String::new();
    assert!(rig
        .scheduler
        .write(Topic::CurrentLimitMa, 0, &o, &mut s)
        .is_err());
    assert_eq!(s, "");
    rig.held_above_ma = Some(32_000);
    assert_eq!(get(&rig.drain(1), Topic::CurrentLimitMa), Some("32000"));
}

#[test]
fn a_message_that_does_not_fit_is_not_tried_again_at_once() {
    struct Full;
    impl Write for Full {
        fn write_str(&mut self, _: &str) -> fmt::Result {
            Err(fmt::Error)
        }
    }
    let mut rig = Rig::new();
    let o = rig.observe(0);
    assert!(rig
        .scheduler
        .write(Topic::Status, 0, &o, &mut Full)
        .is_err());
    assert_ne!(rig.scheduler.next_due(0, &o), Some(Topic::Status));
}

#[test]
fn a_slice_writer_refuses_what_does_not_fit() {
    let mut buf = [0; 4];
    let mut w = SliceWriter::new(&mut buf);
    w.write_str("abc").unwrap();
    assert!(w.write_str("de").is_err());
    w.write_str("d").unwrap();
    assert_eq!(w.written(), 4);
    assert_eq!(&buf, b"abcd");
}

/// The 32-bit time wraps every 49 days.
#[test]
fn the_clock_of_the_scheduler_wraps() {
    let start = u64::from(u32::MAX) - 2_000;
    let mut rig = Rig::new();
    rig.ctx.schedule.boost = Some(BoostView {
        until_ms: Some(start + 600_000),
    });
    rig.current(6_000);
    rig.drain(start);
    rig.current(7_000);
    assert!(rig.drain(start + 4_999).is_empty());
    assert_eq!(
        get(&rig.drain(start + 5_000), Topic::CurrentMa),
        Some("7000")
    );
    let refreshed = rig.publications_of(Topic::BoostLeftS, start + 6_000, start + 121_000, 500);
    let at: Vec<u64> = refreshed.iter().map(|(at, _)| at - start).collect();
    assert_eq!(at, [60_000, 120_000]);
}

proptest! {
    /// No topic twice within 5000 ms, 1000 ms once after a command for a setting, whatever the
    /// values and the polling, across a wrap of the clock too; and INV7.
    #[test]
    fn no_topic_twice_within_its_minimum_interval(
        start in prop_oneof![Just(0u64), Just(u64::from(u32::MAX) - 20_000)],
        steps in proptest::collection::vec(
            (0u64..4_000, 0u32..3, any::<bool>(), 0u8..8, proptest::option::of(0u32..3)),
            1..100,
        )
    ) {
        let mut rig = Rig::new();
        let mut last: [Option<u64>; COUNT] = [None; COUNT];
        let mut freed = 0u64;
        let mut now = start;
        for (advance, value, stale, event, max) in steps {
            now += advance;
            if event == 0 {
                rig.scheduler.reset();
                freed = 0;
            } else if event == 1 {
                rig.scheduler.free_settings();
                freed = u64::MAX;
            }
            rig.current(value as i32);
            rig.snapshot.state.settings.permanent_ma = 6_000 + value * 1_000;
            rig.snapshot.state.status =
                if event == 2 { ChargeStatus::Charging } else { ChargeStatus::Connected };
            rig.ctx.energy.session_charge_time_s = value;
            rig.ctx.schedule.boost = (event == 3).then_some(BoostView { until_ms: None });
            rig.held_above_ma = max.map(|m| 6_000 + m * 1_000);
            rig.snapshot.read_at_ms = now - if stale { SNAPSHOT_MAX_AGE_MS + 1 } else { 0 }.min(now);
            let o = rig.observe_as_is(now);
            for (topic, payload) in rig.drain_obs(now, &o) {
                let i = topic as usize;
                let free = freed & topic.bit() != 0 && TOPICS[i].setting;
                let least = if free { FREED_INTERVAL_MS } else { MIN_INTERVAL_MS };
                if let Some(prev) = last[i] {
                    prop_assert!(now - prev >= least, "{topic:?} at {prev} and {now}");
                }
                last[i] = Some(now);
                freed &= !topic.bit();
                if let (Topic::CurrentLimitMa, Some(max)) = (topic, rig.held_above_ma) {
                    prop_assert!(payload.parse::<u32>().unwrap() <= max);
                }
            }
        }
    }
}
