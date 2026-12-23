//! The solar days recorded upstream, replayed on the whole charger and on a model of upstream's
//! solar divert (change `m2-solar-divert`, task 7.2). By hand:
//! `cargo test -p evse-core --test charger_solar_recorded -- --ignored --nocapture`.
//!
//! The days are read in place and never copied here: they are upstream's (GPL-3, design A23). The
//! model is written from the audit of milestone M0 (2.2) and the issues of the design's table.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::path::{Path, PathBuf};

use charger_support::day::{home, loads, Day, Home, Plant, Storage, Topic, HOUR_MS, STEP_MS};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Battery, Reference};

const DATA: &str = "openevse_esp32_firmware/divert_sim/data";
const DAYS: [&str; 9] = [
    "almostperfect",
    "CloudyMorning",
    "day1",
    "day2",
    "day3",
    "solar-vrms",
    "day1_grid_ie",
    "day2_grid_ie",
    "day3_grid_ie",
];
const DAY_S: u64 = 86_400;

/// The reference repository is beside this one, or beside the worktree. Says so without it.
fn data() -> Option<PathBuf> {
    let crate_dir = env!("CARGO_MANIFEST_DIR");
    let mut above = Path::new(crate_dir).ancestors().map(|dir| dir.join(DATA));
    let found = above.find(|dir| dir.is_dir());
    if found.is_none() {
        eprintln!("skipped: no {DATA} in a directory above {crate_dir}");
    }
    found
}

/// (seconds since the midnight before the first sample, sun W, load W), one each 1 or 2 minutes.
struct Recorded(Vec<(u64, i64, i64)>);

/// A Unix time, or a date and a time.
fn seconds(text: &str) -> u64 {
    if let Ok(unix_s) = text.parse::<u64>() {
        return unix_s % DAY_S;
    }
    let mut parts = text[11..19].split(':').map(|n| n.parse::<u64>().unwrap());
    let mut next = || parts.next().unwrap();
    next() * 3_600 + next() * 60 + next()
}

impl Recorded {
    fn read(dir: &Path, name: &str) -> Recorded {
        let text = std::fs::read_to_string(dir.join(name).with_extension("csv")).unwrap();
        let mut samples: Vec<(u64, i64, i64)> = Vec::new();
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split(',').map(str::trim).collect();
            // A sample that was lost: the one before goes on.
            if fields.iter().any(|field| matches!(*field, "" | "null")) {
                continue;
            }
            let watts = |n: usize| fields[n].parse::<f64>().unwrap() as i64;
            let mut at_s = seconds(fields[0]);
            if let Some(before) = samples.last() {
                while at_s < before.0 {
                    at_s += DAY_S;
                }
            }
            let sun_w = watts(1);
            let load_w = if name.ends_with("grid_ie") {
                (watts(2) + sun_w).max(0)
            } else {
                loads(at_s % DAY_S * 1_000)
            };
            samples.push((at_s, sun_w, load_w));
        }
        Recorded(samples)
    }

    fn length_ms(&self) -> u64 {
        (self.0.last().unwrap().0 - self.0[0].0) * 1_000
    }

    fn at(&self, now_ms: u64) -> (i64, i64) {
        let at_s = self.0[0].0 + now_ms / 1_000;
        let next = self.0.partition_point(|sample| sample.0 <= at_s);
        let (_, sun_w, load_w) = self.0[next.max(1) - 1];
        (sun_w, load_w)
    }
}

/// Where the audit and the issues leave two ways.
#[derive(Clone, Copy, Debug, Default)]
struct Failures {
    /// Under 6 A the current of before stays (#513), instead of 6 A.
    frozen: bool,
    /// The newest reading is applied again every 5 s with the current of now (#901).
    applied_again: bool,
}

/// Upstream's solar divert: the current from the raw value, start and stop from a smoothed one.
struct Upstream {
    plant: Plant,
    reference: Reference,
    failures: Failures,
    now: u64,
    /// The newest reading in W, until it is applied.
    reading_w: Option<i64>,
    applied_ms: Option<u64>,
    smoothed_a: f64,
    charging_since: Option<u64>,
    offered_a: i64,
    starts: usize,
    most_a: i64,
}

impl Upstream {
    fn new(home: Home, failures: Failures) -> Upstream {
        Upstream {
            reference: home.settings.reference,
            plant: Plant::new(home),
            failures,
            now: 0,
            reading_w: None,
            applied_ms: None,
            smoothed_a: 0.0,
            charging_since: None,
            offered_a: 0,
            starts: 0,
            most_a: 0,
        }
    }

    fn run(&mut self, ms: u64, weather: impl Fn(u64) -> (i64, i64)) {
        let end = self.now + ms;
        while self.now < end {
            let (sun_w, load_w) = weather(self.now);
            let told_ma = self.offered_a * 1_000;
            let (grid_w, _) = self.plant.step(self.now, told_ma, sun_w, load_w);
            self.reading_w = match self.reference {
                Reference::Grid => grid_w,
                Reference::SolarPower => grid_w.map(|_| sun_w),
            }
            .or(self.reading_w);
            self.divert();
            self.now += STEP_MS;
        }
    }

    fn divert(&mut self) {
        let since_ms = self.applied_ms.map(|at| self.now - at);
        if since_ms.is_some_and(|ms| ms < 5_000) {
            return;
        }
        let Some(w) = self.reading_w else { return };
        if !self.failures.applied_again {
            self.reading_w = None;
        }
        self.applied_ms = Some(self.now);
        let available_a = match self.reference {
            Reference::Grid => self.plant.gg_ma() as f64 / 1_000.0 - w as f64 / 230.0,
            Reference::SolarPower => w as f64 / 230.0,
        }
        .max(0.0);
        let tau_ms = if available_a > self.smoothed_a {
            20_000.0
        } else {
            600_000.0
        };
        let kept = (-(since_ms.unwrap_or(0) as f64) / tau_ms).exp();
        self.smoothed_a = available_a + (self.smoothed_a - available_a) * kept;
        let enough = self.smoothed_a >= 6.5;
        match self.charging_since {
            None if enough => {
                self.charging_since = Some(self.now);
                self.starts += 1;
            }
            Some(since) if !enough && self.now >= since + 600_000 => self.charging_since = None,
            _ => {}
        }
        self.offered_a = if self.charging_since.is_none() {
            0
        } else if available_a >= 6.0 || !self.failures.frozen {
            (available_a as i64).clamp(6, 32)
        } else {
            self.offered_a.max(6)
        };
        self.most_a = self.most_a.max(self.offered_a);
    }
}

fn by(reference: Reference) -> Home {
    let mut home = home();
    home.settings.reference = reference;
    home
}

/// Sums over the days: energy to the car and bought for it, Wh, starts, the most in a day.
#[derive(Default)]
struct Sum {
    days: i64,
    car_wh: i64,
    bought_wh: i64,
    starts: usize,
    most_starts: usize,
}

impl Sum {
    /// Adds a day; its figures, for the table.
    fn add(&mut self, plant: &Plant, starts: usize) -> String {
        let (car_wh, bought_wh) = (plant.car_wh(), plant.bought_wh());
        self.days += 1;
        self.car_wh += car_wh;
        self.bought_wh += bought_wh;
        self.starts += starts;
        self.most_starts = self.most_starts.max(starts);
        format!("{} ({}), {starts}", kwh(car_wh), kwh(bought_wh))
    }

    fn mean(&self) -> String {
        format!(
            "{} ({}), {:.1} (max {})",
            kwh(self.car_wh / self.days),
            kwh(self.bought_wh / self.days),
            self.starts as f64 / self.days as f64,
            self.most_starts
        )
    }
}

fn kwh(wh: i64) -> String {
    format!("{:.1}", wh as f64 / 1_000.0)
}

fn on_nova(home: Home, recorded: &Recorded, panels: i64) -> Day {
    let mut day = Day::new(home);
    day.run(recorded.length_ms(), |now| {
        let (sun_w, load_w) = recorded.at(now);
        (sun_w * panels, load_w)
    });
    day
}

#[test]
#[ignore = "needs upstream's recorded days beside this repository, by hand"]
fn the_recorded_days() {
    let Some(dir) = data() else { return };
    eprintln!("kWh to the car (bought), starts");
    for (reference, panels) in [
        (Reference::Grid, 1),
        (Reference::Grid, 2),
        (Reference::SolarPower, 1),
    ] {
        eprintln!("| {reference:?}, panels x {panels} | Nova | Upstream |");
        let (mut nova, mut upstream) = (Sum::default(), Sum::default());
        for name in DAYS {
            // The second reference is for the days that recorded the sun alone.
            if reference == Reference::SolarPower && name.ends_with("grid_ie") {
                continue;
            }
            let recorded = Recorded::read(&dir, name);
            let day = on_nova(by(reference), &recorded, panels);
            assert!(day.starts() <= 20, "{name}: {}", day.starts());
            let mut other = Upstream::new(by(reference), Failures::default());
            other.run(recorded.length_ms(), |now| {
                let (sun_w, load_w) = recorded.at(now);
                (sun_w * panels, load_w)
            });
            let ours = nova.add(&day.plant, day.starts());
            let theirs = upstream.add(&other.plant, other.starts);
            eprintln!("| {name} | {ours} | {theirs} |");
        }
        eprintln!("| mean | {} | {} |", nova.mean(), upstream.mean());
    }
    for s in [1, 5, 30, 60] {
        let mut sum = Sum::default();
        for name in DAYS {
            let mut home = home();
            home.grid = Topic::every(s * 1_000);
            let day = on_nova(home, &Recorded::read(&dir, name), 1);
            sum.add(&day.plant, day.starts());
        }
        eprintln!("| Nova, meter {s} s, mean | {} | |", sum.mean());
    }
}

/// "Both on" and "Cloudy day" on the recorded days. `Day` checks at each step that the permitted
/// current is under both caps.
#[test]
#[ignore = "needs upstream's recorded days beside this repository, by hand"]
fn the_recorded_days_with_load_shedding_and_a_battery() {
    let Some(dir) = data() else { return };
    for name in DAYS {
        for battery in [Battery::None, Battery::CarFirst, Battery::BatteryFirst] {
            let mut home = home();
            home.settings.battery = battery;
            if battery != Battery::None {
                home.storage = Some(Storage::new(2_000));
                home.battery = Some(Topic::every(10_000));
            }
            home.shedding = Shedding {
                enabled: true,
                power_limit_w: 6_000,
                ..Shedding::DISABLED
            };
            let day = on_nova(home, &Recorded::read(&dir, name), 2);
            eprintln!("{name}, {battery:?}: {:?}", day.figures());
            // Battery first may take all the sun of a poor day.
            let first = battery == Battery::BatteryFirst;
            assert!(first || day.plant.car_wh() > 1_000, "{name}, {battery:?}");
            assert!(day.stores_nothing());
        }
    }
}

/// Failures 2, 3 and 5 of the design's table: the model of upstream shows them, Nova does not.
#[test]
#[ignore = "about a model of upstream, by hand"]
fn upstream_failures() {
    // The surplus goes from 16 A, then from 32 A, to nothing.
    for (a, frozen) in [(16, false), (16, true), (32, false)] {
        let sun = |now: u64| (if now < HOUR_MS { a * 230 + 100 } else { 0 }, 0);
        let failures = Failures {
            frozen,
            ..Failures::default()
        };
        let mut upstream = Upstream::new(home(), failures);
        upstream.run(HOUR_MS, sun);
        let (before_wh, mut stopped_s) = (upstream.plant.bought_wh(), None);
        let mut kept_a = 0;
        for s in 1..=3_600 {
            upstream.run(1_000, sun);
            if upstream.offered_a == 0 {
                stopped_s.get_or_insert(s);
            } else {
                kept_a = upstream.offered_a;
            }
        }
        let theirs_s = stopped_s.expect("never stops");
        let theirs_wh = upstream.plant.bought_wh() - before_wh;

        let mut day = Day::new(home());
        day.run(HOUR_MS, sun);
        assert!(day.charges());
        let (before_wh, mut ours_s) = (day.plant.bought_wh(), 0);
        day.run_with(HOUR_MS, sun, |day| {
            if day.charges() {
                ours_s = (day.now() - HOUR_MS) / 1_000;
            }
        });
        let ours_wh = day.plant.bought_wh() - before_wh;
        eprintln!(
            "surplus {a} A to 0, frozen {frozen}: Nova stops after {ours_s} s, {ours_wh} Wh bought; \
             upstream after {theirs_s} s at {kept_a} A, {theirs_wh} Wh"
        );
        assert!((300..=320).contains(&ours_s));
        // 2: frozen at the current of before. 3: the smoothing before the stop.
        assert_eq!(kept_a, if frozen { a } else { 6 });
        assert!(theirs_s > if a == 32 { 900 } else { 500 });
    }

    // 5: a reading of 30 s, with 8.7 A of sun.
    let failures = Failures {
        applied_again: true,
        ..Failures::default()
    };
    let slow = || Home {
        grid: Topic::every(30_000),
        ..home()
    };
    let mut upstream = Upstream::new(slow(), failures);
    upstream.run(HOUR_MS, |_| (2_000, 0));
    let mut day = Day::new(slow());
    let mut most_a = 0;
    day.run_with(
        HOUR_MS,
        |_| (2_000, 0),
        |day| {
            most_a = most_a.max(day.house.cap() / 1_000);
        },
    );
    eprintln!(
        "8.7 A of sun: Nova {most_a} A at most, upstream {} A",
        upstream.most_a
    );
    assert_eq!(most_a, 8);
    assert!(upstream.most_a > 16);
}
