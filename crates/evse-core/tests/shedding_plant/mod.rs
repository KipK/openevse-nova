//! A house with the charger, the fake controller, a vehicle with a reaction time and a ramp, `$GG` as
//! block means, and a meter that reports late (change `m2-load-shedding`, task 3.12). Virtual clock,
//! integers.
#![allow(dead_code)]

use std::collections::VecDeque;

use crate::charger_support::{config, normal, ChargerHarness, Grid, OVERRUN_DELAY_S};
use crate::link_support::FakeController;
use evse_core::constraints::ControllerTarget;
use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::shedder::SheddingState;
use evse_core::shedding::{Fallback, Settings};

pub const STEP_MS: u64 = 100;
/// `$GG` is a mean over blocks of this length, polled every second: about 3.3 s late at worst.
pub const GG_BLOCK_MS: u64 = 1_100;
pub const LIMIT_W: i64 = 9_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Report {
    /// Within 2 s of a change above 100 W, else every 30 s.
    OnChange,
    Every(u64),
}

/// From `from` on, `rate` mA per second down to `floor_ma`; back to full current at `to`.
#[derive(Clone, Copy, Debug)]
pub struct Taper {
    pub from: u64,
    pub to: u64,
    pub rate: i64,
    pub floor_ma: i64,
    /// Again and again, this long after each start; 0: once.
    pub again_ms: u64,
}

impl Taper {
    pub fn holds(&self, at: u64) -> bool {
        let since = at.wrapping_sub(self.from);
        let since = if at >= self.from && self.again_ms > 0 {
            since % self.again_ms
        } else {
            since
        };
        since < self.to - self.from
    }
}

/// When the source of the overrun signal says on (change `m5-overrun-signal`).
#[derive(Clone, Copy, Debug)]
pub enum Trip {
    Never,
    /// Above this power, and for `.1` ms after it is no longer exceeded.
    Above(i64, u64),
    /// From `.0` to `.1` after the charge start, whatever the power is.
    During(u64, u64),
    /// For `.0`, then not for `.1`, again and again from the charge start, whatever the power is.
    Cycle(u64, u64),
}

#[derive(Clone, Debug)]
pub struct Plant {
    pub limit_w: i64,
    pub fallback: Fallback,
    pub overrun_delay_s: u8,
    pub trip: Trip,
    /// From the source of the signal to Nova.
    pub signal_delay_ms: u64,
    /// The meter measures nothing from then on after the charge start.
    pub meter_dies_at: Option<u64>,
    pub true_mv: i64,
    /// What the voltage topic says; `None`: the nominal 230 V.
    pub used_mv: Option<i32>,
    pub charger_phases: u8,
    pub vehicle_phases: i64,
    /// (from, W): the house load after its changes. The times run from the charge start.
    pub house: Vec<(u64, i64)>,
    pub rise_filter_s: u16,
    pub refresh_delay_s: u16,
    pub report: Report,
    /// From the measurement to Nova.
    pub meter_delay_ms: u64,
    /// The per-phase current limit instead of the power limit, the same room at 230 V.
    pub by_current: bool,
    /// With `by_current`: a power limit 2,000 W higher too, its topic reported apart, this much
    /// earlier than the current.
    pub power_too: Option<(Report, u64)>,
    pub vehicle_max_ma: i64,
    /// From the closed relay to the first current.
    pub start_delay_ms: u64,
    /// While it does not want to draw, the vehicle holds the controller in state B, relay open;
    /// else it stays in C at 0 A.
    pub waits_in_b: bool,
    /// The `$AT` of each change between B and C is lost: Nova learns it from the next `$GS`.
    pub at_lost: bool,
    pub react_ms: u64,
    /// mA per second on the way up; on the way down at least 6 A per second.
    pub ramp: i64,
    /// Drawn above the pilot.
    pub above_pilot_ma: i64,
    pub gg_permille: i64,
    pub gg_offset_ma: i64,
    /// `$GG` tells no value in these times after the charge start.
    pub gg_lost: Vec<(u64, u64)>,
    /// The vehicle stops by itself in this time after the charge start, then starts again.
    pub vehicle_off: (u64, u64),
    /// The vehicle draws less by itself for a time.
    pub taper: Option<Taper>,
    /// A controller power cycle at this time, silent for 12 s.
    pub reboot_at: Option<u64>,
}

impl Plant {
    pub fn new(house_w: i64) -> Plant {
        Plant {
            limit_w: LIMIT_W,
            fallback: Fallback::Stop,
            overrun_delay_s: OVERRUN_DELAY_S,
            trip: Trip::Never,
            signal_delay_ms: 0,
            meter_dies_at: None,
            true_mv: 230_000,
            used_mv: None,
            charger_phases: 1,
            vehicle_phases: 1,
            house: vec![(0, house_w)],
            rise_filter_s: 60,
            refresh_delay_s: Settings::DISABLED.refresh_delay_s,
            report: Report::OnChange,
            meter_delay_ms: 2_000,
            by_current: false,
            power_too: None,
            vehicle_max_ma: 32_000,
            start_delay_ms: 2_000,
            waits_in_b: false,
            at_lost: false,
            react_ms: 500,
            ramp: 1_000_000,
            above_pilot_ma: 0,
            gg_permille: 1_000,
            gg_offset_ma: 0,
            gg_lost: Vec::new(),
            vehicle_off: (0, 0),
            taper: None,
            reboot_at: None,
        }
    }

    pub fn longest_report_ms(&self) -> u64 {
        match self.report {
            Report::OnChange => 30_000,
            Report::Every(ms) => ms,
        }
    }

    pub fn house_w(&self, at: u64) -> i64 {
        let change = self.house.iter().rev().find(|(from, _)| *from <= at);
        change.unwrap_or(&self.house[0]).1
    }

    /// The highest vehicle current within the limit, at the true voltage.
    pub fn true_cap_ma(&self, at: u64) -> i64 {
        (self.limit_w - self.house_w(at)) * 1_000_000
            / (self.true_mv * i64::from(self.charger_phases))
    }

    /// The clamp to the command hides a `$GG` too high only for a vehicle that takes it all.
    pub fn follows_when_gg_is_high(&mut self) {
        if (self.gg_permille, self.gg_offset_ma) != (1_000, 0) {
            self.vehicle_max_ma = 32_000;
        }
    }

    pub fn settings(&self) -> Settings {
        Settings {
            enabled: true,
            power_limit_w: match (self.by_current, self.power_too) {
                (false, _) => self.limit_w as u32,
                (true, None) => 0,
                (true, Some(_)) => self.limit_w as u32 + 2_000,
            },
            current_limit_ma: if self.by_current {
                (self.limit_w * 1_000 / 230) as u32
            } else {
                0
            },
            refresh_delay_s: self.refresh_delay_s,
            fallback: self.fallback,
            rise_filter_s: self.rise_filter_s,
        }
    }
}

/// What one step shows.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// Since the charge start.
    pub at: u64,
    pub grid_w: i64,
    pub ev_ma: i64,
    pub cap_ma: Option<u32>,
    pub paused: bool,
    pub fallback: bool,
    /// The overrun signal as Nova last heard it.
    pub signal: bool,
    /// The relay is closed.
    pub closed: bool,
}

/// One topic.
pub struct Meter {
    pub quantity: Quantity,
    pub report: Report,
    pub offset_ms: u64,
    /// (last sample sent, when); the next sample time of the 2 s sampling.
    pub reported: Option<(i64, u64)>,
    pub in_flight: VecDeque<(u64, i32)>,
}

impl Meter {
    pub fn new(quantity: Quantity, report: Report, offset_ms: u64) -> Meter {
        Meter {
            quantity,
            report,
            offset_ms,
            reported: None,
            in_flight: VecDeque::new(),
        }
    }
}

pub struct Sim {
    pub plant: Plant,
    pub h: ChargerHarness,
    /// Harness time of the first closed relay with live readings.
    pub started: Option<u64>,
    /// (time, pilot) for the reaction time.
    pub pilots: VecDeque<(u64, i64)>,
    /// Since when the controller lets the vehicle draw (B or C).
    pub awake_at: Option<u64>,
    pub ev_ma: i64,
    /// What the vehicle allows itself during its taper.
    pub taper_ma: Option<i64>,
    pub block_ma_ms: i64,
    pub gg_ma: i32,
    pub meters: Vec<Meter>,
    /// (measured at, received at) of every report of the first meter.
    pub reports: Vec<(u64, u64)>,
    /// Phase of the `$GG` blocks and of the meter against the harness clock.
    pub phase_ms: u64,
    /// The overrun signal at its source: since when it is no longer exceeded, `None` while it is;
    /// what it said last, and when; what is on its way.
    pub under_since: Option<u64>,
    /// It speaks at each change and every 60 s.
    pub said: (bool, u64),
    pub signals: VecDeque<(u64, bool)>,
    pub signal: bool,
}

impl Sim {
    pub fn new(plant: Plant, phase_ms: u64) -> Sim {
        let mut cfg = config();
        cfg.installer_phases = plant.charger_phases;
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        let mut h = ChargerHarness::new(cfg, normal(32_000), ctl);
        h.ctl.gg_ma = Some(0);
        let mut grid = Grid::new(plant.settings());
        grid.overrun_delay_s = plant.overrun_delay_s;
        if let Some(mv) = plant.used_mv {
            grid.readings[Quantity::GridVoltage.index()] = Some(RawReading::live(Ok(mv), 0));
        }
        h.grid = Some(grid);
        h.start();
        let first = if plant.by_current {
            Quantity::GridCurrentL1
        } else {
            Quantity::GridPower
        };
        let mut meters = vec![Meter::new(first, plant.report, 0)];
        if let Some((report, offset_ms)) = plant.power_too {
            meters.push(Meter::new(Quantity::GridPower, report, offset_ms));
        }
        Sim {
            plant,
            h,
            started: None,
            pilots: VecDeque::new(),
            awake_at: None,
            ev_ma: 0,
            taper_ma: None,
            block_ma_ms: 0,
            gg_ma: 0,
            meters,
            reports: Vec::new(),
            phase_ms,
            under_since: Some(0),
            said: (false, 0),
            signals: VecDeque::new(),
            signal: false,
        }
    }

    pub fn since_start(&self) -> u64 {
        self.started.map_or(0, |s| self.h.now - s)
    }

    pub fn vehicle(&mut self) {
        let now = self.h.now;
        let awake = matches!(self.h.ctl.state, 0x02 | 0x03);
        self.awake_at = self.awake_at.filter(|_| awake).or(awake.then_some(now));
        let (from, to) = self.plant.vehicle_off;
        let wants = self
            .awake_at
            .is_some_and(|at| now >= at + self.plant.start_delay_ms)
            && !(from..to).contains(&self.since_start());
        if self.plant.waits_in_b {
            let pilot_state = if wants { 0x03 } else { 0x02 };
            self.h.ctl.awake_state = pilot_state;
            if awake && self.h.ctl.state != pilot_state {
                self.h.ctl.state = pilot_state;
                let line = self.h.ctl.at_line();
                if !self.plant.at_lost {
                    self.h.inject(&line);
                }
            }
        }
        let closed = self.h.ctl.state == 0x03;
        let pilot = if closed {
            i64::from(self.h.ctl.capacity_a) * 1_000
        } else {
            0
        };
        self.pilots.push_back((now, pilot));
        while self.pilots.len() > 1 && self.pilots[1].0 + self.plant.react_ms <= now {
            self.pilots.pop_front();
        }
        if !closed {
            self.ev_ma = 0;
            return;
        }
        let step = |per_s: i64| (per_s * STEP_MS as i64 / 1_000).max(1);
        let at = self.since_start();
        self.taper_ma = self
            .plant
            .taper
            .filter(|t| t.holds(at))
            .map(|t| (self.taper_ma.unwrap_or(self.ev_ma) - step(t.rate)).max(t.floor_ma));
        let seen = self.pilots[0].1;
        let wanted = if seen == 0 || !wants {
            0
        } else {
            (seen + self.plant.above_pilot_ma)
                .min(self.plant.vehicle_max_ma)
                .min(self.taper_ma.unwrap_or(i64::MAX))
        };
        self.ev_ma = if wanted > self.ev_ma {
            (self.ev_ma + step(self.plant.ramp)).min(wanted)
        } else {
            let taper = self.plant.taper.filter(|_| self.taper_ma.is_some());
            let down = self.plant.ramp.max(6_000).max(taper.map_or(0, |t| t.rate));
            (self.ev_ma - step(down)).max(wanted)
        };
    }

    pub fn controller(&mut self) {
        let now = self.h.now;
        self.block_ma_ms += self.ev_ma * STEP_MS as i64;
        if (now + self.phase_ms).is_multiple_of(GG_BLOCK_MS) {
            let mean = self.block_ma_ms / GG_BLOCK_MS as i64;
            self.block_ma_ms = 0;
            let offset = if mean > 0 { self.plant.gg_offset_ma } else { 0 };
            self.gg_ma = (mean * self.plant.gg_permille / 1_000 + offset) as i32;
        }
        let at = self.since_start();
        let lost = self.started.is_some()
            && self
                .plant
                .gg_lost
                .iter()
                .any(|&(from, to)| (from..to).contains(&at));
        self.h.ctl.gg_ma = Some(if lost { -1 } else { self.gg_ma });

        if let (Some(started), Some(at)) = (self.started, self.plant.reboot_at) {
            if now == started + at {
                self.h.ctl.power_on(now);
            } else if now == started + at + 12_000 {
                let bytes = self.h.ctl.finish_boot(now, false);
                self.h.inject(&bytes);
            }
        }
    }

    pub fn grid_w(&self) -> i64 {
        self.plant.house_w(self.since_start())
            + self.ev_ma * self.plant.true_mv * self.plant.vehicle_phases / 1_000_000
    }

    pub fn meter(&mut self) {
        let now = self.h.now;
        let grid_w = self.grid_w();
        let started = self.started.is_some();
        let at = self.since_start();
        let dead = started && self.plant.meter_dies_at.is_some_and(|dies| at >= dies);
        for (i, meter) in self.meters.iter_mut().enumerate() {
            let clock = now + self.phase_ms + meter.offset_ms;
            let due = match (meter.report, meter.reported) {
                (_, None) => true,
                (Report::Every(ms), _) => clock.is_multiple_of(ms),
                (Report::OnChange, Some((sent, at))) => {
                    now - at >= 30_000
                        || (clock.is_multiple_of(2_000) && (grid_w - sent).abs() > 100)
                }
            };
            if due && !dead {
                meter.reported = Some((grid_w, now));
                let received = now + self.plant.meter_delay_ms;
                if i == 0 {
                    self.reports.push((now, received));
                }
                let value = if meter.quantity == Quantity::GridPower {
                    grid_w * 1_000
                } else {
                    grid_w * 1_000_000 / self.plant.true_mv
                };
                meter.in_flight.push_back((received, value as i32));
            }
            while let Some(&(_, value)) = meter.in_flight.front().filter(|(at, _)| *at <= now) {
                meter.in_flight.pop_front();
                self.h.grid.as_mut().unwrap().readings[meter.quantity.index()] =
                    Some(RawReading::live(Ok(value), now));
            }
        }
    }

    pub fn overrun(&mut self) {
        const AGAIN_MS: u64 = 60_000;
        let now = self.h.now;
        let at = self.since_start();
        let on = match self.plant.trip {
            Trip::Never => return,
            Trip::During(from, to) => (from..to).contains(&at),
            Trip::Cycle(on_ms, off_ms) => self.started.is_some() && at % (on_ms + off_ms) < on_ms,
            Trip::Above(over_w, stays_ms) => {
                if self.grid_w() > over_w {
                    self.under_since = None;
                } else {
                    self.under_since.get_or_insert(now);
                }
                self.under_since
                    .is_none_or(|since| self.said.0 && now - since < stays_ms)
            }
        };
        if on != self.said.0 || now - self.said.1 >= AGAIN_MS {
            self.said = (on, now);
            self.signals
                .push_back((now + self.plant.signal_delay_ms, on));
        }
        while let Some(&(_, on)) = self.signals.front().filter(|(at, _)| *at <= now) {
            self.signals.pop_front();
            self.signal = on;
            let value = if on { 1_000 } else { 0 };
            self.h.grid.as_mut().unwrap().readings[Quantity::GridOverrun.index()] =
                Some(RawReading::live(Ok(value), now));
        }
    }

    pub fn step(&mut self) -> Sample {
        self.vehicle();
        self.controller();
        self.meter();
        self.overrun();
        self.h.advance(STEP_MS);
        let s = self.h.ch.state(self.h.now);
        if self.started.is_none()
            && self.h.ctl.state == 0x03
            && s.shedding.state == SheddingState::Active
            && self.h.now > 30_000
        {
            self.started = Some(self.h.now);
        }
        Sample {
            at: self.since_start(),
            grid_w: self.grid_w(),
            ev_ma: self.ev_ma,
            cap_ma: self.h.shedding_cap_ma(),
            paused: s.requested == ControllerTarget::Pause,
            fallback: matches!(s.shedding.state, SheddingState::Fallback { .. }),
            signal: self.signal,
            closed: self.h.ctl.state == 0x03,
        }
    }

    /// Steps until the charge starts, then for `ms`.
    pub fn run(mut self, ms: u64) -> (Sim, Vec<Sample>) {
        while self.started.is_none() {
            self.step();
            assert!(self.h.now < 400_000, "no charge: {:?}", self.plant);
        }
        let samples = (0..ms / STEP_MS).map(|_| self.step()).collect();
        (self, samples)
    }
}
