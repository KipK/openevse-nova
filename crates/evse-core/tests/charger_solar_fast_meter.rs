//! A grid meter that shows the car before `$GG` does, just after a start (change
//! `m2-solar-divert`, design D4): the spare power looks gone although the car takes it.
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
const START_MAX_MS: u64 = 15_000;

/// A house whose meter reads every second, without delay.
struct Fast {
    house: House,
    /// What the panels give beyond the house, W; `None`: the meter says `unavailable`.
    spare_w: Option<i32>,
    /// The car begins to draw this long after it is offered a current, then gains so much per
    /// second.
    late_ms: u64,
    ramp_ma_per_s: u32,
    /// The part of the second at which the meter reads.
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
                car_ma = (self.car_ma[0] + gained).min(u32::from(ctl.capacity_a) * 1_000);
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
        if now % 1_000 / STEP_MS == self.phase_ms / STEP_MS {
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

/// Every car that draws its current within 15 s of the start, at every offset of the meter.
fn each_start(hold_s: u16, spare_w: i32, mut check: impl FnMut(&mut Fast)) {
    for late_ms in [0, 3_000, 8_000] {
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
            fast.run_with(1_800_000, |fast| {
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

/// Nothing exported and nothing bought: the car may take the sun, so the start decides within its
/// 15 s, at 6 A.
#[test]
fn scenario_surplus_gone_without_a_purchase() {
    let mut fast = Fast::new(0, 3_000);
    fast.late_ms = 1_000_000;
    let started = fast.until_start();
    assert_eq!(fast.house.cap(), 13_000);
    fast.spare_w = Some(0);
    fast.run_with(2_000, |_| {});
    fast.run_with(10_000, |fast| assert_eq!(fast.house.cap(), 6_000));
    let paused = fast.paused_after(started);
    assert!(
        (14_750..=START_MAX_MS + STEP_MS).contains(&paused),
        "{paused}"
    );
    assert_eq!(fast.house.h.status(), by_nova(PauseCause::Gate));
}

/// The hold time counts from the first of these readings, not from the end of the 15 s.
#[test]
fn a_hold_counts_from_the_first_reading_without_a_surplus() {
    let mut fast = Fast::new(300, 3_000);
    fast.late_ms = 1_000_000;
    let started = fast.until_start();
    fast.spare_w = Some(0);
    let paused = fast.paused_after(started);
    assert!((299_000..=302_000).contains(&paused), "{paused}");
    // A hold time shorter than the 15 s does not end before them.
    let mut fast = Fast::new(5, 3_000);
    fast.late_ms = 1_000_000;
    let started = fast.until_start();
    fast.spare_w = Some(0);
    let paused = fast.paused_after(started);
    assert!(
        (14_750..=START_MAX_MS + STEP_MS).contains(&paused),
        "{paused}"
    );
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
    let paused = fast.paused_after(started);
    assert!(
        (14_750..=START_MAX_MS + STEP_MS).contains(&paused),
        "{paused}"
    );
}

/// No verdict on the sun is open for long: every other cause acts as at any time.
#[test]
fn other_causes_act_at_once_after_a_start() {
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
