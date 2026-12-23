//! Doubtful readings (change `m2-solar-divert`, design D4): not enough sun, but nothing bought. A
//! fast grid meter gives them, because it shows a car that begins to draw before `$GG` does.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::by_nova;
use charger_support::house::{option_on, House, Sun};
use evse_core::charger::{Command, Mode, PauseCause};
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Reference, Settings, State};

const STEP_MS: u64 = 250;
/// `$GG` gives the mean of a past second.
const GG_LATE_STEPS: usize = 4;
const DOUBT_MS: u64 = 15_000;
const HOUR_MS: u64 = 3_600_000;
/// How long the last valid `$GG` counts once it has no value any more.
const LAST_CURRENT_MS: u64 = 15_000;

/// A house whose meter reads every second, without delay.
struct Fast {
    house: House,
    /// What the panels give beyond the house, W; `None`: the meter says `unavailable`.
    spare_w: Option<i32>,
    /// The car begins to draw this long after it is offered a current, then gains so much per
    /// second.
    late_ms: u64,
    ramp_ma_per_s: u32,
    /// What it takes at most; 0: it is full.
    car_max_ma: u32,
    /// How often the meter reads, and when within that time.
    period_ms: u64,
    phase_ms: u64,
    car_ma: [u32; GG_LATE_STEPS + 1],
    offered_since: Option<u64>,
    /// `$GG` has no value.
    gg_lost: bool,
}

impl Fast {
    fn new(hold_s: u16, spare_w: i32) -> Fast {
        let settings = Settings {
            hold_s,
            ..option_on()
        };
        let mut house = House::new(settings, Mode::Solar, Sun::Silent);
        house.h.start();
        Fast {
            house,
            spare_w: Some(spare_w),
            late_ms: 0,
            ramp_ma_per_s: 100_000,
            car_max_ma: 32_000,
            period_ms: 1_000,
            phase_ms: 0,
            car_ma: [0; GG_LATE_STEPS + 1],
            offered_since: None,
            gg_lost: false,
        }
    }

    fn step(&mut self) {
        let now = self.house.h.now;
        let ctl = &mut self.house.h.ctl;
        let mut car_ma = 0;
        if ctl.state == 0x03 {
            let since = *self.offered_since.get_or_insert(now);
            if now >= since + self.late_ms {
                let gained = self.ramp_ma_per_s * STEP_MS as u32 / 1_000;
                let allowed_ma = u32::from(ctl.capacity_a) * 1_000;
                car_ma = (self.car_ma[0] + gained)
                    .min(allowed_ma)
                    .min(self.car_max_ma);
            }
        } else {
            self.offered_since = None;
        }
        self.car_ma.rotate_right(1);
        self.car_ma[0] = car_ma;
        ctl.gg_ma = Some(if self.gg_lost {
            -1
        } else {
            self.car_ma[GG_LATE_STEPS] as i32
        });
        if now % self.period_ms / STEP_MS == self.phase_ms / STEP_MS {
            let value = self
                .spare_w
                .map(|w| (car_ma * 230) as i32 - w * 1_000)
                .ok_or(PayloadError::NotANumber);
            let quantity = match self.house.settings().reference {
                Reference::Grid => Quantity::GridPower,
                Reference::SolarPower => Quantity::SolarPower,
            };
            let grid = self.house.h.grid.as_mut().unwrap();
            grid.readings[quantity.index()] = Some(RawReading::live(value, now));
        }
        self.house.h.advance(STEP_MS);
    }

    fn run_with(&mut self, ms: u64, mut check: impl FnMut(&mut Fast)) {
        let end = self.house.h.now + ms;
        while self.house.h.now < end {
            self.step();
            check(self);
        }
    }

    fn starts(&self) -> usize {
        self.house.wakes(0)
    }

    /// Until the start command leaves; its time.
    fn until_start(&mut self) -> u64 {
        while self.starts() == 0 {
            assert!(self.house.h.now < 600_000, "no start");
            self.step();
        }
        self.house.first_wake(0).unwrap()
    }

    /// The time from `from` until the cap is 0.
    fn paused_after(&mut self, from: u64) -> u64 {
        while self.house.cap() > 0 {
            assert!(self.house.h.now < from + 600_000, "never pauses");
            self.step();
        }
        self.house.h.now - from
    }
}

/// The hold time after `from`, the first doubtful reading within a second of it included.
fn assert_paused(paused_ms: u64, least_ms: u64) {
    let expected = least_ms..=least_ms + 1_250;
    assert!(expected.contains(&paused_ms), "{paused_ms} ms");
}

/// Cars that draw their current at once or up to 45 s after the start, at every offset of the
/// meter.
fn each_start(hold_s: u16, spare_w: i32, mut check: impl FnMut(&mut Fast)) {
    for late_ms in [0, 3_000, 8_000, 20_000, 30_000, 45_000] {
        for ramp_ma_per_s in [1_000, 3_000, 100_000] {
            for phase_ms in [0, 250, 500, 750] {
                let mut fast = Fast {
                    late_ms,
                    ramp_ma_per_s,
                    phase_ms,
                    ..Fast::new(hold_s, spare_w)
                };
                check(&mut fast);
            }
        }
    }
}

#[test]
fn scenario_fast_meter_with_a_hold_of_0_s() {
    for spare_w in [1_450, 3_000] {
        each_start(0, spare_w, |fast| {
            fast.until_start();
            fast.run_with(HOUR_MS / 2, |fast| {
                assert!(fast.house.cap() >= 6_000, "at {}", fast.house.h.now);
            });
            assert_eq!(fast.starts(), 1);
            assert_eq!(fast.car_ma[0], spare_w as u32 / 230 * 1_000);
        });
    }
}

#[test]
fn a_hold_of_300_s_does_not_begin_at_the_start() {
    for spare_w in [1_450, 3_000] {
        each_start(300, spare_w, |fast| {
            fast.until_start();
            let slow = fast.ramp_ma_per_s <= 3_000;
            fast.run_with(300_000, |fast| {
                assert_eq!(fast.house.h.ch.solar_status().hold_until_ms, None);
                assert_eq!(fast.house.state(), State::Following);
                // A car that jumps by more than 7 A within the delay of `$GG` waits at 6 A for
                // the next rise.
                assert!(!slow || fast.house.cap() == spare_w as u32 / 230 * 1_000);
            });
        });
    }
}

/// Bought power is judged at once: only the outcome of the start is waited for.
#[test]
fn no_sun_right_after_the_start_pauses_at_once() {
    let mut fast = Fast::new(0, 3_000);
    let started = fast.until_start();
    fast.spare_w = Some(-300);
    assert!(fast.paused_after(started) <= 2_000);
    fast.run_with(120_000, |_| {});
    assert_eq!((fast.starts(), fast.house.h.ctl.state), (1, 0xFE));
}

/// Nothing exported and nothing bought: the car may take the sun, for 15 s and at 6 A.
#[test]
fn scenario_surplus_gone_without_a_purchase() {
    let mut fast = Fast::new(0, 3_000);
    fast.late_ms = 1_000_000;
    let started = fast.until_start();
    assert_eq!(fast.house.cap(), 13_000);
    fast.spare_w = Some(0);
    fast.run_with(2_000, |_| {});
    fast.run_with(10_000, |fast| assert_eq!(fast.house.cap(), 6_000));
    assert_paused(fast.paused_after(started), DOUBT_MS);
    assert_eq!(fast.house.h.status(), by_nova(PauseCause::Gate));
}

/// The hold time counts from the first of these readings, not from the end of the 15 s.
#[test]
fn a_hold_counts_from_the_first_reading_without_a_surplus() {
    let mut fast = Fast::new(300, 3_000);
    fast.late_ms = 1_000_000;
    let started = fast.until_start();
    fast.spare_w = Some(0);
    assert_paused(fast.paused_after(started), 300_000);
    // A hold time shorter than the 15 s does not end before them.
    let mut fast = Fast::new(5, 3_000);
    fast.late_ms = 1_000_000;
    let started = fast.until_start();
    fast.spare_w = Some(0);
    assert_paused(fast.paused_after(started), DOUBT_MS);
}

/// What a paused start left open does not shorten the hold of the next one.
#[test]
fn a_pause_forgets_the_start_before_it() {
    let mut fast = Fast::new(300, 1_450);
    fast.until_start();
    fast.gg_lost = true;
    fast.run_with(5_000, |_| {});
    fast.house.gate(true);
    fast.gg_lost = false;
    fast.run_with(400_000, |_| {});
    let from = fast.house.h.sent.len();
    fast.house.gate(false);
    while fast.house.first_wake(from).is_none() {
        assert!(fast.house.h.now < 900_000, "no start");
        fast.step();
    }
    let started = fast.house.h.now;
    fast.spare_w = Some(-300);
    let paused = fast.paused_after(started);
    assert!((299_000..=302_000).contains(&paused), "{paused}");
}

#[test]
fn scenario_vehicle_current_lost_after_the_start() {
    let mut fast = Fast::new(0, 1_450);
    let started = fast.until_start();
    fast.gg_lost = true;
    fast.run_with(5_000, |_| {});
    fast.run_with(9_000, |fast| assert_eq!(fast.house.cap(), 6_000));
    assert_paused(fast.paused_after(started), DOUBT_MS);
}

/// The last valid `$GG` said 16 A, then the car is full: that current proves no sun for long.
#[test]
fn scenario_vehicle_current_lost_then_the_vehicle_is_full() {
    for (hold_s, period_ms) in [(0, 1_000), (300, 1_000), (300, 10_000), (300, 60_000)] {
        for spare_w in [0, 800] {
            let mut fast = Fast::new(hold_s, 3_700);
            fast.until_start();
            fast.run_with(HOUR_MS / 6, |_| {});
            assert_eq!((fast.house.cap(), fast.car_ma[0]), (16_000, 16_000));
            fast.period_ms = period_ms;
            (fast.gg_lost, fast.car_max_ma) = (true, 0);
            fast.spare_w = Some(spare_w);
            let from = fast.house.h.now;
            let hold_ms = (u64::from(hold_s) * 1_000).max(DOUBT_MS);
            let paused = fast.paused_after(from);
            let latest = LAST_CURRENT_MS + 1_000 + period_ms + hold_ms;
            assert!((hold_ms..=latest).contains(&paused), "{paused} ms");
            fast.run_with(HOUR_MS, |fast| assert_eq!(fast.house.cap(), 0));
        }
    }
}

/// The car goes on, and only `$GG` is lost. At 6 A the grid shows the rest of the sun.
#[test]
fn scenario_vehicle_current_lost_in_full_sun() {
    for (hold_s, period_ms) in [(0, 1_000), (0, 10_000), (300, 1_000), (300, 60_000)] {
        for ramp_ma_per_s in [1_000, 100_000] {
            let mut fast = Fast {
                ramp_ma_per_s,
                ..Fast::new(hold_s, 3_700)
            };
            fast.until_start();
            fast.run_with(HOUR_MS / 6, |_| {});
            assert_eq!(fast.car_ma[0], 16_000);
            (fast.gg_lost, fast.period_ms) = (true, period_ms);
            let from = fast.house.h.sent.len();
            fast.run_with(HOUR_MS, |fast| assert!(fast.house.cap() >= 6_000));
            assert_eq!(fast.house.h.count(from, "FS"), 0);
            // The current settles instead of going up and down.
            let currents = fast.house.h.sent[from..].iter();
            let currents = currents.filter(|s| s.body.starts_with("SC")).count();
            assert!(currents <= 3, "{currents} currents");
            assert_eq!(fast.car_ma[0], 10_000);
        }
    }
}

/// The car is full, or takes less than the meter can prove, and the sun gives a little.
#[test]
fn scenario_full_vehicle_with_little_sun() {
    for hold_s in [0, 300] {
        for (car_max_ma, spare_w) in [(0, 800), (500, 800), (3_000, 500)] {
            let mut fast = Fast::new(hold_s, 1_500);
            fast.until_start();
            fast.run_with(HOUR_MS / 6, |_| {});
            fast.car_max_ma = car_max_ma;
            fast.spare_w = Some(spare_w);
            let from = fast.house.h.now;
            // `$GG` may show the car of before for 10 s, with the windows of its current.
            let hold_ms = (u64::from(hold_s) * 1_000).max(DOUBT_MS);
            assert!(fast.paused_after(from) <= hold_ms + 10_000);
            fast.run_with(HOUR_MS, |fast| assert_eq!(fast.house.cap(), 0));
            let relay = (fast.starts(), fast.house.h.count(0, "FS"));
            assert_eq!(relay.0, 1, "{relay:?} {car_max_ma} mA");
        }
    }
}

/// Doubtful and enough readings that take turns keep the 6 A, without a relay cycle. The meter
/// never shows a purchase in all that time, and the first one that it shows begins the hold.
#[test]
fn scenario_doubtful_and_enough_readings_take_turns() {
    for hold_s in [0, 300] {
        let mut fast = Fast::new(hold_s, 1_500);
        fast.car_max_ma = 0;
        fast.until_start();
        let pauses = fast.house.h.count(0, "FS");
        for _ in 0..HOUR_MS / 20_000 {
            for (spare_w, ms) in [(1_000, 14_000), (1_500, 6_000)] {
                fast.spare_w = Some(spare_w);
                fast.run_with(ms, |fast| {
                    assert_eq!(fast.house.cap(), 6_000);
                    assert_eq!(fast.car_ma[0], 0);
                });
            }
        }
        assert_eq!((fast.starts(), fast.house.h.count(0, "FS")), (1, pauses));
        // The car draws at last, with 1,000 W of sun.
        fast.spare_w = Some(1_000);
        fast.car_max_ma = 32_000;
        let from = fast.house.h.now;
        assert_paused(fast.paused_after(from), u64::from(hold_s) * 1_000);
    }
}

/// The most that one doubt can buy unseen: the car begins to draw just after the reading, and a
/// slow meter says nothing more. 6 A for 15 s.
#[test]
fn a_doubt_buys_6_a_for_15_s_at_most() {
    let mut fast = Fast::new(0, 1_500);
    fast.car_max_ma = 0;
    fast.until_start();
    fast.run_with(60_000, |_| {});
    fast.period_ms = 60_000;
    fast.phase_ms = (fast.house.h.now + 1_000) % 60_000;
    fast.spare_w = Some(0);
    fast.run_with(1_250, |_| {});
    assert_eq!(fast.house.cap(), 6_000);
    fast.car_max_ma = 32_000;
    let mut bought_mas = 0;
    fast.run_with(60_000, |fast| {
        bought_mas += u64::from(fast.car_ma[0]) * STEP_MS / 1_000;
    });
    assert_eq!((fast.house.cap(), fast.starts()), (0, 1));
    // The pause itself takes a turn.
    let most = 6_000 * (DOUBT_MS / 1_000 + 1);
    assert!((60_000..=most).contains(&bought_mas), "{bought_mas} mA s");
}

/// No verdict on the sun is open for long: every other cause acts as at any time.
#[test]
fn other_causes_act_at_once_in_a_doubt() {
    let in_doubt = || {
        let mut fast = Fast::new(0, 1_450);
        fast.until_start();
        fast.gg_lost = true;
        fast.run_with(5_000, |_| {});
        assert_eq!(
            (fast.house.cap(), fast.house.state()),
            (6_000, State::Following)
        );
        fast
    };
    let asleep = |fast: &mut Fast, cause: &str| {
        fast.run_with(1_000, |_| {});
        assert_eq!(fast.house.h.ctl.state, 0xFE, "{cause}");
    };

    let mut fast = in_doubt();
    fast.spare_w = None;
    fast.run_with(1_000, |_| {});
    asleep(&mut fast, "missing reading");

    let mut fast = in_doubt();
    *fast.house.shedding() = Shedding {
        enabled: true,
        power_limit_w: 1_000,
        rise_filter_s: 0,
        ..Shedding::DISABLED
    };
    fast.spare_w = Some(-9_000);
    fast.run_with(1_000, |_| {});
    asleep(&mut fast, "load shedding");

    let mut fast = in_doubt();
    fast.house.command(Command::Pause);
    asleep(&mut fast, "pause");

    let mut fast = in_doubt();
    fast.house.command(Command::SetMode(Mode::Off));
    asleep(&mut fast, "off");

    let mut fast = in_doubt();
    fast.house.gate(true);
    asleep(&mut fast, "gate");

    let mut fast = in_doubt();
    fast.house.settings().enabled = false;
    asleep(&mut fast, "option off");
}

/// `$GG` says nothing about the solar power for the car.
#[test]
fn the_other_reference_is_judged_at_once() {
    let mut fast = Fast::new(0, 3_000);
    fast.house.settings().reference = Reference::SolarPower;
    fast.house.h.grid.as_mut().unwrap().configured = 1 << Quantity::SolarPower.index();
    // The meter of this test sends the opposite of the spare power.
    fast.late_ms = 1_000_000;
    fast.spare_w = Some(-3_000);
    let started = fast.until_start();
    fast.spare_w = Some(-1_000);
    assert!(fast.paused_after(started) <= 2_000);
}
