//! Whole days in mode Solar (change `m2-solar-divert`, group 7): a home with panels, loads, a car
//! that ramps, late meters and a battery with its own regulation, around the [`House`]. The meters
//! read what the plant does, never what Nova thinks.
use super::house::{controller, option_on, House, Sun};
use super::{by_nova, config};
use evse_core::charger::{EventKind, Mode, PauseCause};
use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings;
use std::collections::VecDeque;

pub const HOUR_MS: u64 = 3_600_000;
pub const STEP_MS: u64 = 500;
/// `$GG` gives the mean of a past second.
const GG_LATE_STEPS: usize = 2;
const VOLTS: i64 = 230;

#[derive(Clone, Copy, Debug)]
pub enum Report {
    Every(u64),
    /// Only a change of so many watts, and not sooner than this after the last message.
    OnChange(i64, u64),
}

/// How a value reaches Nova.
#[derive(Clone, Copy, Debug)]
pub struct Topic {
    pub report: Report,
    pub offset_ms: u64,
    /// From the measurement to Nova.
    pub late_ms: u64,
}

impl Topic {
    pub const fn every(period_ms: u64) -> Topic {
        Topic {
            report: Report::Every(period_ms),
            offset_ms: 0,
            late_ms: 2_000,
        }
    }
}

/// A home battery, which keeps the grid power at `aim_w` by itself.
#[derive(Clone, Copy, Debug)]
pub struct Storage {
    pub capacity_wh: i64,
    pub stored_wh: i64,
    pub max_w: i64,
    /// The error of its regulation: negative, it leaves an export.
    pub aim_w: i64,
    /// Time constant of its answer.
    pub answer_ms: i64,
}

impl Storage {
    pub const fn new(stored_wh: i64) -> Storage {
        Storage {
            capacity_wh: 10_000,
            stored_wh,
            max_w: 3_000,
            aim_w: 0,
            answer_ms: 3_000,
        }
    }
}

/// What the installer has at home. The power of the sun and of the loads is given to
/// [`Day::run`].
#[derive(Clone, Debug)]
pub struct Home {
    pub settings: Settings,
    pub shedding: Shedding,
    pub charger_phases: u8,
    pub car_phases: i64,
    pub car_max_ma: i64,
    pub ramp_ma_per_s: i64,
    pub grid: Topic,
    /// The grid meter gives VA, with this constant reactive power; 0: it gives W.
    pub var: i64,
    /// What the home automation takes off the VA sent to the grid (design D2b).
    pub taken_off_va: i64,
    pub storage: Option<Storage>,
    pub battery: Option<Topic>,
}

impl Home {
    pub fn new(settings: Settings) -> Home {
        Home {
            settings,
            shedding: Shedding::DISABLED,
            charger_phases: 1,
            car_phases: 1,
            car_max_ma: 32_000,
            ramp_ma_per_s: 1_000,
            grid: Topic::every(10_000),
            var: 0,
            taken_off_va: 0,
            storage: None,
            battery: None,
        }
    }

    /// What the meter says of this active power.
    fn metered_w(&self, w: i64) -> i64 {
        if self.var == 0 {
            return w;
        }
        let va = ((w * w + self.var * self.var) as f64).sqrt() as i64;
        if w >= 0 {
            va
        } else {
            -(va - self.taken_off_va).max(0)
        }
    }
}

pub fn home() -> Home {
    Home::new(option_on())
}

/// The topic, and its messages on their way.
#[derive(Clone, Debug)]
struct Feed {
    topic: Topic,
    /// Time and value of the last message.
    told: Option<(u64, i64)>,
    on_the_way: VecDeque<(u64, i64)>,
}

impl Feed {
    fn new(topic: Topic) -> Feed {
        Feed {
            topic,
            told: None,
            on_the_way: VecDeque::new(),
        }
    }

    /// Measures `w` now if a message is due; the message that Nova receives now.
    fn step(&mut self, now: u64, w: i64) -> Option<i64> {
        let due = match (self.topic.report, self.told) {
            (Report::Every(ms), _) => {
                now >= self.topic.offset_ms && (now - self.topic.offset_ms).is_multiple_of(ms)
            }
            (Report::OnChange(..), None) => true,
            (Report::OnChange(step_w, ms), Some((at, told))) => {
                now >= at + ms && (w - told).abs() >= step_w
            }
        };
        if due {
            self.told = Some((now, w));
            self.on_the_way.push_back((now + self.topic.late_ms, w));
        }
        let (at, _) = self.on_the_way.front()?;
        if *at > now {
            return None;
        }
        self.on_the_way.pop_front().map(|(_, w)| w)
    }
}

#[derive(Clone, Copy, Debug)]
struct Charged {
    storage: Storage,
    stored_mj: i64,
    /// Positive while it gives.
    w: i64,
}

impl Charged {
    fn new(storage: Storage) -> Charged {
        Charged {
            storage,
            stored_mj: storage.stored_wh * HOUR_MS as i64,
            w: 0,
        }
    }

    /// Answers the power that the home needs without it.
    fn step(&mut self, needed_w: i64) {
        let s = self.storage;
        let room = self.stored_mj < s.capacity_wh * HOUR_MS as i64;
        let least = if room { -s.max_w } else { 0 };
        let most = if self.stored_mj > 0 { s.max_w } else { 0 };
        let wanted = (needed_w - s.aim_w).clamp(least, most);
        let gap = wanted - self.w;
        let step = STEP_MS as i64;
        let moved = gap * step / (s.answer_ms + step);
        self.w = if moved == 0 { wanted } else { self.w + moved };
        self.w = self.w.clamp(least, most);
        self.stored_mj -= self.w * step;
    }

    fn stored_wh(&self) -> i64 {
        self.stored_mj / HOUR_MS as i64
    }
}

/// The home without its charger: what a charge that is told `offered_ma` does to it.
#[derive(Clone, Debug)]
pub struct Plant {
    pub home: Home,
    /// Now, then the steps before.
    car_ma: [i64; GG_LATE_STEPS + 1],
    storage: Option<Charged>,
    /// The same battery in the same home without a car.
    alone: Option<Charged>,
    grid: Feed,
    battery: Option<Feed>,
    pub grid_w: i64,
    car_mj: i64,
    bought_mj: i64,
}

/// The messages that Nova receives in a step, W: the grid power, the battery's.
pub type Messages = (Option<i64>, Option<i64>);

impl Plant {
    pub fn new(home: Home) -> Plant {
        Plant {
            car_ma: [0; GG_LATE_STEPS + 1],
            storage: home.storage.map(Charged::new),
            alone: home.storage.map(Charged::new),
            grid: Feed::new(home.grid),
            battery: home.battery.map(Feed::new),
            grid_w: 0,
            car_mj: 0,
            bought_mj: 0,
            home,
        }
    }

    pub fn step(&mut self, now: u64, offered_ma: i64, sun_w: i64, load_w: i64) -> Messages {
        let most_ma = offered_ma.min(self.home.car_max_ma);
        let gained_ma = self.home.ramp_ma_per_s * STEP_MS as i64 / 1_000;
        let before_ma = self.car_ma[0];
        self.car_ma.rotate_right(1);
        self.car_ma[0] = match offered_ma {
            0 => 0,
            _ => most_ma.clamp(before_ma - gained_ma, before_ma + gained_ma),
        };
        let car_w = self.car_w();
        let step = STEP_MS as i64;
        for (battery, needed_w) in [
            (&mut self.storage, load_w + car_w - sun_w),
            (&mut self.alone, load_w - sun_w),
        ] {
            if let Some(battery) = battery {
                battery.step(needed_w);
            }
        }
        let battery_w = self.battery_w();
        self.grid_w = load_w + car_w - sun_w - battery_w;
        self.car_mj += car_w * step;
        self.bought_mj += self.grid_w.clamp(0, car_w) * step;
        let grid = self.grid.step(now, self.home.metered_w(self.grid_w));
        let battery = self.battery.as_mut().and_then(|b| b.step(now, battery_w));
        (grid, battery)
    }

    /// `$GG`, late.
    pub fn gg_ma(&self) -> i64 {
        self.car_ma[GG_LATE_STEPS]
    }

    pub fn car_w(&self) -> i64 {
        self.car_ma[0] * VOLTS * self.home.car_phases / 1_000
    }

    pub fn battery_w(&self) -> i64 {
        self.storage.map_or(0, |s| s.w)
    }

    /// The power of the same battery without a car.
    pub fn battery_alone_w(&self) -> i64 {
        self.alone.map_or(0, |s| s.w)
    }

    pub fn stored_wh(&self) -> i64 {
        self.storage.map_or(0, |s| s.stored_wh())
    }

    pub fn car_wh(&self) -> i64 {
        self.car_mj / HOUR_MS as i64
    }

    /// What the grid gave while the car took it.
    pub fn bought_wh(&self) -> i64 {
        self.bought_mj / HOUR_MS as i64
    }

    /// What the battery holds less than without a car.
    pub fn battery_lost_wh(&self) -> i64 {
        self.alone.map_or(0, |s| s.stored_wh()) - self.stored_wh()
    }
}

/// The figures of a day.
#[derive(Clone, Copy, Debug)]
pub struct Figures {
    pub starts: usize,
    pub car_wh: i64,
    pub bought_wh: i64,
    pub battery_lost_wh: i64,
    /// Changes of the current while the car may charge.
    pub changes: usize,
}

pub struct Day {
    pub house: House,
    pub plant: Plant,
    offered_a: u8,
    /// Times of the changes of the current while the car may charge.
    pub changes: Vec<u64>,
}

impl Day {
    /// Midnight of the virtual clock, mode Solar, a car plugged.
    pub fn new(home: Home) -> Day {
        let mut cfg = config();
        cfg.installer_phases = home.charger_phases;
        let mut house = House::with(cfg, home.settings, Mode::Solar, Sun::Silent, controller());
        *house.shedding() = home.shedding;
        let grid = house.h.grid.as_mut().unwrap();
        grid.configured = 1 << Quantity::GridPower.index() | 1 << Quantity::SolarPower.index();
        if home.battery.is_some() {
            grid.configured |= 1 << Quantity::BatteryPower.index();
        }
        house.h.start();
        Day {
            house,
            plant: Plant::new(home),
            offered_a: 0,
            changes: Vec::new(),
        }
    }

    pub fn now(&self) -> u64 {
        self.house.h.now
    }

    /// `weather`: the power of the sun and of the loads at a time, W.
    pub fn run(&mut self, ms: u64, weather: impl Fn(u64) -> (i64, i64)) {
        self.run_with(ms, weather, |_| {});
    }

    /// [`Day::run`], `check` after each step.
    pub fn run_with(
        &mut self,
        ms: u64,
        weather: impl Fn(u64) -> (i64, i64),
        mut check: impl FnMut(&mut Day),
    ) {
        let end = self.now() + ms;
        while self.now() < end {
            let (sun_w, load_w) = weather(self.now());
            self.step(sun_w, load_w);
            check(self);
        }
    }

    fn step(&mut self, sun_w: i64, load_w: i64) {
        let now = self.now();
        let h = &mut self.house.h;
        let charges = h.ctl.state == 0x03;
        let offered_a = if charges { h.ctl.capacity_a } else { 0 };
        if charges && self.offered_a > 0 && offered_a != self.offered_a {
            self.changes.push(now);
        }
        self.offered_a = offered_a;
        let offered_ma = i64::from(offered_a) * 1_000;
        let (grid_w, battery_w) = self.plant.step(now, offered_ma, sun_w, load_w);
        h.ctl.gg_ma = Some(self.plant.gg_ma() as i32);
        let readings = &mut h.grid.as_mut().unwrap().readings;
        let mut put = |quantity: Quantity, w: Option<i64>| {
            if let Some(w) = w {
                readings[quantity.index()] = Some(RawReading::live(Ok(w as i32 * 1_000), now));
            }
        };
        put(Quantity::GridPower, grid_w);
        // The raw production, on the same meter.
        put(Quantity::SolarPower, grid_w.map(|_| sun_w));
        put(Quantity::BatteryPower, battery_w);
        h.advance(STEP_MS);
        let s = h.ch.state(h.now);
        for cap in s.caps.iter().filter_map(|c| c.state.value_ma()) {
            assert!(s.permitted_ma <= cap, "at {}", h.now);
        }
    }

    pub fn starts(&self) -> usize {
        self.house.wakes(0)
    }

    pub fn charges(&self) -> bool {
        self.house.h.ctl.state == 0x03
    }

    /// The pause is Nova's, for lack of sun.
    pub fn waits(&self) -> bool {
        self.house.h.status() == by_nova(PauseCause::Gate)
    }

    /// No setting of the user changed, so there is nothing to write to flash.
    pub fn stores_nothing(&self) -> bool {
        let changed = |kind: &EventKind| matches!(kind, EventKind::Settings(_));
        !self.house.h.events.iter().any(|e| changed(&e.kind))
    }

    pub fn figures(&self) -> Figures {
        Figures {
            starts: self.starts(),
            car_wh: self.plant.car_wh(),
            bought_wh: self.plant.bought_wh(),
            battery_lost_wh: self.plant.battery_lost_wh(),
            changes: self.changes.len(),
        }
    }
}

/// A repeatable value from 0 to 999 for each `n`.
pub fn random(seed: u64, n: u64) -> u64 {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ n.wrapping_mul(0xD1B5_4A32_D192_ED03);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    x % 1_000
}

/// The panels at a time of the day under a clear sky, W.
pub fn clear_sky(at: u64, peak_w: i64) -> i64 {
    let hour = at as f64 / HOUR_MS as f64;
    let height = ((hour - 7.0) / 12.0 * std::f64::consts::PI).sin();
    if (7.0..19.0).contains(&hour) {
        (height.powf(1.3) * peak_w as f64) as i64
    } else {
        0
    }
}

/// The part of the sun that broken clouds leave, thousandths: a new one every 2 to 5 minutes.
pub fn broken_clouds(at: u64, seed: u64) -> i64 {
    let level = |n: u64| match random(seed, n) {
        0..=449 => 1_000,
        450..=699 => 550,
        _ => 200,
    };
    let of = 120_000 + random(seed, 77) * 180;
    let (n, since) = (at / of, at % of);
    // An edge of 20 s.
    let edge = since.min(20_000) as i64;
    level(n) + (level(n + 1) - level(n)) * edge / 20_000
}

/// Fridge, breakfast, lunch, dinner and an evening of lamps, W.
pub fn loads(at: u64) -> i64 {
    let minute = at / 60_000;
    let within = |from: u64, to: u64| (from..to).contains(&minute);
    let fridge = if minute % 35 < 12 { 90 } else { 0 };
    let meals = if within(7 * 60 + 20, 7 * 60 + 45) {
        1_800
    } else if within(12 * 60 + 5, 12 * 60 + 40) || within(19 * 60, 19 * 60 + 45) {
        // The plate switches.
        if (at / 20_000).is_multiple_of(2) {
            2_400
        } else {
            700
        }
    } else {
        0
    };
    let evening = if within(18 * 60, 23 * 60) { 350 } else { 0 };
    // Electronics and pumps never draw quite the same.
    let small = random(5, at / 2_000) as i64 % 31;
    205 + fridge + meals + evening + small
}
