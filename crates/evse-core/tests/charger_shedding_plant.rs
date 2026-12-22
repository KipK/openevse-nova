//! Load shedding in a house (change `m2-load-shedding`, task 3.12): the charger, the fake
//! controller, a vehicle with a reaction time and a ramp, `$GG` as block means, and a meter that
//! reports late. Virtual clock, integers.
//!
//! The figures of design D4.3 and D4.6 are printed by the ignored test at the end:
//! `cargo test -p evse-core --test charger_shedding_plant -- --ignored --nocapture`.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::collections::VecDeque;

use charger_support::{config, normal, ChargerHarness, Grid};
use evse_core::constraints::ControllerTarget;
use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::shedder::SheddingState;
use evse_core::shedding::{Fallback, Settings};
use link_support::FakeController;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

const STEP_MS: u64 = 100;
/// `$GG` is a mean over blocks of this length, polled every second: about 3.3 s late at worst.
const GG_BLOCK_MS: u64 = 1_100;
const LIMIT_W: i64 = 9_000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Report {
    /// Within 2 s of a change above 100 W, else every 30 s.
    OnChange,
    Every(u64),
}

/// From `from` on, `rate` mA per second down to `floor_ma`; back to full current at `to`.
#[derive(Clone, Copy, Debug)]
struct Taper {
    from: u64,
    to: u64,
    rate: i64,
    floor_ma: i64,
    /// Again and again, this long after each start; 0: once.
    again_ms: u64,
}

impl Taper {
    fn holds(&self, at: u64) -> bool {
        let since = at.wrapping_sub(self.from);
        let since = if at >= self.from && self.again_ms > 0 {
            since % self.again_ms
        } else {
            since
        };
        since < self.to - self.from
    }
}

#[derive(Clone, Debug)]
struct Plant {
    true_mv: i64,
    /// What the voltage topic says; `None`: the nominal 230 V.
    used_mv: Option<i32>,
    charger_phases: u8,
    vehicle_phases: i64,
    /// (from, W): the house load after its changes. The times run from the charge start.
    house: Vec<(u64, i64)>,
    rise_filter_s: u16,
    refresh_delay_s: u16,
    report: Report,
    /// From the measurement to Nova.
    meter_delay_ms: u64,
    /// The per-phase current limit instead of the power limit, the same room at 230 V.
    by_current: bool,
    /// With `by_current`: a power limit 2,000 W higher too, its topic reported apart, this much
    /// earlier than the current.
    power_too: Option<(Report, u64)>,
    vehicle_max_ma: i64,
    /// From the closed relay to the first current.
    start_delay_ms: u64,
    /// While it does not want to draw, the vehicle holds the controller in state B, relay open;
    /// else it stays in C at 0 A.
    waits_in_b: bool,
    /// The `$AT` of each change between B and C is lost: Nova learns it from the next `$GS`.
    at_lost: bool,
    react_ms: u64,
    /// mA per second on the way up; on the way down at least 6 A per second.
    ramp: i64,
    /// Drawn above the pilot.
    above_pilot_ma: i64,
    gg_permille: i64,
    gg_offset_ma: i64,
    /// `$GG` tells no value in these times after the charge start.
    gg_lost: Vec<(u64, u64)>,
    /// The vehicle stops by itself in this time after the charge start, then starts again.
    vehicle_off: (u64, u64),
    /// The vehicle draws less by itself for a time.
    taper: Option<Taper>,
    /// A controller power cycle at this time, silent for 12 s.
    reboot_at: Option<u64>,
}

impl Plant {
    fn new(house_w: i64) -> Plant {
        Plant {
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

    fn longest_report_ms(&self) -> u64 {
        match self.report {
            Report::OnChange => 30_000,
            Report::Every(ms) => ms,
        }
    }

    fn house_w(&self, at: u64) -> i64 {
        let change = self.house.iter().rev().find(|(from, _)| *from <= at);
        change.unwrap_or(&self.house[0]).1
    }

    /// The highest vehicle current within the limit, at the true voltage.
    fn true_cap_ma(&self, at: u64) -> i64 {
        (LIMIT_W - self.house_w(at)) * 1_000_000 / (self.true_mv * i64::from(self.charger_phases))
    }

    /// The clamp to the command hides a `$GG` too high only for a vehicle that takes it all.
    fn follows_when_gg_is_high(&mut self) {
        if (self.gg_permille, self.gg_offset_ma) != (1_000, 0) {
            self.vehicle_max_ma = 32_000;
        }
    }

    fn settings(&self) -> Settings {
        Settings {
            enabled: true,
            power_limit_w: match (self.by_current, self.power_too) {
                (false, _) => LIMIT_W as u32,
                (true, None) => 0,
                (true, Some(_)) => LIMIT_W as u32 + 2_000,
            },
            current_limit_ma: if self.by_current {
                (LIMIT_W * 1_000 / 230) as u32
            } else {
                0
            },
            refresh_delay_s: self.refresh_delay_s,
            fallback: Fallback::Stop,
            rise_filter_s: self.rise_filter_s,
        }
    }
}

/// What one step shows.
#[derive(Clone, Copy, Debug)]
struct Sample {
    /// Since the charge start.
    at: u64,
    grid_w: i64,
    ev_ma: i64,
    cap_ma: Option<u32>,
    paused: bool,
    fallback: bool,
}

/// One topic.
struct Meter {
    quantity: Quantity,
    report: Report,
    offset_ms: u64,
    /// (last sample sent, when); the next sample time of the 2 s sampling.
    reported: Option<(i64, u64)>,
    in_flight: VecDeque<(u64, i32)>,
}

impl Meter {
    fn new(quantity: Quantity, report: Report, offset_ms: u64) -> Meter {
        Meter {
            quantity,
            report,
            offset_ms,
            reported: None,
            in_flight: VecDeque::new(),
        }
    }
}

struct Sim {
    plant: Plant,
    h: ChargerHarness,
    /// Harness time of the first closed relay with live readings.
    started: Option<u64>,
    /// (time, pilot) for the reaction time.
    pilots: VecDeque<(u64, i64)>,
    /// Since when the controller lets the vehicle draw (B or C).
    awake_at: Option<u64>,
    ev_ma: i64,
    /// What the vehicle allows itself during its taper.
    taper_ma: Option<i64>,
    block_ma_ms: i64,
    gg_ma: i32,
    meters: Vec<Meter>,
    /// (measured at, received at) of every report of the first meter.
    reports: Vec<(u64, u64)>,
    /// Phase of the `$GG` blocks and of the meter against the harness clock.
    phase_ms: u64,
}

impl Sim {
    fn new(plant: Plant, phase_ms: u64) -> Sim {
        let mut cfg = config();
        cfg.installer_phases = plant.charger_phases;
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        let mut h = ChargerHarness::new(cfg, normal(32_000), ctl);
        h.ctl.gg_ma = Some(0);
        let mut grid = Grid::new(plant.settings());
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
        }
    }

    fn since_start(&self) -> u64 {
        self.started.map_or(0, |s| self.h.now - s)
    }

    fn vehicle(&mut self) {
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

    fn controller(&mut self) {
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

    fn grid_w(&self) -> i64 {
        self.plant.house_w(self.since_start())
            + self.ev_ma * self.plant.true_mv * self.plant.vehicle_phases / 1_000_000
    }

    fn meter(&mut self) {
        let now = self.h.now;
        let grid_w = self.grid_w();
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
            if due {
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

    fn step(&mut self) -> Sample {
        self.vehicle();
        self.controller();
        self.meter();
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
        }
    }

    /// Steps until the charge starts, then for `ms`.
    fn run(mut self, ms: u64) -> (Sim, Vec<Sample>) {
        while self.started.is_none() {
            self.step();
            assert!(self.h.now < 400_000, "no charge: {:?}", self.plant);
        }
        let samples = (0..ms / STEP_MS).map(|_| self.step()).collect();
        (self, samples)
    }
}

/// When the grid was last over the limit, by more than the rounding of a reading.
fn last_over(samples: &[Sample]) -> Option<&Sample> {
    samples.iter().rev().find(|s| s.grid_w > LIMIT_W + 1)
}

fn report() -> impl Strategy<Value = Report> {
    prop_oneof![
        3 => Just(Report::OnChange),
        1 => Just(Report::Every(1_000)),
        1 => Just(Report::Every(2_000)),
        1 => Just(Report::Every(10_000)),
        1 => Just(Report::Every(30_000)),
    ]
}

prop_compose! {
    /// A house that leaves `cap` mA for the vehicle, everything else random within INV16.
    fn plant(caps: std::ops::Range<i64>)(
        cap in caps,
        three in any::<bool>(),
        rise_filter_s in prop_oneof![Just(0u16), Just(20), Just(60)],
        report in report(),
        meter_delay in 3u64..=50,
        start_delay in 0u64..=80,
        react in 2u64..=30,
        ramp in prop_oneof![500i64..3_000, 3_000i64..10_000, Just(1_000_000)],
        waits_in_b in any::<bool>(),
        at_lost in any::<bool>(),
        vehicle_max_ma in prop_oneof![2 => Just(32_000i64), 1 => 6_000i64..32_000],
        gg in prop_oneof![2 => Just((1_000i64, 0i64)), 1 => Just((1_100, 0)), 1 => Just((1_000, 600))],
    ) -> Plant {
        let phases = if three { 3 } else { 1 };
        Plant {
            charger_phases: phases as u8,
            vehicle_phases: phases,
            rise_filter_s,
            report,
            meter_delay_ms: meter_delay * 100,
            start_delay_ms: start_delay * 100,
            waits_in_b,
            at_lost,
            react_ms: react * 100,
            ramp,
            vehicle_max_ma,
            gg_permille: gg.0,
            gg_offset_ma: gg.1,
            // Rounded down, so the true cap is at least `cap`.
            ..Plant::new(LIMIT_W - (cap * 230 * phases + 999) / 1_000)
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Gap {
    None,
    Lost(u64, u64),
    Always,
    /// The vehicle stops at `.0` and starts again `.1` later; `$GG` is lost from 1 s before.
    VehicleStops(u64, u64),
    Reboot(u64),
}

fn gap() -> impl Strategy<Value = Gap> {
    prop_oneof![
        2 => Just(Gap::None),
        3 => (0u64..100, 30u64..=150).prop_map(|(at, long)| Gap::Lost(at * 1_000, long * 100)),
        1 => Just(Gap::Always),
        3 => (30u64..100, 30u64..=300).prop_map(|(at, long)| Gap::VehicleStops(at * 1_000, long * 100)),
        2 => (20u64..100).prop_map(|at| Gap::Reboot(at * 1_000)),
    ]
}

/// The same cases at every run: the bounds here are about sums of delays, and a case that breaks
/// one is a finding to look at, not a red CI on an unrelated change.
fn seeded() -> ProptestConfig {
    ProptestConfig {
        rng_seed: RngSeed::Fixed(0x5EED),
        ..ProptestConfig::with_cases(1_000)
    }
}

fn apply_gap(plant: &mut Plant, gap: Gap) {
    match gap {
        Gap::None => {}
        Gap::Lost(at, long) => plant.gg_lost = vec![(at, at + long)],
        Gap::Always => plant.gg_lost = vec![(0, u64::MAX)],
        Gap::VehicleStops(at, long) => {
            plant.vehicle_off = (at, at + long);
            plant.gg_lost = vec![(at - 1_000, at + long)];
        }
        Gap::Reboot(at) => plant.reboot_at = Some(at),
    }
}

proptest! {
    #![proptest_config(seeded())]

    /// INV16.
    #[test]
    fn scenario_constant_house_load_never_pauses_a_charge(
        mut plant in plant(7_000..38_000),
        gap in gap(),
        phase in 0u64..300,
    ) {
        apply_gap(&mut plant, gap);
        check_constant_house(plant, gap, phase * 100)?;
    }
}

/// INV16 at a constant house load.
///
/// How far the cap may go under the true one: a reading that shows the vehicle at `I`, taken
/// with a highest `$GG` of `G`, gives the true cap less `I − G`. While `$GG` is heard, the next
/// values make up for it within the 7 s of the fall. In 7 polls one is at most 0.95 s old, the
/// report is 0.3 s old at least, and only a ramp of 7 s or more matters (4.6 A/s for 32 A): so
/// `I − G` is at most 4.6 × 0.65 = 3 A ([`UNDER_MA`]; 1.8 A seen in 200,000 random plants).
/// A vehicle that leaves before `$GG` is back keeps its `G`: see [`unheard_ma`].
fn check_constant_house(plant: Plant, gap: Gap, phase_ms: u64) -> Result<(), TestCaseError> {
    let true_cap = plant.true_cap_ma(0);
    let unheard = unheard_ma(&plant, gap);
    // The one way to a pause: near the minimum, and not without end.
    let may_pause = true_cap - unheard < 6_000;
    let (_, samples) = Sim::new(plant, phase_ms).run(200_000);
    for s in &samples {
        let cap = i64::from(s.cap_ma.unwrap());
        prop_assert!(!s.fallback, "{s:?}");
        prop_assert!(s.grid_w <= LIMIT_W, "over, {s:?}, true cap {true_cap}");
        if !may_pause {
            prop_assert!(cap >= 6_000, "shedding paused, {s:?}, true cap {true_cap}");
            let least = true_cap - unheard.max(UNDER_MA);
            prop_assert!(
                cap >= least,
                "too low, {s:?}, true cap {true_cap}, least {least}"
            );
        }
    }
    Ok(())
}

const UNDER_MA: i64 = 3_000;

/// What a vehicle still on its first ramp may add between the last `$GG` and the moment it
/// leaves: `$GG` is the mean of a block (its middle is 0.55 s before its end), read up to 1.1 s
/// after that end, and heard up to 1 s before the loss; then the time from the loss to the end.
fn unheard_ma(plant: &Plant, gap: Gap) -> i64 {
    const GG_AGE_MS: u64 = 2_650;
    let (lost_at, leaves_at) = match gap {
        Gap::VehicleStops(at, _) => (at - 1_000, at),
        Gap::Reboot(at) => (at, at),
        Gap::None | Gap::Lost(..) | Gap::Always => return 0,
    };
    let ramp_ends = plant.start_delay_ms.max(plant.react_ms) + 32_000_000 / plant.ramp as u64;
    if lost_at > ramp_ends + GG_AGE_MS {
        return 0;
    }
    plant.ramp * (GG_AGE_MS + leaves_at - lost_at) as i64 / 1_000
}

/// Review 3.13: 27,259 mA for a true cap of 29,608. The reading measured at 26.8 s has the
/// vehicle at 28.2 A; the last `$GG` before the loss said 25.9 A, its 0.6 A too much included.
#[test]
fn a_vehicle_that_leaves_before_gg_is_back_lowers_the_cap() {
    let gap = Gap::VehicleStops(27_000, 3_000);
    let mut plant = Plant {
        charger_phases: 3,
        vehicle_phases: 3,
        rise_filter_s: 20,
        report: Report::Every(30_000),
        meter_delay_ms: 2_900,
        react_ms: 2_700,
        start_delay_ms: 2_900,
        ramp: 1_180,
        gg_offset_ma: 600,
        ..Plant::new(LIMIT_W - (29_608 * 690 + 999) / 1_000)
    };
    apply_gap(&mut plant, gap);
    check_constant_house(plant.clone(), gap, 16_700).unwrap();
    let (_, samples) = Sim::new(plant, 16_700).run(200_000);
    let lowest = samples.iter().map(|s| s.cap_ma.unwrap()).min();
    assert_eq!(lowest, Some(27_259));
    // The next report puts it right, after the rise filter.
    assert_eq!(samples.last().unwrap().cap_ma, Some(29_608));
}

/// The limit of INV16: the controller reboots during the slow first ramp of a vehicle with a
/// true cap near the minimum. The cap goes under 6 A, so shedding pauses the charge once.
#[test]
fn a_reboot_during_a_slow_first_ramp_near_the_minimum_can_pause_once() {
    let mut plant = Plant {
        rise_filter_s: 60,
        meter_delay_ms: 4_500,
        react_ms: 2_800,
        start_delay_ms: 7_000,
        ramp: 547,
        ..Plant::new(7_385)
    };
    apply_gap(&mut plant, Gap::Reboot(20_000));
    assert_eq!(plant.true_cap_ma(0), 7_021);
    let (sim, samples) = Sim::new(plant, 17_100).run(300_000);
    let pauses = samples.windows(2).filter(|w| !w[0].paused && w[1].paused);
    assert_eq!(pauses.count(), 1);
    assert!(samples.iter().all(|s| s.grid_w <= LIMIT_W));
    let last = samples.last().unwrap();
    assert_eq!((last.cap_ma, last.ev_ma), (Some(7_021), 7_000));
    assert_eq!(sim.h.ctl.state, 0x03);
}

/// The longest time between two reports while the vehicle moves.
fn report_gap_ms(report: Report) -> u64 {
    match report {
        Report::OnChange => 2_000,
        Report::Every(ms) => ms,
    }
}

/// How far a vehicle that slows by itself, then goes back to full current, can take the cap over
/// the true one, with any rise filter (design, final safety review 8.2). A reading that shows the
/// vehicle at `I`, with a lowest `$GG` of `G`, gives the true cap plus `G − I`. Two parts:
/// - `$GG` too high: its error, however long the filter. `G` is at most the command, so 10 % is
///   the command / 11: 2.91 A of 32 A.
/// - `$GG` late, with one report per second or faster: every reading of the filter time W must be
///   wrong, but in 1 poll of 11 `$GG` is no more than 0.25 s behind the meter, and each poll is
///   0.1 s less behind than the one before. With W under 11 s, down to its 7 s, the best poll can
///   be 0.1 s more behind for each second missing. The slowdown lasts W, so it is 32 A / W at
///   most: with 11 s or more 32 A / W × 0.25 s = 8 A·s / W, with 7 s 3 A.
fn above_true_cap_ma(plant: &Plant) -> i64 {
    let too_high = 32_000 - 32_000_000 / plant.gg_permille + plant.gg_offset_ma;
    let late = if report_gap_ms(plant.report) <= 1_000 {
        let filter_s = i64::from(plant.rise_filter_s.max(7));
        let behind_ms = 250 + 100 * (11 - filter_s).max(0);
        32 * behind_ms / filter_s
    } else {
        0
    };
    too_high + late
}

/// A vehicle that slows by itself at any moment between two reports: from 0.5 A/s to at once, for
/// 0.2 s to 150 s.
fn taper() -> impl Strategy<Value = Taper> {
    (
        900u64..1_200,
        prop_oneof![3 => 500i64..=6_000, 1 => Just(1_000_000)],
        prop_oneof![Just(0i64), 0i64..31_000],
        prop_oneof![1 => 2u64..=40, 3 => 5u64..=1_500],
    )
        .prop_map(|(from, rate, floor_ma, long)| Taper {
            from: from * 100,
            to: (from + long) * 100,
            rate,
            floor_ma,
            again_ms: 0,
        })
}

/// A plant with such a vehicle, any rise filter and any time between two reports.
fn slowing_plant() -> impl Strategy<Value = Plant> {
    let fast = prop::option::weighted(0.1, Just(Report::Every(500)));
    (plant(7_000..38_000), 0u16..=60, fast, taper()).prop_map(
        |(plant, rise_filter_s, fast, taper)| Plant {
            rise_filter_s,
            report: fast.unwrap_or(plant.report),
            taper: Some(taper),
            ..plant
        },
    )
}

fn pauses(samples: &[Sample]) -> usize {
    let starts = samples.windows(2).filter(|w| !w[0].paused && w[1].paused);
    starts.count()
}

/// How long the grid may stay over the limit, as in INV17: until the next report is followed.
/// With a `$GG` too high, more reports. A vehicle that takes all it is told: one, since the
/// command can still rise by a step after the vehicle is back. A vehicle under its command: one
/// for each ampere of error, and one.
fn over_bound_ms(plant: &Plant) -> u64 {
    let report = plant.longest_report_ms() + plant.meter_delay_ms;
    let more = if (plant.gg_permille, plant.gg_offset_ma) == (1_000, 0) {
        0
    } else if plant.vehicle_max_ma == 32_000 {
        1
    } else {
        4
    };
    report + follow_ms(plant, 32_000) + 1_000 + more * (report + 8_000)
}

/// INV16 for a vehicle that slows by itself.
///
/// High side: over the limit by what [`above_true_cap_ma`] gives at most (nothing with an exact
/// `$GG` and reports 2 s apart or more), and for [`over_bound_ms`] at most.
///
/// Low side: as for any vehicle until the grid is over the limit. Then the cap falls at once,
/// with a `$GG` up to 2.65 s behind a vehicle that comes back at its ramp, so by more than
/// [`UNDER_MA`]. That can pause the charge, once, and the cap is right again after two rises.
fn check_slowing_vehicle(plant: Plant, phase_ms: u64) -> Result<(), TestCaseError> {
    let over_w = above_true_cap_ma(&plant) * 230 * plant.vehicle_phases / 1_000;
    let over_ms = over_bound_ms(&plant);
    let true_cap = plant.true_cap_ma(0);
    let least = (true_cap - UNDER_MA).max(6_000);
    let least_after = true_cap - UNDER_MA.max(plant.ramp * 2_650 / 1_000);
    let returned = plant.taper.unwrap().to + 32_000_000 / plant.ramp as u64;
    // A rise waits up to 1.125 times the filter; 60 s for a dwell and the next reports.
    let settled = u64::from(plant.rise_filter_s) * 2_250 + 60_000;
    let (_, samples) = Sim::new(plant, phase_ms).run(returned + over_ms + settled);
    let first_over = samples.iter().position(|s| s.grid_w > LIMIT_W);
    let (before, after) = samples.split_at(first_over.unwrap_or(samples.len()));
    for s in before {
        prop_assert!(
            i64::from(s.cap_ma.unwrap()) >= least,
            "{s:?}, least {least}"
        );
    }
    for s in after {
        prop_assert!(s.grid_w <= LIMIT_W + over_w, "{s:?}, {over_w} W allowed");
        // During a stop the cap says when to restart, from readings that still hold the vehicle.
        let cap_ma = i64::from(s.cap_ma.unwrap());
        prop_assert!(
            s.paused || cap_ma >= least_after,
            "{s:?}, least {least_after}"
        );
    }
    if let Some(over) = after.first() {
        let took = back_under_ms(&samples, over.at);
        prop_assert!(took <= over_ms, "over for {took} ms, bound {over_ms}");
        let may_pause = usize::from(least_after < 6_000);
        prop_assert!(pauses(&samples) <= may_pause, "{} pauses", pauses(&samples));
    }
    let last = samples.last().unwrap();
    prop_assert!(last.grid_w <= LIMIT_W && !last.paused, "{last:?}");
    prop_assert!(
        i64::from(last.cap_ma.unwrap()) >= least,
        "{last:?}, least {least}"
    );
    Ok(())
}

/// (highest cap above the true one, highest power over the limit, time over it).
fn overshoot(plant: Plant, phase_ms: u64) -> (i64, i64, u64) {
    let true_cap = plant.true_cap_ma(0);
    let run_ms = plant.taper.unwrap().to + 80_000;
    let (_, samples) = Sim::new(plant, phase_ms).run(run_ms);
    let cap = samples.iter().map(|s| i64::from(s.cap_ma.unwrap())).max();
    let grid = samples.iter().map(|s| s.grid_w).max();
    let over = samples.iter().filter(|s| s.grid_w > LIMIT_W).count() as u64;
    (
        cap.unwrap() - true_cap,
        grid.unwrap() - LIMIT_W,
        over * STEP_MS,
    )
}

/// One dip of the vehicle under a meter that may measure its bottom.
fn dip(true_cap_ma: i64, report: Report, rise_filter_s: u16, taper: Taper) -> Plant {
    Plant {
        rise_filter_s,
        report,
        taper: Some(taper),
        ..Plant::new(LIMIT_W - (true_cap_ma * 230 + 999) / 1_000)
    }
}

/// Down by 1.5 A/s for 7.7 s, then back at once.
const SLOW_DIP: Taper = Taper {
    from: 90_000,
    to: 97_700,
    rate: 1_500,
    floor_ma: 0,
    again_ms: 0,
};

/// 0.7 s at 0 A.
const INSTANT_DIP: Taper = Taper {
    from: 97_000,
    to: 97_700,
    rate: 1_000_000,
    floor_ma: 0,
    again_ms: 0,
};

/// One report measures the bottom of a dip that `$GG`, a mean, never shows. Until 2026-12-22 the
/// cap rose on it alone when the filter was shorter than the time between two reports: with
/// reports every 10 s and a filter of 7 s, by 1,202 and 12,727 mA over the true cap here, for
/// 12.4 s.
#[test]
fn a_dip_never_goes_over_the_limit_with_any_filter() {
    let reports = [1_000, 2_000, 10_000, 30_000].map(Report::Every);
    for report in reports.into_iter().chain([Report::OnChange]) {
        for rise_filter_s in [0, 7, 10, 20, 60] {
            for taper in [SLOW_DIP, INSTANT_DIP] {
                for (true_cap_ma, phase_ms) in [(28_900, 0), (20_000, 0), (20_000, 12_300)] {
                    let plant = dip(true_cap_ma, report, rise_filter_s, taper);
                    let case = format!("{plant:?}, {phase_ms}");
                    let (cap_ma, over_w, over_ms) = overshoot(plant, phase_ms);
                    assert!(cap_ma <= 0 && over_w <= 0 && over_ms == 0, "{case}");
                }
            }
        }
    }
}

/// The limit of INV16 with any filter: a vehicle that dips in step with the meter. Every report
/// measures a dip, so they all agree on a room that is not there. The size has no bound but the
/// installer maximum; one report that sees the vehicle ends it.
#[test]
fn dips_in_step_with_the_reports_still_go_over_the_limit() {
    let in_step = Taper {
        again_ms: 10_000,
        ..INSTANT_DIP
    };
    for (rise_filter_s, measured) in [(7, (12_727, 2_760)), (60, (7_272, 1_610))] {
        let plant = dip(20_000, Report::Every(10_000), rise_filter_s, in_step);
        let (cap_ma, over_w, _) = overshoot(plant, 0);
        assert_eq!((cap_ma, over_w), measured);
    }
}

/// The limit with any filter: `$GG` reads too high and the vehicle draws less than its command
/// for longer than the filter. No reading shows the error before the vehicle is back at full
/// current. The size is the error of `$GG`, derived; the exact values are measured.
#[test]
fn scenario_vehicle_slows_down_by_itself_then_returns_to_full_current() {
    let plateau = |gg_permille| Plant {
        rise_filter_s: 60,
        report: Report::Every(30_000),
        gg_permille,
        taper: Some(Taper {
            from: 90_000,
            to: 208_000,
            rate: 1_000,
            floor_ma: 25_000,
            again_ms: 0,
        }),
        ..Plant::new(LIMIT_W - (27_900 * 230 + 999) / 1_000)
    };
    check_slowing_vehicle(plateau(1_100), 0).unwrap();
    assert_eq!(overshoot(plateau(1_100), 0), (2_000, 253, 30_000));
    let (_, over_w, over_ms) = overshoot(plateau(1_000), 0);
    assert!(over_w <= 0 && over_ms == 0);
}

/// The time the vehicle needs to follow a decrease from `ev_ma`.
fn follow_ms(plant: &Plant, ev_ma: i64) -> u64 {
    plant.react_ms + (ev_ma * 1_000 / plant.ramp.max(6_000)) as u64 + STEP_MS
}

/// When a change at `at` is over: the grid under the limit for the rest of the run.
fn back_under_ms(samples: &[Sample], at: u64) -> u64 {
    last_over(samples).map_or(0, |s| (s.at + STEP_MS).saturating_sub(at))
}

/// One change of the house load at `CHANGE_MS`, the vehicle steady; the grid must be back under
/// the limit within P + D + F + 1 s, P + D read from the first report that shows the change.
/// `more_ms` on top.
fn check_one_appliance(
    mut plant: Plant,
    after_cap_ma: i64,
    phase: u64,
    more_ms: u64,
) -> Result<(), TestCaseError> {
    const CHANGE_MS: u64 = 120_000;
    let watts = plant.true_mv * plant.vehicle_phases;
    let before = plant.house[0].1;
    let after = (LIMIT_W - (after_cap_ma * watts + 999_999) / 1_000_000).max(before);
    plant.house = vec![(0, before), (CHANGE_MS, after)];
    let (sim, samples) = Sim::new(plant.clone(), phase * 100).run(CHANGE_MS + 120_000);
    let changed = sim.started.unwrap() + CHANGE_MS;
    let steady = samples[(CHANGE_MS / STEP_MS - 100) as usize..(CHANGE_MS / STEP_MS - 1) as usize]
        .iter()
        .all(|s| s.ev_ma == samples[(CHANGE_MS / STEP_MS - 1) as usize].ev_ma);
    prop_assert!(steady);
    let ev_ma = samples[(CHANGE_MS / STEP_MS - 1) as usize].ev_ma;
    let shown = sim
        .reports
        .iter()
        .find(|(measured, _)| *measured >= changed)
        .unwrap()
        .1
        - changed;
    let bound = shown + follow_ms(&plant, ev_ma) + 1_000 + more_ms;
    let took = back_under_ms(&samples, CHANGE_MS);
    prop_assert!(took <= bound, "{took} ms, bound {bound}, {plant:?}");
    Ok(())
}

/// Four changes within a minute: P + 3 × (D + F) + 40 s after the last one.
fn check_several_changes(
    mut plant: Plant,
    caps: [i64; 4],
    gaps: [u64; 3],
    phase: u64,
) -> Result<(), TestCaseError> {
    let watts = plant.true_mv * plant.vehicle_phases;
    let mut at = 120_000;
    let mut house = vec![plant.house[0]];
    for (i, cap) in caps.into_iter().enumerate() {
        if i > 0 {
            at += gaps[i - 1] * 1_000;
        }
        house.push((at, LIMIT_W - (cap * watts + 999_999) / 1_000_000));
    }
    plant.house = house;
    let (_, samples) = Sim::new(plant.clone(), phase * 100).run(at + 180_000);
    let bound =
        plant.longest_report_ms() + 3 * (plant.meter_delay_ms + follow_ms(&plant, 32_000)) + 40_000;
    let took = back_under_ms(&samples, at);
    prop_assert!(took <= bound, "{took} ms, bound {bound}, {plant:?}");
    Ok(())
}

proptest! {
    #![proptest_config(seeded())]

    /// INV16, the high side.
    #[test]
    fn property_a_vehicle_that_slows_by_itself_goes_over_by_the_gg_error_at_most(
        plant in slowing_plant(),
        phase in 0u64..300,
    ) {
        check_slowing_vehicle(plant, phase * 100)?;
    }

    /// INV16, the high side with an exact `$GG`: one dip, over just after a report measured its
    /// bottom, with any filter, any time between two reports, and one or two inputs out of step,
    /// never goes over. Only a `$GG` late against one report per second or faster can take it
    /// over, by [`above_true_cap_ma`].
    #[test]
    fn property_one_dip_of_the_vehicle_never_goes_over_the_limit(
        plant in slowing_plant(),
        every_s in prop::option::of(1u64..=30),
        power_too in prop::option::of((prop_oneof![
            1 => Just(Report::OnChange),
            3 => (1u64..=30).prop_map(|s| Report::Every(s * 1_000)),
        ], 0u64..300)),
        to_after in 1u64..=10,
        phase in 0u64..300,
    ) {
        let report = every_s.map_or(Report::OnChange, |s| Report::Every(s * 1_000));
        let mut plant = Plant { report, gg_permille: 1_000, gg_offset_ma: 0, ..plant };
        if let Some((report, offset)) = power_too {
            let true_cap = plant.true_cap_ma(0);
            (plant.charger_phases, plant.vehicle_phases) = (1, 1);
            plant.house = vec![(0, LIMIT_W - (true_cap * 230 + 999) / 1_000)];
            plant.by_current = true;
            plant.power_too = Some((report, offset * 100));
        }
        // The same run without the dip says when the first input reports.
        let taper = plant.taper.take().unwrap();
        let (sim, _) = Sim::new(plant.clone(), phase * 100).run(taper.to + 31_000);
        let from_start = sim.reports.iter().map(|(at, _)| at.saturating_sub(sim.started.unwrap()));
        let bottom = from_start.into_iter().find(|at| *at >= taper.to).unwrap();
        let later = bottom + to_after * 100 - taper.to;
        plant.taper = Some(Taper { from: taper.from + later, to: taper.to + later, ..taper });
        let allowed_w = above_true_cap_ma(&plant) * 230 * plant.vehicle_phases / 1_000;
        let (_, over_w, _) = overshoot(plant, phase * 100);
        // 1 W: the rounding of a reading.
        prop_assert!(over_w <= allowed_w + 1, "{over_w} W, {allowed_w} allowed");
    }

    /// INV17, one change. `$GG` exact, or too high with a vehicle that takes what it is told: the
    /// clamp to the command then removes the error.
    #[test]
    fn scenario_one_appliance_during_a_steady_charge(
        mut plant in plant(12_000..38_000),
        after_cap in 7_000i64..25_000,
        phase in 0u64..300,
    ) {
        plant.follows_when_gg_is_high();
        check_one_appliance(plant, after_cap, phase, 0)?;
    }

    /// The limit of INV17: a vehicle under its command and a `$GG` too high. The clamp does not
    /// see the error, so the cap comes down in steps, each on the next report.
    #[test]
    fn property_a_vehicle_under_its_command_with_gg_too_high_takes_more_reports(
        mut plant in plant(30_000..38_000),
        vehicle_max_ma in 8_000i64..28_000,
        offset in any::<bool>(),
        after_cap in 7_000i64..25_000,
        phase in 0u64..300,
    ) {
        plant.vehicle_max_ma = vehicle_max_ma;
        (plant.gg_permille, plant.gg_offset_ma) = if offset { (1_000, 600) } else { (1_100, 0) };
        // Each report lowers the command by 1 A at least, until it is under what the vehicle
        // draws: one step per ampere of error (2.8 A at most), and one more. A step waits for the
        // old current to leave the window (8 s), then for a report.
        let more_ms = 4 * (plant.longest_report_ms() + 8_000 + plant.meter_delay_ms);
        check_one_appliance(plant, after_cap, phase, more_ms)?;
    }

    /// INV17, four changes within a minute.
    #[test]
    fn property_several_changes_within_a_minute_end_under_the_limit(
        mut plant in plant(7_000..38_000),
        caps in proptest::array::uniform4(7_000i64..38_000),
        gaps in proptest::array::uniform3(2u64..=20),
        phase in 0u64..300,
    ) {
        plant.follows_when_gg_is_high();
        check_several_changes(plant, caps, gaps, phase)?;
    }

    /// Safety re-check N1: a vehicle at 10 A under a 32 A command, `$GG` silent for good, then an
    /// overload. It must come down with what the vehicle drew last, not with the command.
    #[test]
    fn property_a_vehicle_under_its_command_comes_down_without_gg(
        mut plant in plant(34_000..38_000),
        after_cap in 7_000i64..9_500,
        phase in 0u64..300,
    ) {
        plant.vehicle_max_ma = 10_000;
        plant.gg_lost = vec![(60_000, u64::MAX)];
        // The two faults together are not claimed: a last value too high takes a second report.
        plant.gg_permille = 1_000;
        plant.gg_offset_ma = 0;
        check_one_appliance(plant, after_cap, phase, 0)?;
    }

    /// INV10.
    #[test]
    fn scenario_single_phase_vehicle_on_a_three_phase_charger(
        over_w in prop_oneof![Just(2_000i64), 100i64..3_300],
        period_s in 15u64..=30,
        delay in 3u64..=50,
        rise_filter_s in prop_oneof![Just(0u16), Just(20), Just(60)],
        phase in 0u64..300,
    ) {
        const CHANGE_MS: u64 = 60_000;
        let ev_w = 32 * 230;
        let mut plant = Plant::new(1_000);
        plant.house.push((CHANGE_MS, LIMIT_W + over_w - ev_w));
        plant.charger_phases = 3;
        // Enough room for 32 A on three phases never exists: the vehicle starts under less, so
        // give it one phase's worth from an exporting house.
        plant.house[0].1 = LIMIT_W - 32 * 230 * 3 - 1_000;
        plant.report = Report::Every(period_s * 1_000);
        plant.meter_delay_ms = delay * 100;
        plant.rise_filter_s = rise_filter_s;
        let (sim, samples) = Sim::new(plant, phase * 100).run(CHANGE_MS + 13 * 30_000);
        let changed = sim.started.unwrap() + CHANGE_MS;
        let after: Vec<_> = samples.iter().filter(|s| s.at > CHANGE_MS).collect();
        prop_assert_eq!(after[0].ev_ma, 32_000);
        prop_assert!(after.iter().all(|s| s.grid_w <= LIMIT_W + over_w));
        let took = back_under_ms(&samples, CHANGE_MS);
        let read = sim.reports.iter()
            .filter(|(measured, received)| *measured >= changed && *received <= changed + took)
            .count();
        prop_assert!(took > 0 && read <= 10, "{read} readings");
    }

    /// INV15, third clause: the voltage used from the true one up to 480 V, the house constant or
    /// falling, no reading takes the grid over the limit.
    #[test]
    fn property_a_voltage_too_high_never_takes_the_grid_over_the_limit(
        mut plant in plant(7_000..38_000),
        used_mv in 230_000i32..=480_000,
        falls_by_w in 0i64..5_000,
        phase in 0u64..300,
    ) {
        plant.used_mv = Some(used_mv);
        // The same room at the voltage used, else the charge need not start at all.
        let room_w = (LIMIT_W - plant.house[0].1) * i64::from(used_mv) / plant.true_mv;
        let house = LIMIT_W - room_w;
        plant.house[0].1 = house;
        plant.house.push((100_000, house - falls_by_w));
        let (_, samples) = Sim::new(plant, phase * 100).run(250_000);
        prop_assert!(last_over(&samples).is_none(), "{:?}", last_over(&samples));
    }
}

#[test]
fn scenario_line_to_line_voltage_on_a_single_phase_charger() {
    let mut plant = Plant::new(0);
    plant.house.push((60_000, 5_000));
    plant.used_mv = Some(400_000);
    plant.report = Report::Every(15_000);
    plant.rise_filter_s = 0;
    let (sim, samples) = Sim::new(plant, 0).run(300_000);
    let changed = sim.started.unwrap() + 60_000;
    let receipts: Vec<u64> = sim
        .reports
        .iter()
        .filter(|(measured, _)| *measured > changed)
        .map(|(_, received)| received - sim.started.unwrap())
        .collect();
    let at = |ms: u64| samples.iter().find(|s| s.at >= ms).unwrap();
    assert_eq!(at(receipts[0] + STEP_MS).cap_ma, Some(23_600));
    let under = samples.iter().filter(|s| s.at >= receipts[4]);
    assert!(under.clone().count() > 0);
    assert!(under.clone().all(|s| s.grid_w <= LIMIT_W));
}

/// INV11.
#[test]
fn scenario_vehicle_paused_at_constant_house_load() {
    for ramp in [500, 1_000_000] {
        let mut plant = Plant::new(LIMIT_W - 16_500 * 230 / 1_000);
        plant.ramp = ramp;
        plant.rise_filter_s = 0;
        let (mut sim, samples) = Sim::new(plant, 0).run(100_000);
        let charging = samples.last().unwrap();
        assert_eq!(charging.ev_ma, 16_000);
        sim.h.command(evse_core::charger::Command::Pause).unwrap();
        for _ in 0..600 {
            let paused = sim.step();
            assert!(
                paused.cap_ma.unwrap().abs_diff(charging.cap_ma.unwrap()) <= 1_000,
                "{paused:?}"
            );
        }
        assert_eq!(sim.ev_ma, 0);
    }
}

/// A house load that alternates every `half_period_ms` between a cap of 4 A and one of 10 A.
fn oscillating(half_period_ms: u64, rise_filter_s: u16, phase: u64) -> (Sim, Vec<Sample>) {
    let with_cap = |cap: i64| LIMIT_W - cap * 230 / 1_000;
    let mut plant = Plant::new(with_cap(10_100));
    for i in 1..=600_000 / half_period_ms {
        let cap = if i % 2 == 1 { 4_000 } else { 10_100 };
        plant.house.push((i * half_period_ms, with_cap(cap)));
    }
    plant.report = Report::Every(1_000);
    plant.rise_filter_s = rise_filter_s;
    Sim::new(plant, phase * 100).run(600_000)
}

/// INV12, first half.
#[test]
fn scenario_house_load_oscillating_around_the_limit() {
    for rise_filter_s in [0, 60, 300] {
        for phase in [0, 13, 27] {
            let (_, samples) = oscillating(5_000, rise_filter_s, phase);
            let first = samples.iter().position(|s| s.paused).unwrap();
            assert!(samples[first + 50..].iter().all(|s| s.ev_ma == 0));
        }
    }
}

/// INV12, second half.
#[test]
fn scenario_slow_oscillation() {
    for rise_filter_s in [0, 60, 300] {
        for phase in [0, 13, 27] {
            let (sim, _) = oscillating(40_000, rise_filter_s, phase);
            // From the first pause on: the wake that started the charge is not a resume.
            let wakes: Vec<u64> = sim
                .h
                .sent
                .iter()
                .filter(|s| s.body == "FE" && s.at_ms > sim.started.unwrap())
                .map(|s| s.at_ms)
                .collect();
            assert!(wakes.len() >= 2, "{wakes:?}");
            assert!(wakes.windows(2).all(|w| w[1] - w[0] >= 30_000), "{wakes:?}");
        }
    }
}

/// INV13, with the default refresh delay.
#[test]
fn scenario_low_load_with_periodic_reports() {
    let mut plant = Plant::new(300);
    plant.report = Report::Every(30_000);
    assert_eq!(plant.refresh_delay_s, Settings::DISABLED.refresh_delay_s);
    let (mut sim, _) = Sim::new(plant, 0).run(1_000);
    sim.h.command(evse_core::charger::Command::Pause).unwrap();
    for _ in 0..1_800_000 / STEP_MS {
        let s = sim.step();
        assert!(!s.fallback, "{s:?}");
    }
}

// ---- the figures of the design, without a pass bound -----------------------------------------

/// xorshift64*: the same runs at every call.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) % n
    }

    fn range(&mut self, from: i64, to: i64) -> i64 {
        from + self.below((to - from) as u64) as i64
    }

    /// The vehicle and the filter of D4.3: reaction 0.2 to 3 s, 0.5 A/s to instant.
    fn plant(&mut self, report: Report, delay_ms: u64) -> Plant {
        let house = LIMIT_W - self.range(12_000, 38_000) * 230 / 1_000;
        Plant {
            report,
            meter_delay_ms: delay_ms,
            rise_filter_s: if self.below(2) == 0 { 0 } else { 60 },
            react_ms: 200 + 100 * self.below(29),
            ramp: [500, 1_000, 3_000, 10_000, 1_000_000][self.below(5) as usize],
            start_delay_ms: 100 * self.below(80),
            waits_in_b: true,
            ..Plant::new(house)
        }
    }

    fn house_w(&mut self) -> i64 {
        LIMIT_W - (self.range(7_000, 32_000) * 230 + 999) / 1_000
    }
}

const CHANGE_MS: u64 = 120_000;

/// `runs` plants with `changes` house changes within a minute, from [`CHANGE_MS`].
fn figures(name: &str, runs: usize, changes: usize, mut make: impl FnMut(&mut Rng) -> Plant) {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut took, mut stops, mut endless, mut worst_w) = (Vec::new(), 0, 0, 0);
    for _ in 0..runs {
        let mut plant = make(&mut rng);
        let mut last = CHANGE_MS;
        for i in 0..changes {
            if i > 0 {
                last += 1_000 * (2 + rng.below(18));
            }
            let mut house = rng.house_w();
            if changes == 1 {
                // Not a change too small to be reported before the next 30 s.
                house = house.max(plant.house[0].1 + 500);
            }
            plant.house.push((last, house));
        }
        let end = last + 240_000;
        let phase = 100 * rng.below(300);
        let (sim, samples) = Sim::new(plant, phase).run(end);
        let before = sim
            .h
            .sent
            .iter()
            .filter(|s| s.body == "FS" && s.at_ms > sim.started.unwrap());
        stops += before.count();
        let ms = if changes == 0 {
            back_under_ms(&samples, 0)
        } else {
            back_under_ms(&samples, last)
        };
        if ms > 230_000 {
            endless += 1;
        }
        // The runs without any overload say nothing about the time.
        if ms > 0 {
            took.push(ms);
        }
        worst_w = worst_w.max(
            samples
                .iter()
                .rev()
                .take(1_000)
                .map(|s| s.grid_w - LIMIT_W)
                .max()
                .unwrap(),
        );
    }
    took.sort_unstable();
    let overloads = took.len();
    if overloads == 0 {
        println!(
            "{name:<52} pauses {:>5.2}/run | never over",
            stops as f64 / runs as f64
        );
        return;
    }
    let s = |ms: u64| ms as f64 / 1_000.0;
    println!(
        "{name:<52} pauses {:>5.2}/run | mean {:>6.1} | 95% {:>6.1} | worst {:>6.1} s | endless {:>3}% | last 100 s: {:>5} W",
        stops as f64 / runs as f64,
        s(took.iter().sum::<u64>() / overloads as u64),
        s(took[overloads * 95 / 100]),
        s(took[overloads - 1]),
        endless * 100 / runs,
        worst_w.max(0),
    );
}

#[test]
#[ignore = "prints the figures of design D4.3 and D4.6"]
fn the_figures_of_the_design() {
    const RUNS: usize = 300;
    println!("\n-- D4.3: meters (time from the last change until the grid stays under the limit)");
    for (name, report, delay_ms) in [
        ("on change, else 30 s; 2 s late", Report::OnChange, 2_000),
        ("same, 10 s late", Report::OnChange, 10_000),
        ("every 1 s, 2 s late", Report::Every(1_000), 2_000),
        ("every 10 s, 2 s late", Report::Every(10_000), 2_000),
        ("every 15 s, 2 s late", Report::Every(15_000), 2_000),
    ] {
        for (what, changes) in [("constant", 0), ("one change", 1), ("four changes", 4)] {
            figures(&format!("{name}: {what}"), RUNS, changes, |r| {
                r.plant(report, delay_ms)
            });
        }
    }
    println!("\n-- D4.3: disturbances (on-change meter, 2 s late)");
    let base = |r: &mut Rng| r.plant(Report::OnChange, 2_000);
    type Disturb = fn(&mut Rng, &mut Plant);
    let cases: [(&str, Disturb); 10] = [
        ("$GG 10 % high", |_, p| p.gg_permille = 1_100),
        ("$GG 10 % high, vehicle under its command", |r, p| {
            p.gg_permille = 1_100;
            p.house[0].1 = LIMIT_W - 8_000;
            p.vehicle_max_ma = r.range(8_000, 28_000);
        }),
        ("$GG 0.6 A high", |_, p| p.gg_offset_ma = 600),
        ("$GG 10 % low", |_, p| p.gg_permille = 900),
        ("vehicle 0.6 A above its pilot", |_, p| {
            p.above_pilot_ma = 600
        }),
        ("vehicle at 10 A at most", |_, p| p.vehicle_max_ma = 10_000),
        ("$GG lost for 3 to 9 s", |r, p| {
            let at = CHANGE_MS - 10_000 + 1_000 * r.below(20);
            p.gg_lost = vec![(at, at + 3_000 + 100 * r.below(60))];
        }),
        ("controller reboot, 12 s without $GG", |r, p| {
            p.reboot_at = Some(60_000 + 1_000 * r.below(50));
        }),
        ("no $GG at all", |_, p| p.gg_lost = vec![(0, u64::MAX)]),
        ("10 A under its command, $GG silent", |_, p| {
            p.house[0].1 = LIMIT_W - 8_000;
            p.vehicle_max_ma = 10_000;
            p.gg_lost = vec![(60_000, u64::MAX)];
        }),
    ];
    for (name, disturb) in cases {
        for (what, changes) in [("constant", 0), ("one change", 1)] {
            figures(&format!("{name}: {what}"), RUNS, changes, |r| {
                let mut p = base(r);
                disturb(r, &mut p);
                p
            });
        }
    }
    println!("\n-- D4.3: the owner's kind of meter, 0.3 to 2 s late, filter 60 s");
    for (what, changes) in [("one appliance", 1), ("four changes", 4)] {
        figures(&format!("power limit, {what}"), 4_000, changes, |r| {
            let delay_ms = 300 + 100 * r.below(18);
            Plant {
                rise_filter_s: 60,
                ..r.plant(Report::OnChange, delay_ms)
            }
        });
        figures(
            &format!("current limit, values 30 s old, {what}"),
            1_000,
            changes,
            |r| Plant {
                rise_filter_s: 60,
                by_current: true,
                ..r.plant(Report::OnChange, 30_000)
            },
        );
    }
    println!("\n-- D4.6: a voltage too low on 230 V, house 5,000 W, 10 minutes, no filter");
    for used_mv in [230_000, 207_000, 120_000, 80_000] {
        let mut plant = Plant::new(5_000);
        plant.used_mv = Some(used_mv);
        plant.rise_filter_s = 0;
        let (sim, samples) = Sim::new(plant, 0).run(600_000);
        let stops = sim
            .h
            .sent
            .iter()
            .filter(|s| s.body == "FS" && s.at_ms > sim.started.unwrap());
        let over = samples.iter().filter(|s| s.grid_w > LIMIT_W + 1);
        println!(
            "{used_mv} mV: {} pauses, over for {:.1} s in all, by {} W at most",
            stops.count(),
            over.clone().count() as f64 / 10.0,
            over.map(|s| s.grid_w - LIMIT_W).max().unwrap_or(0),
        );
    }
}
