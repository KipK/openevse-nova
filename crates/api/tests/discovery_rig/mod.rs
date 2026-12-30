//! The unit the discovery tests observe and announce.

// Each test file uses its part of it.
#![allow(dead_code)]

use api::mqtt::announce::{Announced, Pass, Step};
use api::mqtt::discovery::{write_config, Choices, Component, Device, EntityRow, ENTITIES};
use api::mqtt::publish::{observe, Observation};
use api::state::{
    EnergyView, ScheduleView, SheddingView, Snapshot, SolarView, StateContext, VehicleView,
};
use config::clock::ClockStatus;
use config::{PinStatus, Warnings};
use evse_core::charger::{
    ChargeStatus, Charger, ChargerConfig, LinkStatus, Mode, RfidAccess, UserSettings,
};
use evse_core::constraints::Gates;
use evse_core::measurement::{Quantity, RangeUnit};
use evse_core::schedule::Schedule;
use evse_core::shedding::shedder::SheddingState;
use serde_json::Value;

pub const MAC: [u8; 6] = [0x24, 0x6f, 0x28, 0xa1, 0xb2, 0xc3];

pub fn device() -> Device<'static> {
    Device {
        mac: MAC,
        host: "openevse-b2c3",
        base_topic: "nova/garage",
        version: "1.2.3",
    }
}

pub fn row(key: &str) -> &'static EntityRow {
    ENTITIES
        .iter()
        .find(|row| row.key == key)
        .unwrap_or_else(|| panic!("no entity {key}"))
}

/// The entities, and those with a second component, for the settings.
pub const PASS_STEPS: usize = 63 + 8;

pub const CHOICES: Choices = Choices {
    installer_max_ma: 32_000,
    solar: false,
    scheduled: false,
    range_unit: RangeUnit::Km,
};

pub fn text(
    row: &EntityRow,
    component: Component,
    device: &Device<'_>,
    choices: Choices,
) -> String {
    let mut s = String::new();
    write_config(row, component, device, choices, &mut s).unwrap();
    s
}

/// The announcement of `key` with commands accepted or not.
pub fn config(key: &str, commands: bool, choices: Choices) -> Value {
    let row = row(key);
    let component = row
        .component_for(commands, choices.installer_max_ma)
        .unwrap_or_else(|| panic!("{key} is not announced"));
    serde_json::from_str(&text(row, component, &device(), choices)).unwrap()
}

/// What core 1 published and core 0 knows.
pub struct Unit {
    pub snapshot: Snapshot,
    pub ctx: StateContext,
}

impl Unit {
    pub fn new(installer_max_ma: u32) -> Unit {
        let cfg = ChargerConfig::new(32_000);
        let mut snapshot = Snapshot::read(&Charger::new(cfg, UserSettings::defaults(&cfg)), 0);
        snapshot.state.status = ChargeStatus::Connected;
        snapshot.state.link = LinkStatus::Up;
        snapshot.state.closed = Gates::NONE;
        snapshot.installer_max_ma = installer_max_ma;
        Unit {
            snapshot,
            ctx: StateContext {
                safety_check_disabled: false,
                clock: ClockStatus::Unset,
                clock_jumped: false,
                storage_read_only: false,
                pin_status: PinStatus::Claimed,
                commissioned: true,
                warnings: Warnings::default(),
                firmware_update: None,
                last_update_failed: false,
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
                rfid: api::state::RfidView::FREE,
            },
        }
    }

    pub fn options(&mut self, solar: bool, shedding: bool, schedule: bool) {
        self.ctx.solar.0.enabled = solar;
        self.snapshot.state.shedding.state = if shedding {
            SheddingState::Active
        } else {
            SheddingState::Off
        };
        self.ctx.schedule_enabled = schedule;
    }

    /// Which topics of the car are set, in the order of [`Quantity::VEHICLE`], and the unit.
    pub fn vehicle(&mut self, topics: [bool; 4], unit: RangeUnit) {
        self.ctx.vehicle.sources = Quantity::VEHICLE
            .into_iter()
            .zip(topics)
            .filter(|(_, set)| *set)
            .fold(0, |bits, (quantity, _)| bits | 1 << quantity.index());
        self.ctx.vehicle.status.range_unit = unit;
    }

    /// A badge is required, or not.
    pub fn rfid(&mut self, access: RfidAccess) {
        self.ctx.rfid.access = access;
    }

    pub fn mode(&mut self, mode: Mode) {
        self.snapshot.state.settings.mode = mode;
    }

    pub fn observe(&mut self, now_ms: u64) -> Observation {
        self.snapshot.read_at_ms = now_ms;
        observe(
            &self.snapshot,
            now_ms,
            &self.ctx,
            &Schedule::default(),
            None,
            Some(-60),
        )
    }
}

/// Every step the pass gives at `now_ms`, with its payload.
pub fn drain(
    pass: &mut Pass,
    announced: &mut Announced,
    unit: &mut Unit,
    now_ms: u64,
) -> Vec<(Step, String)> {
    let mut out = Vec::new();
    loop {
        let o = unit.observe(now_ms);
        let Some(step) = pass.next_step(announced, now_ms, &o, false) else {
            return out;
        };
        let mut payload = String::new();
        pass.write(step, &device(), &mut payload).unwrap();
        out.push((step, payload));
        assert!(out.len() <= PASS_STEPS, "a pass has {PASS_STEPS} steps");
    }
}
