//! Solar charging on the charger under random sun, meters, commands, wakes and faults (change
//! `m2-solar-divert`): INV4 to INV7, INV11, INV13, INV15 and INV16 (task 3.3 and 3.4). The oracle
//! knows the readings given, what the car drew and the commands, not the state of the cap.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::cell::RefCell;

use charger_support::config;
use charger_support::house::{controller, option_on, House, Sun};
use evse_core::charger::{Command, Mode};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Settings;
use link_support::{Cause, Override};
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};

const DELAY_MS: u64 = Shedding::DISABLED.refresh_delay_s as u64 * 1_000;
/// The longest step of [`House::run_with`].
const STEP_MS: u64 = 500;
const START_MAX_MS: u64 = 15_000;
const DOUBT_MS: u64 = 15_000;
const GG_PERIOD_MS: u64 = 1_000;
/// For how long the current of before may still count.
const FOLLOW_MS: u64 = 15_000;

#[derive(Clone, Copy, Debug)]
enum Op {
    Run(u64),
    Sun(Sun, u64),
    Cmd(Command),
    Press,
    LocalWake,
    ConsoleWake,
    /// A fault, ended by the controller this long after.
    Fault(u64),
    /// No pilot is read for this long: a wake stays in 0x00.
    Stuck(u64),
    Reboot,
    /// The next frames of this kind get no reply.
    Mute(&'static str, u8),
    /// The car takes what it is offered, or is full.
    Car(bool),
    Accepted(u32),
    Hold(u16),
    Phases(u8),
    PowerLimit(Option<u32>),
    Restart,
}

fn sun() -> impl Strategy<Value = Sun> {
    prop_oneof![
        5 => (1_400i32..5_000).prop_map(Sun::Spare),
        4 => (-2_000i32..1_379).prop_map(Sun::Spare),
        1 => Just(Sun::Bad),
        1 => Just(Sun::Silent),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let mode = prop_oneof![4 => Just(Mode::Solar), 1 => Just(Mode::Off), 1 => Just(Mode::Normal)];
    prop_oneof![
        8 => (sun(), 1_000u64..250_000).prop_map(|(sun, ms)| Op::Sun(sun, ms)),
        4 => (1_000u64..60_000).prop_map(Op::Run),
        2 => mode.prop_map(|m| Op::Cmd(Command::SetMode(m))),
        2 => prop_oneof![Just(Command::Pause), Just(Command::Resume), Just(Command::Resume)].prop_map(Op::Cmd),
        1 => (6_000u32..32_000).prop_map(|limit_ma| Op::Cmd(Command::SetPermanentLimit { limit_ma })),
        1 => Just(Op::Press),
        2 => Just(Op::LocalWake),
        1 => Just(Op::ConsoleWake),
        1 => (0u64..20_000).prop_map(Op::Fault),
        1 => (0u64..40_000).prop_map(Op::Stuck),
        1 => Just(Op::Reboot),
        2 => (prop_oneof![Just("FE"), Just("SC"), Just("GS"), Just("FS")], 1u8..3).prop_map(|(n, k)| Op::Mute(n, k)),
        1 => any::<bool>().prop_map(Op::Car),
        1 => (0u32..2_000).prop_map(Op::Accepted),
        1 => prop_oneof![Just(0u16), 0u16..600].prop_map(Op::Hold),
        1 => prop_oneof![Just(1u8), Just(3u8)].prop_map(Op::Phases),
        1 => proptest::option::of(2_000u32..12_000).prop_map(Op::PowerLimit),
        1 => Just(Op::Restart),
    ]
}

/// The car stops just as a rise is due: the rise that 60 s allowed still comes, nothing more.
#[test]
fn a_car_that_stops_as_the_current_rises() {
    let ops = [
        Op::Accepted(1_361),
        Op::PowerLimit(None),
        Op::Fault(10_313),
        Op::Sun(Sun::Spare(1_400), 144_684),
        Op::Reboot,
        Op::Sun(Sun::Spare(3_680), 213_998),
        Op::Car(false),
        Op::Sun(Sun::Spare(1_400), 1_000),
    ];
    if let Err(e) = run_ops(1_000, 0, &ops) {
        panic!("{e}");
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Reached {
    starts: usize,
    holds: usize,
    paused_by_hold: usize,
    wakes_at_night: usize,
    resumed_without_sun: usize,
}

/// What the oracle follows from step to step.
struct Oracle {
    /// The last time something else than the sun allowed no proof: a restart, another mode, a
    /// change of what the targets are computed with.
    unproven_until: u64,
    basis: (u32, u8),
    cap: Option<u32>,
    sent: usize,
    /// The first reading that was certainly not enough, or the moment a reading was missing.
    bad_since: Option<u64>,
    /// The first reading that was not enough but bought nothing, since the last that may have been
    /// enough.
    doubt_since: Option<u64>,
    /// The end of the last doubt that no enough reading ended.
    doubt_ended: u64,
    /// The first reading since that may have been enough.
    good_since: Option<u64>,
    longest_hold_ms: u64,
    judged: usize,
    /// The readings before this one were of a charger with another phase count.
    other_phases: usize,
    /// The first `$FE` or `$SB` since the cap was last 0.
    woken_at: Option<u64>,
    asleep_since: Option<u64>,
    open_since: Option<u64>,
    reached: Reached,
}

impl Oracle {
    fn new(house: &House) -> Oracle {
        Oracle {
            unproven_until: house.h.now,
            basis: (0, 0),
            cap: None,
            sent: 0,
            bad_since: None,
            doubt_since: None,
            doubt_ended: 0,
            good_since: None,
            longest_hold_ms: 0,
            judged: 0,
            other_phases: 0,
            woken_at: None,
            asleep_since: None,
            open_since: None,
            reached: Reached::default(),
        }
    }

    /// mA that the sun alone, or 6 A with the accepted power, allows a car that draws nothing.
    fn target(&self, spare_w: i32) -> i64 {
        let (accepted_w, phases) = self.basis;
        let ma = |w: i64| w * 1_000 / 230 / i64::from(phases);
        let spare_w = i64::from(spare_w);
        ma(spare_w).max(ma(spare_w + i64::from(accepted_w)).min(6_000))
    }

    /// Every reading since `from`, and the one before, allowed 6 A, and none was missing at `until`.
    fn sunny_since(&self, house: &House, from: u64, until: u64) -> bool {
        let first = house.readings.iter().rposition(|r| r.0 <= from);
        let Some(first) = first else { return false };
        let mut newest = None;
        for &(at, spare) in &house.readings[first..] {
            if newest.is_some_and(|n| at - n > DELAY_MS) {
                return false;
            }
            newest = Some(at);
            // The one before may be a low one that `from` is just past.
            let enough = spare.is_some_and(|w| self.target(w) >= 6_000);
            if !enough && at > from {
                return false;
            }
        }
        newest.is_some_and(|n| until.saturating_sub(n) <= DELAY_MS)
    }

    fn end_doubt(&mut self, at: u64) {
        if let Some(since) = self.doubt_since.take() {
            self.bad_since.get_or_insert(since);
            self.doubt_ended = at.min(since + DOUBT_MS);
        }
    }

    fn step(&mut self, house: &House) -> Result<(), TestCaseError> {
        let now = house.h.now;
        let s = house.h.ch.state(now);
        let settings = house.h.grid.as_ref().unwrap().solar;
        let cap = house.h.solar_cap_ma();
        prop_assert_eq!(cap.is_some(), s.settings.mode == Mode::Solar);
        for other in s.caps.iter().filter_map(|c| c.state.value_ma()) {
            // INV7.
            prop_assert!(s.permitted_ma <= other);
        }
        let basis = (settings.accepted_w, house.h.ch.config().installer_phases);
        let changed = basis != self.basis;
        if basis.1 != self.basis.1 {
            self.other_phases = house.readings.len();
        }
        self.basis = basis;
        if changed || cap.is_none() {
            self.unproven_until = now;
        }
        if changed || cap.is_none() {
            // The newest reading is judged again, by the new settings or the new mode.
            let newest = house.readings.len().saturating_sub(1);
            self.judged = newest.max(self.other_phases);
            // One of another phase count may be enough by the new one.
            self.good_since = (self.judged > newest).then_some(now);
            if self.good_since.is_some() {
                self.doubt_since = None;
            }
        }
        if cap.is_none() {
            self.bad_since = None;
            self.doubt_since = None;
        }
        let first_wake = house.h.sent[self.sent..]
            .iter()
            .find(|f| matches!(f.body.as_str(), "FE" | "SB"));

        // The readings of this step.
        let mut low = false;
        for &(at, spare) in &house.readings[self.judged..] {
            let drew_ma = house
                .car
                .iter()
                .rev()
                .find(|c| c.0 <= at)
                .map_or(0, |c| c.1);
            let recent = house.car.iter().rev().take_while(|c| c.0 + FOLLOW_MS >= at);
            let highest_ma = recent.map(|c| c.1).max().unwrap_or(drew_ma);
            // Any current of the last seconds may be taken for the one in the reading.
            let certainly_not = spare.is_none_or(|w| {
                let sun_ma = self.target(w);
                let phases = i64::from(basis.1);
                let extra_w = i64::from(highest_ma - drew_ma) * 230 * phases / 1_000;
                let may_be = i64::from(w) + extra_w;
                sun_ma < 6_000 && self.target(may_be as i32) < 6_000
            });
            low = certainly_not;
            let bought_mw = |w| {
                let car_mw = i64::from(drew_ma) * 230 * i64::from(basis.1);
                car_mw - i64::from(w) * 1_000
            };
            let buys = spare.is_none_or(|w| bought_mw(w) > i64::from(basis.0) * 1_000);
            if certainly_not {
                self.doubt_since.get_or_insert(at.max(self.unproven_until));
                self.good_since = None;
                if buys {
                    self.end_doubt(at);
                }
            } else {
                self.doubt_since = None;
                let since = *self.good_since.get_or_insert(at);
                if at + STEP_MS - since >= 60_000 {
                    self.bad_since = None;
                }
            }
        }
        self.judged = house.readings.len();
        if self.doubt_since.is_some_and(|at| now >= at + DOUBT_MS) {
            self.end_doubt(now);
        }
        // INV17, and the fall to 6 A of any other low reading.
        prop_assert!(!low || cap.is_none_or(|ma| ma <= 6_000), "{cap:?} at {now}");
        let newest = house.readings.last().filter(|r| r.1.is_some()).map(|r| r.0);
        let live = newest.is_some_and(|at| now - at <= DELAY_MS);
        if !live {
            self.doubt_since.get_or_insert(now);
            self.end_doubt(now);
            self.good_since = None;
        }

        let first_pause = house.h.index_of(self.sent, "FS");
        let paused_first = first_pause.is_some_and(|fs| {
            let wake = ["FE", "SB"].map(|f| house.h.index_of(self.sent, f));
            wake.into_iter().flatten().all(|wake| fs < wake)
        });
        // A pause ends the start before it.
        if paused_first {
            self.woken_at = None;
        }
        // Nova's own wakes in this step.
        if let Some(wake) = first_wake.filter(|_| cap.is_some()) {
            if self.woken_at.is_none() {
                // INV15.
                let from = wake.at_ms.saturating_sub(60_000);
                prop_assert!(
                    self.sunny_since(house, from, wake.at_ms),
                    "{} at {}",
                    wake.body,
                    wake.at_ms
                );
                prop_assert!(
                    self.unproven_until <= from + STEP_MS,
                    "unproven {} at {}",
                    wake.body,
                    wake.at_ms
                );
                self.woken_at = Some(wake.at_ms);
                self.reached.starts += 1;
            }
        }
        if first_pause.is_some() && !paused_first {
            self.woken_at = None;
        }
        // INV9: only a decision taken since the gates opened spares the dwell.
        let open = s.closed.is_empty();
        if let Some(wake) = first_wake {
            let since = self.open_since.unwrap_or(now);
            let decided = house.h.resumes.iter().any(|r| *r + STEP_MS >= since);
            prop_assert!(
                decided
                    || wake.at_ms + STEP_MS >= since + 30_000
                    || !matches!(wake.body.as_str(), "FE"),
                "{} at {}, open since {since}",
                wake.body,
                wake.at_ms
            );
        }
        self.open_since = if open {
            self.open_since.or(Some(now))
        } else {
            None
        };
        self.sent = house.h.sent.len();

        let asleep = matches!(house.h.ctl.state, 0x00 | 0xFE);
        self.asleep_since = if asleep {
            self.asleep_since.or(Some(now))
        } else {
            None
        };

        if let Some(cap) = cap {
            prop_assert!(settings.enabled || cap == 0);
            if cap > 0 && self.cap == Some(0) {
                // INV5, INV13 and INV16.
                let from = now.saturating_sub(60_000);
                prop_assert!(self.sunny_since(house, from, now), "opened at {now}");
                prop_assert!(self.unproven_until <= from + STEP_MS, "opened at {now}");
                self.bad_since = None;
                self.doubt_since = None;
            }
            if cap > 6_000 && self.cap.is_some_and(|before| before < cap) {
                // `$GG` still shows a car that stopped a moment ago.
                let cars = house.car.iter().rev();
                let shown = cars.take_while(|c| c.0 + GG_PERIOD_MS + STEP_MS >= now);
                let (least, most) = shown.fold((u32::MAX, 0), |(least, most), c| {
                    (least.min(c.1), most.max(c.1))
                });
                let gone_w = most.saturating_sub(least) * 230 * u32::from(basis.1) / 1_000;
                let highest = house
                    .readings
                    .last()
                    .and_then(|r| r.1)
                    .map_or(0, |w| self.target(w + gone_w as i32));
                prop_assert!(
                    live && i64::from(cap) <= highest,
                    "{cap} mA at {now}, {highest} mA of sun"
                );
            }
            // A turn comes each second at least.
            if !newest.is_some_and(|at| now - at <= DELAY_MS + 1_000) {
                // INV4.
                prop_assert!(cap <= 6_000, "{cap} mA without a reading at {now}");
                let started = self.woken_at.is_some_and(|at| now - at <= START_MAX_MS);
                let long_asleep = self.asleep_since.is_some_and(|at| now - at > 6_000);
                prop_assert!(
                    cap == 0 || started || !long_asleep,
                    "{cap} mA asleep at {now}"
                );
            }
            if cap == 0 {
                self.woken_at = None;
                if matches!(self.cap, Some(6_000))
                    && self.bad_since.is_some_and(|at| now - at > 1_000)
                {
                    self.reached.paused_by_hold += 1;
                }
            }
            // INV6.
            let hold_ms = u64::from(settings.hold_s) * 1_000;
            if let Some(since) = self.bad_since {
                self.longest_hold_ms = self.longest_hold_ms.max(hold_ms);
                let start_ends = self.woken_at.map_or(0, |at| at + START_MAX_MS);
                let until = (since + self.longest_hold_ms).max(start_ends);
                let until = until.max(self.doubt_ended) + STEP_MS;
                prop_assert!(
                    cap == 0 || now <= until,
                    "{cap} mA at {now}, no sun since {since}, until {until}"
                );
                self.reached.holds += usize::from(cap == 6_000);
            } else {
                self.longest_hold_ms = hold_ms;
            }
        } else {
            // A start of mode Normal goes on in mode Solar.
            self.woken_at = first_wake.map(|w| w.at_ms).or(self.woken_at);
        }
        self.cap = cap;
        Ok(())
    }
}

fn run_ops(period_ms: u64, hold_s: u16, ops: &[Op]) -> Result<Reached, TestCaseError> {
    let settings = Settings {
        hold_s,
        ..option_on()
    };
    let mut house = House::with(
        config(),
        settings,
        Mode::Solar,
        Sun::Spare(2_500),
        controller(),
    );
    house.period_ms = period_ms;
    house.start();
    let mut oracle = Oracle::new(&house);
    let mut result = Ok(());
    let mut run = |house: &mut House, oracle: &mut Oracle, ms: u64| {
        house.run_with(ms, |house| {
            if result.is_ok() {
                result = oracle.step(house);
            }
        });
        result.clone()
    };
    run(&mut house, &mut oracle, 150_000)?;
    for &op in ops {
        match op {
            Op::Run(ms) => run(&mut house, &mut oracle, ms)?,
            Op::Sun(sun, ms) => {
                house.sun = sun;
                run(&mut house, &mut oracle, ms)?;
            }
            Op::Cmd(cmd) => {
                let accepted = house.h.command(cmd).is_ok();
                if accepted && cmd == Command::Resume && house.h.waits_for_sun() {
                    oracle.reached.resumed_without_sun += 1;
                }
            }
            Op::Press => {
                let bytes = house.h.ctl.press_button(house.h.now, false);
                house.h.inject(&bytes);
            }
            Op::LocalWake => {
                if house.h.ctl.wake_locally(house.h.now, Cause::Own)
                    && house.h.solar_cap_ma() == Some(0)
                {
                    oracle.reached.wakes_at_night += 1;
                }
            }
            Op::ConsoleWake => {
                let _ = house.h.console("$FE");
            }
            Op::Fault(ms) => {
                if matches!(house.h.ctl.state, 0x01..=0x03 | 0xFE) && !house.h.ctl.boot_locked {
                    let at = house.h.ctl.enter_fault(house.h.now, 0x06);
                    house.h.inject(&at);
                    run(&mut house, &mut oracle, ms)?;
                    house.h.ctl.recover_through_zero(house.h.now);
                }
            }
            Op::Stuck(ms) => {
                let awake_state = house.h.ctl.awake_state;
                house.h.ctl.awake_state = 0x00;
                run(&mut house, &mut oracle, ms)?;
                house.h.ctl.awake_state = awake_state;
                if house.h.ctl.state == 0x00 && !house.h.ctl.boot_locked {
                    // The pilot is read at last.
                    house.h.ctl.state = 0xFF;
                    house.h.ctl.wake_locally(house.h.now, Cause::Own);
                }
            }
            Op::Reboot => {
                // The harness wants the correction after the re-send at once.
                house.h.ctl.clear_overrides();
                // It ends a start too.
                oracle.woken_at = None;
                let bytes = house.h.ctl.boot(house.h.now, false);
                house.h.inject(&bytes);
            }
            Op::Mute(name, n) => {
                for _ in 0..n {
                    house.h.ctl.override_next(name, Override::Mute);
                }
            }
            Op::Car(takes) => house.car_max_ma = if takes { 32_000 } else { 0 },
            Op::Accepted(w) => house.settings().accepted_w = w,
            Op::Hold(s) => house.settings().hold_s = s,
            Op::Phases(phases) => {
                let max_ma = house.h.installer_max_ma;
                house.h.set_installer(max_ma, phases);
            }
            Op::PowerLimit(limit_w) => {
                *house.shedding() = Shedding {
                    enabled: limit_w.is_some(),
                    power_limit_w: limit_w.unwrap_or(0),
                    rise_filter_s: 0,
                    ..Shedding::DISABLED
                }
            }
            Op::Restart => {
                let settings = house.h.ch.settings();
                house.h.restart_nova(settings);
                oracle.unproven_until = house.h.now;
                oracle.sent = house.h.sent.len();
                oracle.cap = None;
                oracle.woken_at = None;
                oracle.open_since = None;
            }
        }
        run(&mut house, &mut oracle, 1)?;
    }
    Ok(oracle.reached)
}

fn cases(least: u32) -> u32 {
    let asked = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|n| n.parse().ok());
    asked.unwrap_or(least)
}

/// Longer by hand: `PROPTEST_CASES=20000`.
#[test]
fn property_only_steady_sun_starts_and_no_sun_ends_with_the_hold() {
    let cases = cases(400);
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    let sum = RefCell::new(Reached::default());
    let period_ms = prop_oneof![Just(1_000u64), Just(10_000), 1_000u64..120_000];
    let hold_s = prop_oneof![Just(0u16), Just(300), 0u16..600];
    let strategy = (period_ms, hold_s, prop::collection::vec(op(), 5..40));
    let result = runner.run(&strategy, |(period_ms, hold_s, ops)| {
        let r = run_ops(period_ms, hold_s, &ops)?;
        let mut sum = sum.borrow_mut();
        sum.starts += r.starts;
        sum.holds += r.holds;
        sum.paused_by_hold += r.paused_by_hold;
        sum.wakes_at_night += r.wakes_at_night;
        sum.resumed_without_sun += r.resumed_without_sun;
        Ok(())
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    let r = sum.into_inner();
    eprintln!("{cases} cases: {r:?}");
    let n = cases as usize;
    assert!(r.starts > n / 2, "{r:?}");
    assert!(r.holds > n && r.paused_by_hold > n / 10, "{r:?}");
    assert!(
        r.wakes_at_night > n / 10 && r.resumed_without_sun > n / 20,
        "{r:?}"
    );
}
