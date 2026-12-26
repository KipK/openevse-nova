//! The grid inputs of load shedding and of solar charging, and their status (design D2; the last
//! two inputs: change `m2-solar-divert`).
//!
//! Two steps, two clocks (D1, A6): [`GridInputs::observe`] stores the readings of a turn and
//! compares receive times with each other only; [`GridInputs::evaluate`] judges their age.
//!
//! Readings are only consumed here; the MQTT hand-off builds them (structural test, A17c).

use super::ev_current::{EvCurrent, EvRange};
use crate::measurement::{Quantity, RawReading, Received};

/// N1: an input is live only with two valid live readings at least this far apart, so a replay
/// burst after a reconnect never suffices.
pub const N1_SPAN_MS: u64 = 5_000;
/// Plausible grid, battery or solar power, either way: 500,000 W.
pub const MAX_GRID_POWER_MW: u32 = 500_000_000;
/// Plausible grid current, magnitude: 1,000 A.
pub const MAX_GRID_CURRENT_MA: u32 = 1_000_000;
/// Plausible dynamic power limit, from 0: 500,000 W.
pub const MAX_DYNAMIC_LIMIT_MW: u32 = 500_000_000;
/// One evaluation runs with the previous turn's clock (A6): a receive time this far ahead has
/// age 0. Further ahead counts as stale.
const MAX_AHEAD_MS: u64 = 1_000;

/// What an input is worth now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputStatus {
    /// Its topic is not configured.
    Missing,
    /// No valid live reading yet, or not two of them [`N1_SPAN_MS`] apart.
    Waiting,
    Live,
    /// The newest valid live reading is older than the refresh delay.
    Stale,
    /// The latest live reading is a payload error or implausible.
    Error,
}

/// A valid live reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridReading {
    /// mW or mA, signed as published.
    pub value_milli: i32,
    pub received_at_ms: u64,
    /// The vehicle's current around it, until the next reading.
    pub ev: EvRange,
}

/// A valid retained reading: it may lower the cap (D4.7), and never changes a status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetainedReading {
    pub value_milli: i32,
    pub received_at_ms: u64,
    /// The vehicle's highest current before its receipt.
    pub ev_high_ma: u32,
}

/// Why no run is in progress. A run is an unbroken sequence of valid live readings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ended {
    Never,
    Stale,
    Error,
}

/// A power or one grid current.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridInput {
    // The newest valid live reading, `EMPTY` before the first. Not a `GridReading`: flat, the
    // four inputs are 32 B smaller on the target (D12).
    value_milli: i32,
    received_at_ms: u64,
    ev: EvRange,
    /// Of the reading before the newest one: its value, and its lowest vehicle current.
    before_milli: i32,
    before_low_ma: u32,
    /// Receive time of the first reading of the run.
    first_ms: u64,
    ended: Option<Ended>,
    configured: bool,
    /// A valid live reading came after the last evaluation...
    taken: bool,
    /// ... or, once evaluated, just before it.
    fresh: bool,
    retained: Option<RetainedReading>,
}

impl GridInput {
    const EMPTY: GridInput = GridInput {
        // Implausible, so no reading is ever taken for it.
        value_milli: i32::MIN,
        received_at_ms: 0,
        ev: EvRange {
            low_ma: 0,
            high_ma: 0,
        },
        before_milli: i32::MIN,
        before_low_ma: 0,
        first_ms: 0,
        ended: Some(Ended::Never),
        configured: false,
        taken: false,
        fresh: false,
        retained: None,
    };

    /// As of the last [`GridInputs::evaluate`].
    pub fn status(&self) -> InputStatus {
        if !self.configured {
            return InputStatus::Missing;
        }
        match self.ended {
            Some(Ended::Never) => InputStatus::Waiting,
            Some(Ended::Stale) => InputStatus::Stale,
            Some(Ended::Error) => InputStatus::Error,
            None if self.received_at_ms - self.first_ms >= N1_SPAN_MS => InputStatus::Live,
            None => InputStatus::Waiting,
        }
    }

    /// The newest valid live reading, a stale one included; none after an error.
    pub fn newest(&self) -> Option<GridReading> {
        match self.ended {
            Some(Ended::Never | Ended::Error) => None,
            Some(Ended::Stale) | None => Some(GridReading {
                value_milli: self.value_milli,
                received_at_ms: self.received_at_ms,
                ev: self.ev,
            }),
        }
    }

    /// The valid live reading before the newest one (value, lowest vehicle current). Of the
    /// same run while the input is `live`: N1 needs two readings.
    pub fn before(&self) -> (i32, u32) {
        (self.before_milli, self.before_low_ma)
    }

    /// The last evaluation was the first one to use the newest reading.
    pub fn is_fresh(&self) -> bool {
        self.fresh
    }

    /// The retained reading, while no valid live one came after it.
    pub fn retained(&self) -> Option<RetainedReading> {
        self.retained
    }

    fn observe(&mut self, reading: RawReading, max_magnitude: u32, delay_ms: u64, ev: &EvCurrent) {
        let valid = reading
            .value_milli()
            .ok()
            .filter(|v| v.unsigned_abs() <= max_magnitude);
        match (reading.received(), valid) {
            (Received::Live { at_ms }, Some(value)) => self.take_live(value, at_ms, delay_ms, ev),
            // The source says it is broken: at once (owner, Q4).
            (Received::Live { .. }, None) => self.ended = Some(Ended::Error),
            (Received::Retained { at_ms }, Some(value)) => {
                let seen = |r: RetainedReading| (r.value_milli, r.received_at_ms) == (value, at_ms);
                if !self.retained.is_some_and(seen) {
                    self.retained = Some(RetainedReading {
                        value_milli: value,
                        received_at_ms: at_ms,
                        ev_high_ma: ev.since(at_ms).high_ma,
                    });
                }
            }
            (Received::Retained { .. }, None) => {}
        }
    }

    fn take_live(&mut self, value_milli: i32, at_ms: u64, delay_ms: u64, ev: &EvCurrent) {
        // The cell keeps its reading: seen again, it neither refreshes nor restarts a run.
        if at_ms < self.received_at_ms
            || (value_milli, at_ms) == (self.value_milli, self.received_at_ms)
        {
            return;
        }
        // Judged here too, so the outcome does not depend on when turns run.
        if self.ended.is_some() || at_ms - self.received_at_ms > delay_ms {
            self.first_ms = at_ms;
            self.ended = None;
        }
        self.before_milli = self.value_milli;
        self.before_low_ma = self.ev.low_ma;
        self.taken = true;
        self.value_milli = value_milli;
        self.received_at_ms = at_ms;
        self.ev = ev.since(at_ms);
        self.retained = None;
    }

    fn evaluate(&mut self, now_ms: u64, delay_ms: u64, ev: EvRange) {
        self.fresh = core::mem::take(&mut self.taken);
        self.ev = self.ev.cover(ev);
        let at_ms = self.received_at_ms;
        let stale =
            now_ms.saturating_sub(at_ms) > delay_ms || at_ms.saturating_sub(now_ms) > MAX_AHEAD_MS;
        if self.ended.is_none() && stale {
            self.ended = Some(Ended::Stale);
        }
    }
}

/// Every measured input, under one MQTT settings revision. Load shedding uses the grid power and
/// the currents, solar charging the three powers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridInputs {
    rev: u32,
    power: GridInput,
    currents: [GridInput; 3],
    battery: GridInput,
    solar: GridInput,
    dynamic_limit_w: Option<u32>,
}

impl Default for GridInputs {
    fn default() -> Self {
        GridInputs::new()
    }
}

impl GridInputs {
    pub const fn new() -> Self {
        GridInputs {
            rev: 0,
            power: GridInput::EMPTY,
            currents: [GridInput::EMPTY; 3],
            battery: GridInput::EMPTY,
            solar: GridInput::EMPTY,
            dynamic_limit_w: None,
        }
    }

    /// Takes the readings of one snapshot. `configured` has one bit per quantity that Nova
    /// subscribes to (`1 << Quantity::index`). A new `rev` drops everything kept first (S4).
    /// Call it before `ev` records the turn, then [`GridInputs::evaluate`] with that record.
    pub fn observe(
        &mut self,
        rev: u32,
        configured: u16,
        readings: &[Option<RawReading>; Quantity::COUNT],
        refresh_delay_s: u16,
        ev: &EvCurrent,
    ) {
        if rev != self.rev {
            *self = GridInputs {
                rev,
                ..GridInputs::new()
            };
        }
        let delay_ms = u64::from(refresh_delay_s) * 1000;
        let [l1, l2, l3] = &mut self.currents;
        for (input, quantity, max_magnitude) in [
            (&mut self.power, Quantity::GridPower, MAX_GRID_POWER_MW),
            (l1, Quantity::GridCurrentL1, MAX_GRID_CURRENT_MA),
            (l2, Quantity::GridCurrentL2, MAX_GRID_CURRENT_MA),
            (l3, Quantity::GridCurrentL3, MAX_GRID_CURRENT_MA),
            (&mut self.battery, Quantity::BatteryPower, MAX_GRID_POWER_MW),
            (&mut self.solar, Quantity::SolarPower, MAX_GRID_POWER_MW),
        ] {
            input.configured = configured & (1 << quantity.index()) != 0;
            if let Some(reading) = readings[quantity.index()] {
                input.observe(reading, max_magnitude, delay_ms, ev);
            }
        }
        // Live or retained, without expiry: it can only lower. Anything else keeps the last
        // valid one, so an `unavailable` source does not lift it (owner, Q12).
        if let Some(limit_w) = readings[Quantity::GridPowerLimit.index()]
            .and_then(|r| r.value_milli().ok())
            .and_then(|mw| u32::try_from(mw).ok())
            .filter(|&mw| mw <= MAX_DYNAMIC_LIMIT_MW)
            .map(|mw| mw / 1000)
        {
            self.dynamic_limit_w = Some(limit_w);
        }
    }

    /// Ends the runs whose newest reading is too old at `now_ms`, and adds `ev`, the record of
    /// this turn, to the vehicle's current around each newest reading.
    pub fn evaluate(&mut self, now_ms: u64, refresh_delay_s: u16, ev: EvRange) {
        let delay_ms = u64::from(refresh_delay_s) * 1000;
        let powers = [&mut self.power, &mut self.battery, &mut self.solar];
        for input in powers.into_iter().chain(&mut self.currents) {
            input.evaluate(now_ms, delay_ms, ev);
        }
    }

    pub fn power(&self) -> &GridInput {
        &self.power
    }

    /// L1, L2 and L3.
    pub fn currents(&self) -> &[GridInput; 3] {
        &self.currents
    }

    /// The home battery, positive while it discharges.
    pub fn battery(&self) -> &GridInput {
        &self.battery
    }

    /// The solar power for the car.
    pub fn solar(&self) -> &GridInput {
        &self.solar
    }

    /// The last valid dynamic power limit of this revision, W.
    pub fn dynamic_limit_w(&self) -> Option<u32> {
        self.dynamic_limit_w
    }
}
