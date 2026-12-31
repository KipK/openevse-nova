//! The shedder alone, driven turn by turn (change `m2-load-shedding`, tasks 3.6 to 3.9).
#![allow(dead_code)]

use evse_core::constraints::CapState;
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::shedder::{
    InputView, Reason, Shedder, SheddingState, SheddingStatus, Turn, INPUTS,
};
use evse_core::shedding::{Fallback, Settings};
use rapi::link::Observed;
pub use Quantity::{
    GridCurrentL1, GridCurrentL2, GridCurrentL3, GridOverrun, GridPower, GridPowerLimit,
};

pub const STEP_MS: u64 = 250;
pub const ALL_TOPICS: u16 = 0b11_1111;

pub fn bits(topics: &[Quantity]) -> u16 {
    topics.iter().fold(0, |b, q| b | 1 << q.index())
}

/// A power limit in W, a current limit in mA, `min`, no rise filter, 60 s of refresh delay.
pub fn limits(power_limit_w: u32, current_limit_ma: u32) -> Settings {
    Settings {
        enabled: true,
        power_limit_w,
        current_limit_ma,
        refresh_delay_s: 60,
        fallback: Fallback::Min,
        rise_filter_s: 0,
    }
}

/// One shedder with what surrounds it: cells, controller current, command, voltage.
pub struct Unit {
    pub shed: Shedder,
    pub settings: Settings,
    pub cells: [Option<RawReading>; Quantity::COUNT],
    pub rev: u32,
    pub configured: u16,
    pub phases: u8,
    pub voltage_mv: u32,
    pub overrun_delay_s: u8,
    /// What `$GG` tells each second; `None`: nothing comes.
    pub meter_ma: Option<i32>,
    heard: Option<Observed<i32>>,
    pub commanded_ma: u32,
    pub now: u64,
}

impl Unit {
    /// Single phase, 230 V, every topic configured, the vehicle at `ev_ma` of as much commanded.
    pub fn new(settings: Settings, ev_ma: u32) -> Unit {
        Unit {
            shed: Shedder::new(),
            settings,
            cells: [None; Quantity::COUNT],
            rev: 1,
            configured: ALL_TOPICS,
            phases: 1,
            voltage_mv: 230_000,
            overrun_delay_s: 15,
            meter_ma: Some(ev_ma as i32),
            heard: None,
            commanded_ma: ev_ma,
            now: 0,
        }
    }

    /// [`Unit::new`], 20 s after its start with shedding disabled until then, so the vehicle's
    /// current is known for the whole window.
    pub fn charging(settings: Settings, ev_ma: u32) -> Unit {
        let mut u = Unit::new(Settings::DISABLED, ev_ma);
        u.run(20_000);
        u.settings = settings;
        u
    }

    /// One control turn at `now`.
    pub fn turn(&mut self) {
        self.shed.set_settings(self.settings);
        self.shed
            .observe(self.rev, self.configured, &self.cells, self.overrun_delay_s);
        self.shed.evaluate(&Turn {
            now_ms: self.now,
            meter: self.heard,
            commanded_ma: self.commanded_ma,
            voltage_mv: self.voltage_mv,
            phases: self.phases,
        });
    }

    /// Turns every [`STEP_MS`] for `ms`, a `$GG` at each whole second.
    pub fn run(&mut self, ms: u64) {
        self.run_with(ms, |_| {});
    }

    /// [`Unit::run`], with `check` after every turn.
    pub fn run_with(&mut self, ms: u64, mut check: impl FnMut(&mut Unit)) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + STEP_MS).min(end);
            if self.now.is_multiple_of(1_000) {
                self.hear();
            }
            self.turn();
            check(self);
        }
    }

    /// A `$GG` reply now, if one comes at all.
    pub fn hear(&mut self) {
        if let Some(value) = self.meter_ma {
            self.heard = Some(Observed {
                value,
                observed_at_ms: self.now,
            });
        }
    }

    /// A live value in units (W or mA, thousandths for a power) received now, not read yet.
    pub fn put(&mut self, q: Quantity, value: i32) {
        self.cells[q.index()] = Some(RawReading::live(Ok(milli(q, value)), self.now));
    }

    /// [`Unit::put`], read in this turn.
    pub fn live(&mut self, q: Quantity, value: i32) {
        self.put(q, value);
        self.turn();
    }

    pub fn error(&mut self, q: Quantity) {
        self.cells[q.index()] = Some(RawReading::live(Err(PayloadError::NotANumber), self.now));
        self.turn();
    }

    pub fn retained(&mut self, q: Quantity, value: i32) {
        self.cells[q.index()] = Some(RawReading::retained(Ok(milli(q, value)), self.now));
        self.turn();
    }

    /// The overrun signal says on or off now, not read yet.
    pub fn signal(&mut self, on: bool) {
        self.put(GridOverrun, if on { 1_000 } else { 0 });
    }

    /// The vehicle takes the whole amps of the cap at once, nothing below 6 A.
    pub fn follow(&mut self) {
        let amps = self.cap().unwrap_or(32_000).min(32_000) / 1_000;
        self.commanded_ma = if amps < 6 { 0 } else { amps * 1_000 };
        self.meter_ma = Some(self.commanded_ma as i32);
    }

    /// The same live values at 0, 5 and 13 s: live, with a cap in force, that the last one may
    /// have raised.
    pub fn settle(&mut self, values: &[(Quantity, i32)]) {
        for after_ms in [5_000, 8_000, 0] {
            for &(q, value) in values {
                self.put(q, value);
            }
            self.turn();
            self.run(after_ms);
        }
        assert_eq!(self.status().state, SheddingState::Active);
    }

    /// The `LoadShedding` cap, `None` while absent.
    pub fn cap(&self) -> Option<u32> {
        self.shed.cap().value_ma()
    }

    pub fn state(&self) -> CapState {
        self.shed.cap()
    }

    pub fn status(&self) -> SheddingStatus {
        self.shed.status()
    }

    pub fn reason(&self) -> Option<Reason> {
        match self.status().state {
            SheddingState::Fallback { reason, .. } => Some(reason),
            _ => None,
        }
    }

    pub fn inputs(&self) -> [Option<InputView>; INPUTS] {
        self.shed.inputs(self.phases)
    }
}

fn milli(q: Quantity, value: i32) -> i32 {
    match q {
        GridPower | GridPowerLimit => value * 1000,
        _ => value,
    }
}
