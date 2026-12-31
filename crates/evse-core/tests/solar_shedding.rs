//! Load shedding beside solar charging, on the real shedder (change `m2-solar-divert`, task 3.4,
//! design D9): the same cap for the same inputs, and overloads no worse than in mode Normal.
#[allow(unused_imports)]
mod solar_support;

use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::shedder::{self, Shedder};
use evse_core::shedding::{Fallback, Settings as Shedding};
use evse_core::solar::{Battery, Charge, Reference, Settings, Solar, Turn};
use proptest::prelude::*;
use rapi::link::Observed;
use solar_support::{grid, STEP_MS};

const SHEDDING_TOPICS: u16 = !(1 << Quantity::BatteryPower.index()
    | 1 << Quantity::SolarPower.index()
    | Quantity::VEHICLE_BITS);

#[derive(Clone, Copy, Debug)]
enum Feed {
    Value(Quantity, i32),
    Retained(Quantity, i32),
    Bad(Quantity),
    Meter(Option<i32>),
    Asked(u32),
    Shedding(Shedding),
    Solar(Settings),
    Topics,
}

fn feed() -> impl Strategy<Value = Feed> {
    let quantity = || (0..Quantity::COUNT).prop_map(|i| Quantity::ALL[i]);
    let shedding = (
        any::<bool>(),
        0u32..12_000,
        0u32..40_000,
        30u16..120,
        any::<bool>(),
        0u16..90,
    );
    let solar = (0u8..3, any::<bool>(), 0u32..2_000, 0u16..600);
    prop_oneof![
        8 => (quantity(), -9_000_000i32..12_000_000).prop_map(|(q, v)| Feed::Value(q, v)),
        1 => (quantity(), 0i32..9_000_000).prop_map(|(q, v)| Feed::Retained(q, v)),
        1 => quantity().prop_map(Feed::Bad),
        2 => proptest::option::of(0i32..32_000).prop_map(Feed::Meter),
        2 => prop_oneof![Just(0u32), 6_000u32..32_000].prop_map(Feed::Asked),
        1 => shedding.prop_map(|(enabled, power_limit_w, current_limit_ma, delay, stop, filter)| {
            Feed::Shedding(Shedding {
                enabled,
                power_limit_w,
                current_limit_ma,
                refresh_delay_s: delay,
                fallback: if stop { Fallback::Stop } else { Fallback::Min },
                rise_filter_s: filter,
            })
        }),
        1 => solar.prop_map(|(battery, by_solar, accepted_w, hold_s)| {
            Feed::Solar(Settings {
                enabled: true,
                reference: if by_solar { Reference::SolarPower } else { Reference::Grid },
                accepted_w,
                hold_s,
                battery: [Battery::None, Battery::BatteryFirst, Battery::CarFirst][usize::from(battery)],
            })
        }),
        1 => Just(Feed::Topics),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    /// INV8, turn by turn; and the values of the car change nothing (`m3-vehicle-data` I8).
    #[test]
    fn property_the_shedding_cap_ignores_solar_charging(
        phases in prop_oneof![Just(1u8), Just(3u8)],
        feeds in proptest::collection::vec((feed(), 0u64..20), 1..80),
    ) {
        let (mut alone, mut beside) = (Shedder::new(), Shedder::new());
        let mut solar = Solar::new();
        let mut settings = grid();
        let mut shedding = Shedding { enabled: true, power_limit_w: 6_000, rise_filter_s: 0, ..Shedding::DISABLED };
        let mut cells = [None; Quantity::COUNT];
        let (mut heard, mut meter, mut asked_ma, mut now, mut rev) = (None, Some(0), 0, 0u64, 1);
        for (feed, turns) in feeds {
            match feed {
                Feed::Value(q, v) => cells[q.index()] = Some(RawReading::live(Ok(v), now)),
                Feed::Retained(q, v) => cells[q.index()] = Some(RawReading::retained(Ok(v), now)),
                Feed::Bad(q) => cells[q.index()] = Some(RawReading::live(Err(PayloadError::NotANumber), now)),
                Feed::Meter(ma) => meter = ma,
                Feed::Asked(ma) => asked_ma = ma,
                Feed::Shedding(s) => shedding = s,
                Feed::Solar(s) => settings = s,
                Feed::Topics => rev += 1,
            }
            let without = {
                let mut cells = cells;
                for q in Quantity::ALL {
                    if SHEDDING_TOPICS & (1 << q.index()) == 0 {
                        cells[q.index()] = None;
                    }
                }
                cells
            };
            for _ in 0..=turns {
                if now.is_multiple_of(1_000) {
                    heard = meter.map(|value| Observed { value, observed_at_ms: now }).or(heard);
                }
                let turn = shedder::Turn { now_ms: now, meter: heard, commanded_ma: asked_ma, voltage_mv: 230_000, phases };
                alone.set_settings(shedding);
                alone.observe(rev, SHEDDING_TOPICS, &without, 15);
                alone.evaluate(&turn);
                beside.set_settings(shedding);
                beside.observe(rev, u16::MAX, &cells, 15);
                beside.evaluate(&turn);
                solar.set_settings(settings);
                let (inputs, ev) = beside.measured();
                let charge = if asked_ma > 0 { Charge::Running } else { Charge::None };
                solar.evaluate(&Turn { now_ms: now, selected: true, handed_over: false, asked_ma, charge, voltage_mv: 230_000, phases }, inputs, ev);
                prop_assert_eq!(alone.cap(), beside.cap(), "at {}", now);
                prop_assert_eq!(alone.status(), beside.status(), "at {}", now);
                now += STEP_MS;
            }
        }
    }
}

// ---- the closed loop ---------------------------------------------------------------------------

const LIMIT_W: u32 = 9_000;
const VOLTAGE: u32 = 230;
const RUN_MS: u64 = 4 * 3_600_000;
const DWELL_MS: u64 = 30_000;
const RUNS: u64 = 60;

/// A small fixed-seed generator (xorshift).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % n
    }
}

/// A value that changes every 5 to 300 s.
struct Steps {
    rng: Rng,
    until: u64,
    value: u32,
}

impl Steps {
    fn new(seed: u64) -> Steps {
        Steps {
            rng: Rng::new(seed),
            until: 0,
            value: 0,
        }
    }

    fn at(&mut self, now: u64, max: u64) -> u32 {
        if now >= self.until {
            self.until = now + 5_000 + self.rng.below(295_000);
            self.value = self.rng.below(max + 1) as u32;
        }
        self.value
    }
}

/// What a run did above the limit.
#[derive(Clone, Copy, Debug, Default)]
struct Overload {
    /// The worst energy of one single time over the limit.
    worst_mwh: u64,
    /// The last time over it.
    last_ms: u64,
}

/// The real shedder with a house, a car and a meter. `house_w` and `cap_ma` by the time: the house
/// without the car, and the cap beside the one of load shedding.
fn overload(
    run_ms: u64,
    (period_ms, delay_ms): (u64, u64),
    mut house_w: impl FnMut(u64) -> u32,
    mut cap_ma: impl FnMut(u64) -> u32,
) -> Overload {
    let mut shed = Shedder::new();
    let mut cells = [None; Quantity::COUNT];
    let mut on_the_way: Vec<(u64, u32)> = Vec::new();
    let mut heard = None;
    let (mut asked_ma, mut car_ma) = (0u32, 0u32);
    let mut open_since = 0u64;
    let (mut over_wms, mut worst_wms, mut last_ms) = (0u64, 0u64, 0u64);
    for now in (0..run_ms).step_by(STEP_MS as usize) {
        // The car follows its pilot at 8 A per second.
        car_ma = if asked_ma >= car_ma {
            (car_ma + 2_000).min(asked_ma)
        } else {
            car_ma.saturating_sub(4_000).max(asked_ma)
        };
        let total_w = house_w(now) + car_ma * VOLTAGE / 1_000;
        if total_w > LIMIT_W {
            over_wms += u64::from(total_w - LIMIT_W) * STEP_MS;
            worst_wms = worst_wms.max(over_wms);
            last_ms = now;
        } else {
            over_wms = 0;
        }

        if now.is_multiple_of(period_ms) {
            on_the_way.push((now + delay_ms, total_w));
        }
        while on_the_way.first().is_some_and(|r| r.0 <= now) {
            let (at, w) = on_the_way.remove(0);
            cells[Quantity::GridPower.index()] = Some(RawReading::live(Ok(w as i32 * 1_000), at));
        }
        if now.is_multiple_of(1_000) {
            heard = Some(Observed {
                value: car_ma as i32,
                observed_at_ms: now,
            });
        }
        shed.set_settings(Shedding {
            enabled: true,
            power_limit_w: LIMIT_W,
            rise_filter_s: 0,
            refresh_delay_s: 90,
            ..Shedding::DISABLED
        });
        shed.observe(1, u16::MAX, &cells, 15);
        shed.evaluate(&shedder::Turn {
            now_ms: now,
            meter: heard,
            commanded_ma: asked_ma,
            voltage_mv: VOLTAGE * 1_000,
            phases: 1,
        });

        let shedding_ma = shed.cap().value_ma().unwrap_or(0);
        let allowed_ma = shedding_ma.min(cap_ma(now)).min(32_000) / 1_000 * 1_000;
        if allowed_ma < 6_000 {
            asked_ma = 0;
            open_since = now + STEP_MS;
        } else if asked_ma > 0 || now >= open_since + DWELL_MS {
            asked_ma = allowed_ma;
        }
    }
    Overload {
        worst_mwh: worst_wms / 3_600,
        last_ms,
    }
}

/// [`Overload::worst_mwh`] with random loads.
fn worst_overload_mwh(seed: u64, meter: (u64, u64), solar: bool) -> u64 {
    let mut house = Steps::new(seed);
    let mut sun = Steps::new(seed ^ 0xABCD_EF01);
    let cap_ma = |now| {
        if solar {
            sun.at(now, 32) * 1_000
        } else {
            32_000
        }
    };
    overload(RUN_MS, meter, |now| house.at(now, 8_000), cap_ma).worst_mwh
}

/// The same loads in both modes, compared run by run. A few runs are worse: the solar cap fell in
/// the 7 s before the reading, whose highest current is then the one of before the fall, so the
/// shedding cap falls less at first (design D9). A fall of the shedding cap itself does the same in
/// mode Normal, so the worst of these runs is about the same in both modes. That is a sample: the
/// bound is in [`scenario_load_just_after_a_solar_fall`].
#[test]
fn scenario_overload_no_worse_than_in_mode_normal() {
    for (period_ms, delay_ms) in [(1_000, 0), (10_000, 2_000), (30_000, 4_000)] {
        let runs: Vec<_> = (1..=RUNS)
            .map(|seed| {
                let worst = |solar| worst_overload_mwh(seed, (period_ms, delay_ms), solar);
                (seed, worst(false), worst(true))
            })
            .collect();
        let normal = runs.iter().map(|r| r.1).max().unwrap();
        let more = |solar: u64, normal: u64| solar * 100 > normal * 105;
        let worse: Vec<_> = runs.iter().filter(|r| more(r.2, r.1)).collect();
        eprintln!(
            "meter {period_ms} ms, delay {delay_ms} ms: {normal} mWh at worst in mode Normal, \
             worse in mode Solar (seed, normal, solar): {worse:?}"
        );
        assert!(normal > 1_000, "the loads never overload");
        assert!(worse.len() as u64 * 20 <= RUNS, "{worse:?}");
        assert!(worse.iter().all(|r| !more(r.2, normal)), "{worse:?}");
    }
}

/// The alignment that random loads can miss: another cap takes the car from 32 to 16 A, and the house
/// takes 8 kW more, at every phase of the two against the readings. The overload lasts longer than
/// without the fall, but the first reading received once the current of before the fall is out of
/// the window corrects it.
#[test]
fn scenario_load_just_after_a_solar_fall() {
    /// The 7 s of the window, the second that it begins in, and 2 s for the car to slow down.
    const FORGOTTEN_MS: u64 = 10_000;
    /// The car stops from 32 A in 4 s.
    const STOP_MS: u64 = 4_000 + STEP_MS;
    const PHASE_MS: usize = 500;
    for (period_ms, delay_ms) in [
        (1_000, 0),
        (10_000, 2_000),
        (30_000, 4_000),
        (60_000, 4_000),
    ] {
        let base_ms = 600_000;
        let mut longer = 0;
        for load_ms in (base_ms..base_ms + period_ms).step_by(PHASE_MS) {
            let run = |fall_ms: u64| {
                let house_w = |now| if now < load_ms { 1_000 } else { 9_000 };
                let cap_ma = |now| if now < fall_ms { 32_000 } else { 16_000 };
                overload(load_ms + 200_000, (period_ms, delay_ms), house_w, cap_ma).last_ms
            };
            let normal = run(u64::MAX);
            assert!(normal > load_ms, "the load never overloads");
            for before_ms in [500, 2_000, 4_000, 6_000, 8_000] {
                let fall_ms = load_ms - before_ms;
                let last = run(fall_ms);
                let measured = load_ms.next_multiple_of(period_ms);
                let mut received = measured + delay_ms;
                while received < fall_ms + FORGOTTEN_MS {
                    received += period_ms;
                }
                assert!(
                    last <= received + STOP_MS,
                    "meter {period_ms} ms, load at {load_ms}, fall at {fall_ms}: over until {last}"
                );
                longer = longer.max(last.saturating_sub(normal));
            }
        }
        eprintln!("meter {period_ms} ms: at most {longer} ms longer than without the fall");
        assert!(longer > 0, "no load meets the fall");
        assert!(longer <= period_ms + FORGOTTEN_MS);
    }
}
