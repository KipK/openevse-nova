//! The grid power and the battery power on two topics with their own periods (change
//! `m2-solar-divert`, design D3): a reading of one proves nothing about the other.
#[allow(unused_imports)]
mod solar_support;

use evse_core::measurement::{PayloadError, RawReading};
use evse_core::solar::{Battery, Charge, Settings, State};
use solar_support::{accepted, battery, grid, BatteryPower, GridPower, Unit, STEP_MS};

const HOUR_MS: u64 = 3_600_000;

/// When a topic publishes: every `period_ms`, the first time after `offset_ms`.
#[derive(Clone, Copy)]
struct Topic {
    period_ms: u64,
    offset_ms: u64,
}

fn every(period_ms: u64, offset_ms: u64) -> Topic {
    Topic {
        period_ms,
        offset_ms,
    }
}

impl Topic {
    /// The number of the message due now.
    fn due(self, ms: u64) -> Option<u64> {
        let since = ms.checked_sub(self.offset_ms)?;
        (since % self.period_ms == 0).then_some(since / self.period_ms)
    }
}

/// A home whose car draws at once all that it is told. The powers are without the car, which the
/// grid gives.
struct Home {
    u: Unit,
    grid: Topic,
    battery: Topic,
    from: u64,
    bought_mws: u64,
}

impl Home {
    fn new(settings: Settings, grid: Topic, battery: Topic) -> Home {
        Home {
            u: Unit::new(settings),
            grid,
            battery,
            from: 0,
            bought_mws: 0,
        }
    }

    fn car_w(&self) -> i32 {
        let draws = self.u.charge == Charge::Running;
        i32::from(draws) * self.u.asked_ma as i32 / 1_000 * 230
    }

    /// `grid_w` and `battery_w` by the number of the message; `check` after each turn, with the
    /// time.
    fn run(
        &mut self,
        ms: u64,
        grid_w: impl Fn(u64) -> i32,
        battery_w: impl Fn(u64) -> i32,
        mut check: impl FnMut(&mut Unit, u64),
    ) {
        self.from = self.u.now;
        for at in (0..ms).step_by(STEP_MS as usize) {
            let car_w = self.car_w();
            self.u.meter_ma = Some(car_w * 1_000 / 230);
            if let Some(n) = self.grid.due(at) {
                self.u.put(GridPower, grid_w(n) + car_w);
            }
            if let Some(n) = self.battery.due(at) {
                self.u.put(BatteryPower, battery_w(n));
            }
            let sun_w = -(grid_w(at.saturating_sub(self.grid.offset_ms) / self.grid.period_ms)
                + battery_w(at.saturating_sub(self.battery.offset_ms) / self.battery.period_ms));
            self.bought_mws += (car_w - sun_w).clamp(0, car_w) as u64 * STEP_MS;
            self.u.run(STEP_MS);
            let since = self.u.now - self.from;
            check(&mut self.u, since);
        }
    }

    fn bought_wh(&self) -> u64 {
        self.bought_mws / 3_600_000
    }
}

fn charging(hold_s: u16, setting: Battery, grid: Topic, battery_topic: Topic) -> Home {
    let settings = Settings {
        hold_s,
        ..battery(setting)
    };
    let mut home = Home::new(settings, grid, battery_topic);
    home.run(400_000, |_| -4_000, |_| 0, |_, _| {});
    assert_eq!(home.u.starts.len(), 1);
    home.bought_mws = 0;
    home
}

/// One topic has one good value between two bad ones, the other one repeats its value in the
/// meantime: that is no 60 s of sun.
#[test]
fn scenario_one_good_reading_of_the_slow_topic() {
    let by_turns = |n: u64| if n % 2 == 1 { -4_000 } else { 0 };
    for (setting, grid, battery_topic) in [
        (Battery::CarFirst, every(75_000, 0), every(10_000, 3_000)),
        (Battery::CarFirst, every(61_000, 0), every(10_000, 3_000)),
        (
            Battery::BatteryFirst,
            every(75_000, 0),
            every(10_000, 3_000),
        ),
        (Battery::CarFirst, every(10_000, 0), every(75_000, 3_000)),
        (Battery::CarFirst, every(10_000, 0), every(61_000, 3_000)),
    ] {
        let slow_grid = grid.period_ms > battery_topic.period_ms;
        let mut home = charging(300, setting, grid, battery_topic);
        let mut paused = None;
        home.run(
            4 * HOUR_MS,
            |n| if slow_grid { by_turns(n) } else { 0 },
            |n| if slow_grid { 0 } else { by_turns(n) },
            |u, at| {
                if u.cap() == 0 {
                    paused.get_or_insert(at);
                }
            },
        );
        let paused = paused.expect("never pauses");
        assert!((300_000..=304_000).contains(&paused), "{paused} ms");
        assert_eq!(home.u.starts.len(), 1);
        assert!(home.bought_wh() < 70, "{} Wh", home.bought_wh());
    }
}

/// The second topic says nothing about the sun that the first one has just shown.
#[test]
fn scenario_two_slow_topics() {
    for (setting, offset_ms) in [
        (Battery::CarFirst, 2_000),
        (Battery::BatteryFirst, 2_000),
        (Battery::CarFirst, 73_000),
    ] {
        let (grid, battery_topic) = (every(75_000, 0), every(75_000, offset_ms));
        let mut home = Home::new(battery(setting), grid, battery_topic);
        home.run(300_000, |_| 300, |_| 0, |_, _| {});
        // Each topic has sent two messages of this sun.
        let second_ms = grid.period_ms + offset_ms;
        let mut opened = None;
        home.run(
            600_000,
            |_| -5_000,
            |_| 0,
            |u, at| {
                if u.cap() > 0 {
                    assert!(at > second_ms, "{at} ms");
                    opened.get_or_insert(at);
                }
            },
        );
        let opened = opened.expect("never starts");
        assert!(opened <= 230_000, "{opened} ms");
    }
}

/// The car begins to draw after the reading of the grid that began a doubt. That reading does not
/// become better with the current that came later, however often the battery repeats its value.
#[test]
fn scenario_old_grid_power_does_not_end_a_doubt() {
    for (setting, grid_w) in [(Battery::CarFirst, 0), (Battery::BatteryFirst, -1_000)] {
        for period_ms in [1_000, 10_000] {
            let settings = Settings {
                hold_s: 0,
                ..battery(setting)
            };
            let sunny = [(GridPower, -1_600), (BatteryPower, 0)];
            let mut u = Unit::charging(settings, 6_000, 0, &sunny);
            u.run(1_000);
            u.live(GridPower, grid_w);
            let from = u.now;
            u.run(3_000);
            u.meter_ma = Some(6_000);
            while u.cap() > 0 {
                u.feed(&[(BatteryPower, 0)], period_ms, 250);
                assert!(u.now <= from + 15_000, "{} ms", u.now - from);
            }
            assert_eq!(u.now, from + 15_000);
        }
    }
}

/// Topics with their usual periods still start, rise and end a hold: 60 s of sun, and at most the
/// time that the slower topic needs for two readings and the 60 s for its next one.
#[test]
fn scenario_usual_periods() {
    let first = |home: &mut Home, grid_w: i32, seen: fn(&Unit, u32) -> bool| {
        let (cap_ma, mut at_ms) = (home.u.cap(), None);
        home.run(
            600_000,
            |_| grid_w,
            |_| 0,
            |u, at| {
                if seen(u, cap_ma) {
                    at_ms.get_or_insert(at);
                }
            },
        );
        at_ms.expect("never")
    };
    let higher: fn(&Unit, u32) -> bool = |u, cap_ma| u.cap() > cap_ma;
    for (grid, battery_topic, limit_ms) in [
        (every(10_000, 0), every(10_000, 3_000), 64_000),
        (every(10_000, 0), every(30_000, 23_000), 84_000),
        (every(30_000, 0), every(10_000, 4_000), 65_000),
        (every(30_000, 0), every(1_000, 0), 61_000),
        (every(2_000, 0), every(60_000, 1_000), 62_000),
        (every(2_000, 0), every(60_000, 59_000), 120_000),
    ] {
        let mut home = Home::new(battery(Battery::CarFirst), grid, battery_topic);
        home.run(300_000, |_| 300, |_| 0, |_, _| {});
        let opened = first(&mut home, -5_000, higher);
        let raised = first(&mut home, -7_000, higher);
        home.run(180_000, |_| 300, |_| 0, |_, _| {});
        assert_eq!(home.u.state(), State::Holding);
        let ended = first(&mut home, -5_000, |u, _| u.state() == State::Following);
        for at_ms in [opened, raised, ended] {
            assert!((60_000..=limit_ms).contains(&at_ms), "{at_ms} ms");
        }
        assert_eq!(home.u.starts.len(), 1);
    }
}

/// INV13: the reading before a change of the settings is not one of the two that a start needs.
#[test]
fn a_changed_setting_needs_two_new_readings() {
    let sunny = [(GridPower, -6_000)];
    let mut u = Unit::new(accepted(500, battery(Battery::None)));
    u.acts = false;
    u.feed(&sunny, 70_000, 280_000);
    u.live(GridPower, -6_000);
    assert!(u.cap() > 0);
    u.settings.accepted_w = 0;
    u.run(70_000);
    u.live(GridPower, -6_000);
    assert_eq!(u.cap(), 0);
    u.run(70_000);
    u.live(GridPower, -6_000);
    assert!(u.cap() > 0);
}

/// A slow battery topic does not turn the doubt of a car that begins to draw into a pause: the
/// next grid power, with the current that is now known, ends it.
#[test]
fn a_new_grid_power_ends_a_doubt_without_the_battery() {
    let settings = Settings {
        hold_s: 0,
        ..battery(Battery::CarFirst)
    };
    let sunny = [(GridPower, -1_600), (BatteryPower, 0)];
    let mut u = Unit::charging(settings, 6_000, 0, &sunny);
    u.run(1_000);
    u.live(GridPower, 0);
    u.run(2_000);
    u.meter_ma = Some(6_000);
    u.run(8_000);
    u.live(GridPower, -200);
    u.feed(&[(GridPower, -200)], 10_000, 60_000);
    assert_eq!((u.cap(), u.state()), (6_000, State::Following));
}

/// A meter that publishes on change says nothing while the house takes the sun, then sends two good
/// values a few seconds apart: the old one was in force until the first of them.
#[test]
fn scenario_two_good_values_after_a_slow_low_one() {
    for (quiet_ms, next_ms) in [(61_000, 5_000), (75_000, 6_000), (89_000, 30_000)] {
        // A start, then a rise of a charge at 6 A.
        for charging in [false, true] {
            let (low_w, sunny_w, before_ma) = if charging {
                (0, -2_300, 6_000)
            } else {
                (400, -4_000, 0)
            };
            let mut u = if charging {
                let mut u = Unit::charging(battery(Battery::None), 6_000, 6_000, &[(GridPower, 0)]);
                u.acts = false;
                u
            } else {
                Unit::new(battery(Battery::None))
            };
            u.feed(&[(GridPower, low_w)], 10_000, 20_000);
            u.live(GridPower, low_w);
            u.run(quiet_ms);
            assert_eq!(u.cap(), before_ma);
            let from = u.now;
            u.live(GridPower, sunny_w);
            u.run(next_ms);
            while u.cap() == before_ma {
                u.feed(&[(GridPower, sunny_w)], next_ms, next_ms);
                assert!(u.now <= from + 130_000, "never");
            }
            let steady_ms = u.now - next_ms - from;
            assert!(
                steady_ms >= 60_000,
                "{steady_ms} ms, quiet {quiet_ms} ms, charging {charging}"
            );
        }
    }
}

/// 60 s of sun count from the first good reading, whatever the period of the meter and wherever
/// the readings fall in the 5 s of a bucket; then the next reading may start the charge.
#[test]
fn an_ordinary_start_waits_for_60_s_and_one_period_at_most() {
    for period_ms in [1_000, 5_000, 10_000, 30_000, 60_000] {
        for offset_ms in (0..5_000).step_by(250) {
            let mut u = Unit::new(battery(Battery::None));
            u.run(offset_ms + 250);
            u.feed(&[(GridPower, 300)], period_ms, 300_000);
            let from = u.now;
            while u.cap() == 0 {
                u.live(GridPower, -5_000);
                if u.cap() == 0 {
                    u.run(period_ms);
                }
            }
            let waited_ms = u.now - from;
            let expected = 60_000..=60_000 + period_ms.max(5_000);
            assert!(expected.contains(&waited_ms), "{waited_ms} of {period_ms}");
        }
    }
}

/// During a hold, the grid power still shows a purchase and the battery power, 50 ms later, says that
/// the battery takes the sun. Read in one turn they are one reading of enough sun, dated by the grid
/// power; read apart, the next grid power is the first one.
#[test]
fn scenario_both_topics_in_one_turn() {
    let sun = [(GridPower, 1_380), (BatteryPower, -2_300)];
    for (together, ends_ms) in [(true, 60_000), (false, 70_000)] {
        let steady = [(GridPower, 0), (BatteryPower, 0)];
        let mut u = Unit::charging(battery(Battery::CarFirst), 6_000, 6_000, &steady);
        u.feed(&[(GridPower, 1_380), (BatteryPower, 0)], 10_000, 30_000);
        assert_eq!(u.state(), State::Holding);
        let from = u.now;
        u.put(GridPower, 1_380);
        if !together {
            u.turn();
        }
        u.now += 50;
        u.put(BatteryPower, -2_300);
        u.turn();
        u.run(9_950);
        u.feed(&sun, 10_000, ends_ms - 10_000);
        assert_eq!((u.now - from, u.state()), (ends_ms, State::Holding));
        u.live(GridPower, 1_380);
        u.live(BatteryPower, -2_300);
        assert_eq!(u.state(), State::Following, "together: {together}");
    }
}

/// Only the latest value of a topic is kept, so the turn never sees the bad one.
#[test]
fn scenario_bad_value_replaced_before_the_turn() {
    let sun = [(GridPower, -3_000)];
    let mut u = Unit::new(grid());
    u.feed(&sun, 10_000, 50_000);
    u.cells[GridPower.index()] = Some(RawReading::live(Err(PayloadError::NotANumber), u.now));
    u.feed(&sun, 10_000, 60_000);
    assert_eq!(u.started_once_at(), 13_000);
}
