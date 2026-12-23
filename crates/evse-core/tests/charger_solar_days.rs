//! Invented days in mode Solar on the whole charger (change `m2-solar-divert`, task 7.1).
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::day::{
    broken_clouds, clear_sky, home, loads, random, Day, Figures, Home, Report, Storage, Topic,
    HOUR_MS,
};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Battery, Settings};

const PEAK_W: i64 = 6_000;
const SUNRISE_MS: u64 = 6 * HOUR_MS;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sky {
    Clear,
    Broken(u64),
    /// A quarter of the sun, and clouds.
    Dark,
}

fn weather(sky: Sky, peak_w: i64) -> impl Fn(u64) -> (i64, i64) {
    move |now| {
        let at = now + SUNRISE_MS;
        let sun_w = clear_sky(at, peak_w);
        let sun_w = match sky {
            Sky::Clear => sun_w,
            Sky::Broken(seed) => sun_w * broken_clouds(at, seed) / 1_000,
            Sky::Dark => sun_w * broken_clouds(at, 9) / 4_000,
        };
        (sun_w, loads(at))
    }
}

/// From 6:00 to 21:00.
fn day(home: Home, sky: Sky, peak_w: i64) -> Day {
    let mut day = Day::new(home);
    day.run(15 * HOUR_MS, weather(sky, peak_w));
    day
}

fn with(battery: Battery, stored_wh: i64) -> Home {
    let home = home();
    Home {
        settings: Settings {
            battery,
            ..home.settings
        },
        storage: Some(Storage::new(stored_wh)),
        battery: Some(Topic::every(10_000)),
        ..home
    }
}

fn late(topic: Topic) -> Topic {
    Topic {
        late_ms: 4_000,
        ..topic
    }
}

/// (name, home, the panels at their best, W).
fn homes_of_the_table() -> Vec<(String, Home, i64)> {
    let mut homes = Vec::new();
    let mut add = |name: String, home: Home, peak_w| homes.push((name, home, peak_w));
    for s in [1, 5, 10, 30, 60] {
        let grid = late(Topic::every(s * 1_000));
        add(format!("meter {s} s"), Home { grid, ..home() }, PEAK_W);
    }
    let slow = Home {
        ramp_ma_per_s: 200,
        ..home()
    };
    add("car 0.2 A/s".into(), slow, PEAK_W);
    for w in [10, 50] {
        let home = Home {
            grid: on_change(w),
            ..home()
        };
        add(format!("meter on change of {w} W"), home, PEAK_W);
    }
    for car_phases in [1, 3] {
        let home = Home {
            charger_phases: 3,
            car_phases,
            ..home()
        };
        let name = format!("three phases, car on {car_phases}");
        add(name, home, 2 * PEAK_W);
    }
    for (var, taken_off_va) in [(200, 0), (300, 0), (300, 300)] {
        let home = Home {
            var,
            taken_off_va,
            ..home()
        };
        add(format!("{var} var, {taken_off_va} VA off"), home, PEAK_W);
    }
    for battery in [Battery::CarFirst, Battery::BatteryFirst] {
        let one = || with(battery, 2_000);
        add(format!("{battery:?}"), one(), 9_000);
        let topic = late(Topic {
            offset_ms: 37_000,
            ..Topic::every(60_000)
        });
        let slow = Home {
            battery: Some(topic),
            ..one()
        };
        add(format!("{battery:?}, battery every 60 s"), slow, 9_000);
    }
    let alone = Home {
        battery: None,
        var: 200,
        ..with(Battery::BatteryFirst, 2_000)
    };
    add(
        "BatteryFirst without its power, 200 var".into(),
        alone,
        9_000,
    );
    homes
}

fn on_change(step_w: i64) -> Topic {
    Topic {
        report: Report::OnChange(step_w, 1_000),
        ..Topic::every(0)
    }
}

/// The figures of the design: `cargo test -p evse-core --test charger_solar_days -- --ignored
/// --nocapture figures`.
#[test]
#[ignore = "prints figures, by hand"]
fn figures_of_the_days() {
    let skies = [Sky::Clear, Sky::Broken(1), Sky::Broken(2)];
    eprintln!("| Home | Starts | Sun, kWh | Bought, kWh | Changes |");
    for (name, home, peak_w) in homes_of_the_table() {
        let f = skies.map(|sky| day(home.clone(), sky, peak_w).figures());
        let each = |of: fn(&Figures) -> String| f.iter().map(of).collect::<Vec<_>>().join(", ");
        eprintln!(
            "| {name} | {} | {} | {} | {} |",
            each(|f| f.starts.to_string()),
            each(|f| format!("{:.1}", (f.car_wh - f.bought_wh) as f64 / 1_000.0)),
            each(|f| format!("{:.1}", f.bought_wh as f64 / 1_000.0)),
            each(|f| f.changes.to_string()),
        );
    }
}

/// The most changes of the current in any ten minutes since `from`.
fn most_changes(day: &Day, from: u64) -> usize {
    let since = day.changes.partition_point(|&at| at < from);
    let changes = &day.changes[since..];
    let in_ten_minutes = |first: usize| {
        let end = changes[first] + 600_000;
        changes[first..].partition_point(|&at| at < end)
    };
    (0..changes.len()).map(in_ten_minutes).max().unwrap_or(0)
}

fn hold(hold_s: u16, home: Home) -> Home {
    let settings = Settings {
        hold_s,
        ..home.settings
    };
    Home { settings, ..home }
}

/// The error of the battery's own regulation, and room for days.
fn roomy(aim_w: i64, mut home: Home) -> Home {
    let storage = home.storage.as_mut().unwrap();
    (storage.aim_w, storage.capacity_wh) = (aim_w, 100_000);
    home
}

fn most_starts_in_an_hour(day: &Day) -> usize {
    let wake = |body: &str| matches!(body, "FE" | "SB");
    let sent = day.house.h.sent.iter().filter(|f| wake(&f.body));
    let starts: Vec<u64> = sent.map(|f| f.at_ms).collect();
    let in_an_hour = |&from: &u64| {
        let within = |at: &&u64| (from..from + HOUR_MS).contains(*at);
        starts.iter().filter(within).count()
    };
    starts.iter().map(in_an_hour).max().unwrap_or(0)
}

/// The period of the meter, its delay and the speed of the car change little: a day of broken
/// clouds gives the car most of what a fast meter gives, for the same starts.
#[test]
fn a_cloudy_day_with_each_meter() {
    let every = |s: u64| late(Topic::every(s * 1_000));
    for (grid, ramp_ma_per_s) in [
        (every(1), 1_000),
        (every(5), 1_000),
        (every(10), 200),
        (every(30), 1_000),
        (every(30), 200),
        (every(60), 1_000),
        (on_change(10), 1_000),
    ] {
        let home = Home {
            grid,
            ramp_ma_per_s,
            ..home()
        };
        let day = day(home, Sky::Broken(1), PEAK_W);
        let f = day.figures();
        assert!((15..=25).contains(&f.starts), "{grid:?}: {f:?}");
        assert!(most_starts_in_an_hour(&day) <= 5, "{grid:?}: {f:?}");
        assert!(f.car_wh - f.bought_wh > 13_000, "{grid:?}: {f:?}");
        assert!(f.bought_wh < 3_200, "{grid:?}: {f:?}");
    }
}

#[test]
fn a_clear_day_is_one_charge_that_buys_nothing() {
    let day = day(home(), Sky::Clear, PEAK_W);
    let f = day.figures();
    assert_eq!(f.starts, 1);
    assert!(f.car_wh > 34_000 && f.bought_wh < 50, "{f:?}");
}

/// A day whose sun never gives 6 A starts nothing.
#[test]
fn a_dark_day_starts_nothing() {
    let day = day(home(), Sky::Dark, PEAK_W);
    let f = day.figures();
    assert!(f.starts == 0 && f.car_wh < 5, "{f:?}");
}

#[test]
fn scenario_cloudy_day() {
    for battery in [Battery::CarFirst, Battery::BatteryFirst] {
        let day = day(with(battery, 2_000), Sky::Broken(2), 9_000);
        let f = day.figures();
        assert!(f.starts > 5 && f.car_wh > 15_000, "{f:?}");
        assert!(day.stores_nothing());
    }
}

/// One hour to settle, then one hour of the same sun and load.
struct Steady {
    changes: usize,
    least_a: u8,
    most_a: u8,
    starts: usize,
}

fn steady(home: Home, spare_w: i64) -> Steady {
    let mut day = Day::new(home);
    let weather = |_| (spare_w + 300, 300);
    day.run(HOUR_MS, weather);
    let (mut least_a, mut most_a) = (u8::MAX, 0);
    day.run_with(HOUR_MS, weather, |day| {
        let a = (day.house.cap() / 1_000) as u8;
        (least_a, most_a) = (least_a.min(a), most_a.max(a));
    });
    Steady {
        changes: most_changes(&day, HOUR_MS),
        least_a,
        most_a,
        starts: day.starts(),
    }
}

/// (name, home, the export that the car leaves, W). The batteries are full.
fn quiet_homes() -> Vec<(&'static str, Home, i64)> {
    let three = |car_phases| Home {
        charger_phases: 3,
        car_phases,
        ..home()
    };
    let mut accepted = home();
    accepted.settings.accepted_w = 700;
    let first = with(Battery::BatteryFirst, 10_000);
    let alone = Home {
        battery: None,
        ..first.clone()
    };
    vec![
        ("no battery", home(), 0),
        ("no hold", hold(0, home()), 0),
        ("accepted grid power", accepted, 0),
        ("three phases", three(3), 0),
        ("battery first, full", first, 200),
        ("battery first, full, its power unknown", alone, 200),
    ]
}

fn each_quiet_home(meters_s: &[u64], spares_w: &[i64]) {
    for (name, home, left_w) in quiet_homes() {
        let phases = i64::from(home.charger_phases);
        for &s in meters_s {
            for ramp_ma_per_s in [200, 1_000] {
                for &spare_w in spares_w {
                    let home = Home {
                        grid: late(Topic::every(s * 1_000)),
                        ramp_ma_per_s,
                        ..home.clone()
                    };
                    let seen = steady(home, spare_w * phases + left_w);
                    let at = format!("{name}, {s} s, {ramp_ma_per_s} mA/s, {spare_w} W");
                    assert!(seen.changes <= 1, "{at}: {} changes", seen.changes);
                    let expected = (spare_w / 230) as u8;
                    assert_eq!((seen.least_a, seen.most_a), (expected, expected), "{at}");
                    assert_eq!(seen.starts, 1, "{at}");
                }
            }
        }
    }
}

#[test]
fn no_oscillation_at_constant_sun_and_load() {
    each_quiet_home(&[1, 10, 60], &[1_400, 3_050]);
}

#[test]
#[ignore = "longer, by hand"]
fn no_oscillation_with_more_meters_and_suns() {
    let spares_w = [
        1_380, 1_440, 1_620, 2_299, 2_300, 2_301, 3_050, 5_000, 7_000,
    ];
    each_quiet_home(&[1, 2, 5, 10, 20, 30, 60], &spares_w);
}

/// Known limit (design, Simulation): the grid power and the battery power are not measured at
/// the same time, so while the battery gives way to a car that rises, their sum shows a purchase
/// that is not there, and the car goes down again. It stays 1 A, without a relay cycle.
#[test]
fn car_first_moves_by_1_a_at_most() {
    for (grid_s, battery_s) in [(1, 1), (10, 10), (10, 60), (30, 5)] {
        for (offset_ms, ramp_ma_per_s) in [(0, 200), (1_000, 1_000), (3_000, 200)] {
            for (answer_ms, spare_w) in [(3_000, 2_310), (30_000, 3_050)] {
                let mut home = Home {
                    grid: late(Topic::every(grid_s * 1_000)),
                    battery: Some(Topic {
                        offset_ms,
                        ..Topic::every(battery_s * 1_000)
                    }),
                    ramp_ma_per_s,
                    ..roomy(0, with(Battery::CarFirst, 0))
                };
                home.storage.as_mut().unwrap().answer_ms = answer_ms;
                let seen = steady(home, spare_w);
                assert!(seen.most_a - seen.least_a <= 1);
                assert_eq!((seen.most_a, seen.starts), ((spare_w / 230) as u8, 1));
                assert!(seen.changes <= 20, "{}", seen.changes);
            }
        }
    }
}

/// Fails: up to 34 starts an hour. While the battery gives way to a car that starts, the late grid
/// power and the battery power show a few watts bought, and one such reading pauses the charge. A
/// hold of 240 s rides over it.
#[test]
#[ignore = "known limit of the design (Simulation): car first with a hold under 240 s"]
fn car_first_without_a_hold_starts_once() {
    let home = Home {
        grid: late(Topic::every(10_000)),
        battery: Some(Topic {
            offset_ms: 1_000,
            ..Topic::every(10_000)
        }),
        ..hold(0, roomy(0, with(Battery::CarFirst, 0)))
    };
    assert_eq!(steady(home, 1_500).starts, 1);
}

#[test]
fn car_first_with_the_default_hold_starts_once() {
    for (offset_ms, spare_w) in [(0, 1_450), (1_000, 1_500), (3_000, 1_650)] {
        let home = Home {
            grid: late(Topic::every(10_000)),
            battery: Some(Topic {
                offset_ms,
                ..Topic::every(10_000)
            }),
            ..roomy(0, with(Battery::CarFirst, 0))
        };
        assert_eq!(steady(home, spare_w).starts, 1);
    }
}

/// Nova counts three phases: the car takes a third of the sun, and needs 4,140 W to start.
#[test]
fn a_car_on_one_phase_of_three() {
    let one = || Home {
        charger_phases: 3,
        ..home()
    };
    assert_eq!(steady(one(), 4_100).starts, 0);
    let seen = steady(one(), 4_200);
    assert_eq!((seen.starts, seen.changes), (1, 0));
    // It climbs until less than one ampere on three phases, 690 W, is left.
    let left_w = |a: i64| 4_200 - 230 * a;
    let expected = (6..32).find(|&a| left_w(a) < 690).unwrap();
    assert_eq!(i64::from(seen.least_a), expected);
    let f = day(one(), Sky::Broken(1), 12_000).figures();
    assert!(f.starts <= 8 && f.bought_wh < 1_600, "{f:?}");
}

/// The sun falls slowly from 6.5 to 3.3 kW, so that the battery hides it, with a car that charges
/// beside a battery that takes its 3 kW. Whether the battery gets its power back within the descent
/// of the car and one hold, and what it lost, Wh.
fn sun_falls(home: Home) -> (bool, i64) {
    let Report::Every(period_ms) = home.grid.report else {
        panic!("a period");
    };
    let answer_ms = home.storage.unwrap().answer_ms as u64;
    let hold_ms = u64::from(home.settings.hold_s) * 1_000;
    let mut day = Day::new(home);
    day.run(HOUR_MS, |_| (6_500, 300));
    // 13 A, or 11 A with 300 VA taken off.
    assert!(day.house.cap() >= 11_000 && day.plant.battery_w() == -3_000);
    let (from, fall_ms) = (day.now(), 320_000);
    let falling = |now: u64| (6_500 - ((now - from) / 100).min(3_200) as i64, 300);
    // 1 A per reading to 6 A, one more to begin the hold; a fast meter waits for the car, 10 s.
    // Then the battery takes over.
    let descent_ms = 8 * period_ms.max(10_000);
    let back_ms = from + fall_ms + descent_ms + hold_ms + 7 * answer_ms;
    let mut back = true;
    day.run_with(2 * HOUR_MS, falling, |day| {
        let short_w = (day.plant.battery_w() - day.plant.battery_alone_w()).abs();
        back &= day.now() < back_ms || short_w <= 5;
    });
    (back, day.plant.battery_lost_wh())
}

fn beside_a_roomy_battery(aim_w: i64, period_s: u64, its_power: bool) -> Home {
    let home = with(Battery::BatteryFirst, 0);
    let battery = home.battery.filter(|_| its_power);
    Home {
        grid: late(Topic::every(period_s * 1_000)),
        battery,
        ..roomy(aim_w, home)
    }
}

/// INV12.
#[test]
fn battery_first_gives_the_battery_its_charge_back() {
    for aim_w in [-150, -50, 0, 150] {
        for (period_s, answer_ms) in [(1, 3_000), (10, 30_000), (30, 3_000), (60, 3_000)] {
            for its_power in [false, true] {
                let mut home = beside_a_roomy_battery(aim_w, period_s, its_power);
                home.storage.as_mut().unwrap().answer_ms = answer_ms;
                let (back, lost_wh) = sun_falls(home);
                let at = format!("aim {aim_w} W, {period_s} s, its power {its_power}");
                assert!(back && lost_wh < 350, "{at}: {lost_wh} Wh");
            }
        }
    }
}

/// A battery with 100 var or less gets its charge back, one with 200 var only with 300 VA taken off
/// what is sent (design D2b, R13).
#[test]
fn battery_first_with_a_meter_in_va() {
    for its_power in [false, true] {
        for (var, taken_off_va, expected) in [
            (100, 0, true),
            (200, 0, false),
            (300, 0, false),
            (100, 300, true),
            (200, 300, true),
            (300, 300, true),
        ] {
            let home = Home {
                var,
                taken_off_va,
                ..beside_a_roomy_battery(-50, 30, its_power)
            };
            let (back, lost_wh) = sun_falls(home);
            assert_eq!(back, expected, "{var} var, {taken_off_va} VA off");
            assert_eq!(lost_wh < 350, expected, "{var} var: {lost_wh} Wh");
        }
    }
}

/// VA cost changes of the current, not energy nor relay cycles (design D2b).
#[test]
fn no_battery_with_a_meter_in_va() {
    let in_w = day(home(), Sky::Clear, PEAK_W).figures();
    for (var, taken_off_va) in [(200, 0), (300, 0), (300, 300)] {
        let home = Home {
            var,
            taken_off_va,
            ..home()
        };
        let f = day(home, Sky::Clear, PEAK_W).figures();
        assert!(f.starts == 1 && f.bought_wh < 100, "{f:?}");
        assert!(f.car_wh * 100 > in_w.car_wh * 94, "{f:?}, {in_w:?} in W");
    }
}

#[test]
fn battery_first_leaves_a_battery_its_maximum_power() {
    let mut day = Day::new(roomy(0, with(Battery::BatteryFirst, 0)));
    day.run(HOUR_MS, |_| (7_000, 300));
    // 3,700 W are left, 200 W of them stay.
    assert_eq!((day.house.cap(), day.plant.battery_w()), (15_000, -3_000));
    assert!(day.plant.battery_lost_wh() < 5 && day.plant.bought_wh() < 5);
}

/// The battery feeds the house in the evening: it does not start the car, nor go into it.
#[test]
fn a_battery_that_discharges_in_the_evening() {
    for battery in [Battery::CarFirst, Battery::BatteryFirst] {
        let mut day = Day::new(with(battery, 10_000));
        day.run(HOUR_MS, |_| (4_000, 300));
        assert!(day.charges(), "{battery:?}");
        let (starts, before_wh) = (day.starts(), day.plant.stored_wh());
        day.run(400_000, |_| (0, 900));
        assert!(day.waits(), "{battery:?}");
        // One hold at 6 A.
        let hold_wh = 1_380 * 320 / 3_600;
        assert!(day.plant.battery_lost_wh() <= hold_wh + 40);
        let car_wh = day.plant.car_wh();
        day.run(6 * HOUR_MS, |now| (0, 200 + loads(now) / 2));
        assert_eq!((day.starts(), day.plant.car_wh()), (starts, car_wh));
        assert!(day.plant.stored_wh() < before_wh - 1_000);
    }
}

/// A 2 kW load that switches every 20 to 90 s makes a battery overshoot, and its export looks like
/// sun.
#[test]
fn a_flickering_load_beside_a_battery_starts_nothing() {
    for its_power in [false, true] {
        for (seed, answer_ms) in [(1, 3_000), (2, 30_000)] {
            let mut home = beside_a_roomy_battery(0, 10, its_power);
            let storage = home.storage.as_mut().unwrap();
            (storage.answer_ms, storage.stored_wh) = (answer_ms, 5_000);
            let (mut on, mut until, mut n) = (false, 0, 0);
            let mut switches = Vec::new();
            while until < 4 * HOUR_MS {
                until += 20_000 + random(seed, n) * 70;
                switches.push(until);
                n += 1;
                on = !on;
            }
            let load_w = |now: u64| {
                let switched = switches.partition_point(|&at| at <= now);
                300 + 2_000 * (switched % 2) as i64
            };
            let mut day = Day::new(home);
            day.run(4 * HOUR_MS, |now| (2_500, load_w(now)));
            assert_eq!(day.starts(), 0, "answer {answer_ms} ms, {its_power}");
        }
    }
}

/// Topics that come at other times than each other cost some energy, no more relay cycles than the
/// clouds ask for.
#[test]
fn grid_and_battery_out_of_step() {
    for battery in [Battery::CarFirst, Battery::BatteryFirst] {
        let together = day(with(battery, 2_000), Sky::Broken(1), 9_000).figures();
        for (grid_s, battery_s, offset_ms) in [(10, 60, 37_000), (30, 5, 3_000), (10, 10, 5_000)] {
            let home = Home {
                grid: late(Topic::every(grid_s * 1_000)),
                battery: Some(Topic {
                    offset_ms,
                    ..Topic::every(battery_s * 1_000)
                }),
                ..with(battery, 2_000)
            };
            let day = day(home, Sky::Broken(1), 9_000);
            let f = day.figures();
            assert!(f.car_wh * 100 > together.car_wh * 85, "{f:?}, {together:?}");
            assert!(most_starts_in_an_hour(&day) <= 6 && f.starts <= 26, "{f:?}");
            assert!(f.bought_wh < 700, "{f:?}");
        }
    }
}

/// Load shedding at 6,000 W: an oven of 5,800 W and the 6 A of a hold go over it under a cloud.
/// `Day::step` checks at each step that the permitted current is under both caps.
#[test]
fn scenario_both_on() {
    let limit_w = 6_000;
    let period_ms = 10_000;
    let home = Home {
        shedding: Shedding {
            enabled: true,
            power_limit_w: limit_w as u32,
            ..Shedding::DISABLED
        },
        ..home()
    };
    let late_ms = home.grid.late_ms;
    let mut day = Day::new(home);
    let weather = |now: u64| {
        let (sun_w, load_w) = weather(Sky::Broken(1), PEAK_W)(now);
        // Every 40 minutes for 10.
        let oven_w = if now / 60_000 % 40 < 10 { 5_800 } else { 0 };
        (sun_w, load_w + oven_w)
    };
    let (mut over_ms, mut longest_ms) = (0, 0);
    let (mut shed, mut by_the_sun) = (0, 0);
    let mut charged = false;
    day.run_with(15 * HOUR_MS, weather, |day| {
        let car_w = day.plant.car_w();
        let over = car_w > 0 && day.plant.grid_w > limit_w;
        over_ms = if over { over_ms + 500 } else { 0 };
        longest_ms = longest_ms.max(over_ms);
        let caps = (day.house.h.shedding_cap_ma(), day.house.h.solar_cap_ma());
        let (Some(shedding_ma), Some(solar_ma)) = caps else {
            return;
        };
        if day.now() > 60_000 {
            let paused = charged && !day.charges();
            charged = day.charges();
            shed += usize::from(paused && shedding_ma < 6_000);
            by_the_sun += usize::from(solar_ma > 0 && solar_ma < shedding_ma);
        }
    });
    assert!(shed > 0 && by_the_sun > 10_000, "{shed}, {by_the_sun}");
    assert!(longest_ms <= period_ms + late_ms + 3_000, "{longest_ms} ms");
    let f = day.figures();
    assert!(f.car_wh > 8_000, "{f:?}");
}
