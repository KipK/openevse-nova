//! The overrun signal in a house (change `m5-overrun-signal`, tasks 2.6 and 2.7): the plant of
//! `charger_shedding_plant.rs` with a source that says "limit exceeded".
//!
//! The figures of design D3 and of its risks are printed by the ignored tests:
//! `cargo test -p evse-core --test charger_overrun_plant -- --ignored --nocapture`.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;
mod shedding_plant;

use evse_core::shedding::Fallback;
use shedding_plant::*;

/// The house changes then, up to 30 s later: that is the phase of the meter.
const CHANGE_MS: u64 = 120_000;
const HOUR_MS: u64 = 3_600_000;

/// Without the car 500 W, then `house_w` from [`CHANGE_MS`] + `phase_ms` on. The car goes from 32 A to
/// 6 A in `settles_ms`.
fn house(house_w: i64, phase_ms: u64, settles_ms: u64) -> Plant {
    const REACT_MS: u64 = 1_000;
    Plant {
        house: vec![(0, 500), (CHANGE_MS + phase_ms, house_w)],
        react_ms: REACT_MS,
        ramp: 26_000_000 / (settles_ms - REACT_MS) as i64,
        ..Plant::new(0)
    }
}

/// The lags of the meter and of the signal, and how often the meter speaks.
#[derive(Clone, Copy, Debug)]
struct Late {
    meter_ms: u64,
    signal_ms: u64,
    every_ms: u64,
    delay_s: u8,
}

impl Late {
    fn plant(self, trip: Trip, house: Plant) -> Plant {
        Plant {
            report: Report::Every(self.every_ms),
            meter_delay_ms: self.meter_ms,
            signal_delay_ms: self.signal_ms,
            overrun_delay_s: self.delay_s,
            trip,
            ..house
        }
    }

    /// Every pair of lags of 4, 8 and 12 s, every 3 s and every 30 s.
    fn all(delay_s: u8) -> impl Iterator<Item = Late> {
        let lags = [4_000, 8_000, 12_000];
        let each = lags.into_iter().flat_map(move |m| lags.map(|s| (m, s)));
        each.flat_map(move |(meter_ms, signal_ms)| {
            [3_000, 30_000].map(|every_ms| Late {
                meter_ms,
                signal_ms,
                every_ms,
                delay_s,
            })
        })
    }

    /// The phases of the meter, in steps of 1 s.
    fn phases(self) -> impl Iterator<Item = u64> {
        (0..self.every_ms).step_by(1_000)
    }
}

/// The first sample, from `at` on, that `is` so.
fn first(samples: &[Sample], at: u64, is: impl Fn(&Sample) -> bool) -> Option<Sample> {
    samples.iter().find(|s| s.at >= at && is(s)).copied()
}

/// (measured, received) of each reading, since the charge start.
fn readings(sim: &Sim) -> impl Iterator<Item = (u64, u64)> + '_ {
    let start = sim.started.unwrap();
    let after = sim.reports.iter().filter(move |(at, _)| *at >= start);
    after.map(move |(at, received)| (at - start, received - start))
}

fn closings(samples: &[Sample]) -> usize {
    let closes = |w: &&[Sample]| !w[0].closed && w[1].closed;
    samples.windows(2).filter(closes).count()
}

// ---- 2.6 -----------------------------------------------------------------------------------

/// S10: a car that slows within 3 s and a lag of 4 s, every phase of a meter that sends every 30 s.
const SLOW: Late = Late {
    meter_ms: 4_000,
    signal_ms: 0,
    every_ms: 30_000,
    delay_s: 15,
};

#[test]
fn scenario_slow_meter_at_any_phase() {
    for phase in SLOW.phases() {
        let from = CHANGE_MS + phase;
        let trip = Trip::During(from, u64::MAX);
        let plant = SLOW.plant(trip, house(3_000, phase, 3_000));
        let (_, samples) = Sim::new(plant, 0).run(from + 120_000);
        assert!(samples.iter().all(|s| s.closed && !s.paused));
        let last = samples.last().unwrap();
        assert_eq!((last.cap_ma, last.ev_ma), (Some(6_000), 6_000), "{phase}");
    }
}

#[test]
fn scenario_slow_meter_at_any_phase_overrun_that_goes_on() {
    let mut seen = Vec::new();
    for phase in SLOW.phases() {
        let from = CHANGE_MS + phase;
        let trip = Trip::During(from, u64::MAX);
        let plant = SLOW.plant(trip, house(9_500, phase, 3_000));
        let (sim, samples) = Sim::new(plant, 0).run(from + 120_000);
        let (measured, received) = readings(&sim).find(|(at, _)| *at >= from).unwrap();
        let after_s = (measured - from).div_ceil(1_000);
        if [1, 8, 16, 24, 29].contains(&after_s) {
            seen.push(after_s);
            let paused = first(&samples, 0, |s| s.paused).unwrap();
            // A sample is the end of its step.
            assert_eq!(paused.at, received + STEP_MS, "{after_s} s");
            assert!(samples.iter().all(|s| s.at < paused.at || s.paused));
        }
    }
    seen.sort_unstable();
    assert_eq!(seen, [1, 8, 16, 24, 29]);
}

/// The houses 6 A does not help, all lags, both delays. A reading measured while the car slows
/// down may show too much room, never one received after the second delay.
#[test]
fn an_overrun_that_goes_on_pauses_the_charge_then_it_resumes() {
    for late in [10, 15].into_iter().flat_map(Late::all) {
        for (phase, house_w, settles_ms) in late
            .phases()
            .flat_map(|p| [(p, 8_500, 7_000), (p, 9_500, 5_000)])
        {
            let what = format!("{late:?} {phase} {house_w}");
            let from = CHANGE_MS + phase;
            let to = from + 80_000 + phase * 7 % 60_000;
            let mut plant = late.plant(Trip::During(from, to), house(house_w, phase, settles_ms));
            plant.house.push((to, 1_000));
            let (sim, samples) = Sim::new(plant, 0).run(to + 240_000);

            let second = from + late.signal_ms + 2_000 * u64::from(late.delay_s);
            let due = readings(&sim).find(|(_, at)| *at >= second).unwrap().1;
            let paused = first(&samples, 0, |s| s.paused).unwrap().at;
            assert!((from..=due + STEP_MS).contains(&paused), "{what}");
            let held = samples
                .iter()
                .filter(|s| s.at >= paused && s.at <= to + late.signal_ms);
            assert!(held.clone().all(|s| s.paused), "{what}");

            // A reading, two for a rise, the filter time, the resume dwell, the start.
            let back = first(&samples, to, |s| s.closed && s.ev_ma >= 6_000);
            assert!(back.is_some(), "{what}");
            assert!(samples.last().unwrap().ev_ma > 6_000, "{what}");
            assert_eq!(closings(&samples), 1, "{what}");
        }
    }
}

/// The meter dies at any second from its refresh delay before the overrun to a minute after it.
#[test]
fn with_a_dead_meter_the_pause_comes_when_the_reading_is_stale() {
    for (dies, delay_s) in (0..150).flat_map(|s| [(s * 1_000, 10), (s * 1_000, 15)]) {
        let phase = dies / 1_000 * 7 % 30 * 1_000;
        let from = CHANGE_MS + phase;
        let late = Late { delay_s, ..SLOW };
        let trip = Trip::During(from, from + 200_000);
        let mut plant = late.plant(trip, house(3_000, phase, 3_000));
        plant.fallback = Fallback::Min;
        plant.meter_dies_at = Some(from + dies - 90_000);
        let stale_ms = u64::from(plant.refresh_delay_s) * 1_000;
        let (sim, samples) = Sim::new(plant, 0).run(from + 400_000);

        let delay_ms = u64::from(delay_s) * 1_000;
        // The first reading over the limit, if it comes before step 1, starts the delay again.
        let over = readings(&sim).find(|(measured, _)| *measured >= from);
        let start = over.map_or(from, |(_, at)| if at < from + delay_ms { at } else { from });
        let stale = readings(&sim).last().unwrap().1 + stale_ms;
        let paused = first(&samples, 0, |s| s.paused).unwrap().at;
        let due = stale.max(start + 2 * delay_ms);
        // Stale is one step after the last live one.
        assert!(
            (due..=due + 2 * STEP_MS).contains(&paused),
            "{dies}: {due}, {paused}"
        );
        // Without readings too it goes on, at 6 A, a filter time after the signal.
        let off = from + 200_000;
        assert!(samples
            .iter()
            .all(|s| !(paused..off + 60_000).contains(&s.at) || s.paused));
        let last = samples.last().unwrap();
        assert_eq!((last.cap_ma, last.ev_ma), (Some(6_000), 6_000), "{dies}");
    }
}

/// Loads that leave room for 6 A: 26 A, 17.4 A and 8.7 A.
const ROOM_W: [i64; 3] = [3_000, 5_000, 7_000];

/// Of the phases, how many see the charge paused although 6 A would have been right.
fn paused_phases(late: Late, trip: Trip, house_w: i64, settles_ms: u64) -> usize {
    let paused = |phase: &u64| {
        let from = CHANGE_MS + phase;
        let plant = late.plant(trip, house(house_w, *phase, settles_ms));
        let (_, samples) = Sim::new(plant, 0).run(from + 100_000);
        let second_ms = late.signal_ms + 2_000 * u64::from(late.delay_s);
        for s in &samples {
            // Never more than 6 A once both delays have passed and the car has followed.
            let slowed = from + second_ms + settles_ms + 1_000;
            let on_time = s.at < slowed || !s.signal || s.ev_ma <= 6_000;
            assert!(on_time, "{s:?} {late:?} {phase}");
        }
        samples.iter().any(|s| s.paused)
    };
    late.phases().filter(paused).count()
}

/// The lowest and the highest share of paused phases for each lag of the meter, over the lags of
/// the signal, the loads and a car that slows in 5 to 7 s.
fn shares(delay_s: u8, every_ms: u64, trip: Trip) -> [(usize, usize); 3] {
    [4_000, 8_000, 12_000].map(|meter_ms| {
        let lates = Late::all(delay_s).filter(|l| (l.meter_ms, l.every_ms) == (meter_ms, every_ms));
        let counts: Vec<usize> = lates
            .flat_map(|late| {
                let cases = ROOM_W.into_iter().flat_map(|w| [(w, 5_000), (w, 7_000)]);
                cases.map(move |(w, settles_ms)| paused_phases(late, trip, w, settles_ms))
            })
            .collect();
        (*counts.iter().min().unwrap(), *counts.iter().max().unwrap())
    })
}

const OVER: Trip = Trip::Above(LIMIT_W, 0);

#[test]
#[ignore = "prints the figures of design D3"]
fn figures_of_the_late_readings() {
    for delay_s in [10, 15] {
        for trip in [Trip::Never, OVER] {
            for every_ms in [3_000, 30_000] {
                let phases = every_ms / 1_000;
                let shares = shares(delay_s, every_ms, trip);
                println!("{delay_s} s, {trip:?}: of {phases} phases, at 4, 8, 12 s: {shares:?}");
            }
        }
        for late in Late::all(delay_s) {
            let of = |trip| {
                ROOM_W.map(|w| [5_000, 7_000].map(|settles| paused_phases(late, trip, w, settles)))
            };
            println!("{late:?}: {:?}, without {:?}", of(OVER), of(Trip::Never));
        }
    }
}

/// The figures of design D3, the known cost.
#[test]
fn late_readings_pause_no_more_phases_than_the_design_says() {
    let shares = shares(15, 30_000, OVER);
    assert_eq!(shares, [(0, 2), (3, 6), (7, 10)]);
}

// ---- 2.7 -----------------------------------------------------------------------------------

/// One hour of charge: the closings of the relay, and the samples.
fn hour(plant: Plant) -> (usize, Vec<Sample>) {
    let (_, samples) = Sim::new(plant, 0).run(HOUR_MS);
    (closings(&samples), samples)
}

/// The source trips at 6000 W, the limit in Nova is 12,000 W: `falls` drops to 6 A in the hour.
fn trips_below_the_limit(house_w: i64) -> (usize, usize) {
    let plant = Plant {
        limit_w: 12_000,
        trip: Trip::Above(6_000, 7_000),
        report: Report::Every(5_000),
        ..Plant::new(house_w)
    };
    let (closings, samples) = hour(plant);
    assert!(samples.iter().all(|s| s.closed && !s.paused));
    let cap = |s: &Sample| s.cap_ma.unwrap_or(u32::MAX);
    let falls = samples
        .windows(2)
        .filter(|w| cap(&w[0]) > 6_000 && cap(&w[1]) == 6_000);
    (closings, falls.count())
}

/// No reading, and the fallback `min`.
fn blind_hour(trip: Trip, rise_filter_s: u16, delay_s: u8) -> usize {
    let plant = Plant {
        fallback: Fallback::Min,
        meter_dies_at: Some(0),
        trip,
        rise_filter_s,
        overrun_delay_s: delay_s,
        ..Plant::new(5_500)
    };
    hour(plant).0
}

#[test]
fn a_signal_below_the_limit_opens_no_relay() {
    let ended = trips_below_the_limit(2_000);
    let stays = trips_below_the_limit(5_500);
    println!("(closings, falls) in an hour: 2000 W {ended:?}, 5500 W {stays:?}");
    assert_eq!((ended.0, stays.0), (0, 0));
}

#[test]
fn a_signal_that_returns_at_each_resume_closes_the_relay_29_times_an_hour_at_most() {
    // 6 A trips the source each time.
    let trip = Trip::Above(6_000, 7_000);
    let usual = blind_hour(trip, 60, 15);
    let fastest = blind_hour(trip, 0, 10);
    println!("closings in an hour: {usual}, {fastest} with a filter of 0 and a delay of 10 s");
    assert!((20..=29).contains(&usual), "{usual}");
}

/// The house trips the source by itself, whatever the car does: the bound above is not for this.
#[test]
fn a_house_that_trips_the_source_by_itself_closes_the_relay_more_often() {
    let usual = blind_hour(Trip::Cycle(30_000, 65_000), 60, 15);
    let fastest = blind_hour(Trip::Cycle(20_000, 20_000), 0, 10);
    println!("closings in an hour: {usual}, {fastest} with a filter of 0 and a delay of 10 s");
    // The figures of the risks in the design.
    assert_eq!((usual, fastest), (36, 87));
}
