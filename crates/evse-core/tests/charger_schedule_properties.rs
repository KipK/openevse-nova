//! Mode Scheduled, the goal and Boost under random schedules, clocks, sun, commands, presses, wakes,
//! faults, lost answers, plugs and cuts, in the four modes (change `m2-schedule-boost`, group 3).
//! Every frame and every state meet the oracles of `charger_support`: who decides and the Boost that
//! runs by `charger_support::decision` (INV5, INV6, INV7, INV12), the caps at each `$SC` and each wake
//! (INV2), and no `$FE` or `$SB` during a user pause or an external stop (INV3), one whose resume was
//! cut without an answer included. INV1, INV4 and INV8 are asserted here. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::config;
use charger_support::decision::Seen;
use charger_support::house::{House, Sun};
use charger_support::week::{at, car, schedule, shed, DAY, HEAVY, NIGHT, SOME};
use evse_core::charger::{
    ChargerConfig, Command, LimitValue, Mode, Rejected, BOOST_MAX_S, BOOST_MIN_S, MIN_OFF_MS,
};
use evse_core::constraints::CapSource;
use evse_core::schedule::{Schedule, Slot, MAX_SLOTS};
use link_support::{Cause, Override};
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};
use rapi::link::Health;
use std::cell::RefCell;

const WAKE_MS: u64 = 1_000;

#[derive(Clone, Copy, Debug)]
enum Op {
    Run(u64),
    Sun(Sun),
    Cmd(Command),
    /// Core 0 stored this one.
    Schedule(Schedule),
    /// A time sample, that many seconds from what Nova holds or from the start of the case.
    Clock(i64),
    Press,
    LocalWake,
    StopByItself,
    /// A fault, ended by the controller this long after.
    Fault(u64),
    Reboot,
    /// The line is cut for this long.
    Cut(u64),
    /// The line loses about 6 in 10 of the next 60 frames.
    Noise(u32),
    /// The next frame of this kind gets no reply.
    Mute(&'static str),
    /// On a car stopped by itself, the `$FE` of a resume, or of a Boost stopped at once, gets no reply,
    /// and the `$SC` before its repeats are refused for this long.
    StartUnanswered(bool, u64),
    Plug(bool),
    /// The gate "installer configuration invalid".
    Gate(bool),
    /// Load shedding with nothing left, or off.
    Shed(bool),
    /// The installer's option.
    Solar(bool),
    /// Nova and the controller, or Nova alone, lose their power this long, and the time.
    PowerCut(u64),
    NovaOff(u64),
}

/// 4 to 14 minutes long, from 22:00 on every 12 minutes: some touch or overlap.
fn slots() -> impl Strategy<Value = Vec<Slot>> {
    proptest::collection::vec((0u16..8, 4u16..=14), 1..=MAX_SLOTS).prop_map(|list| {
        let slot = |(i, minutes)| Slot {
            days: 127,
            start_minute: (22 * 60 + i * 12) % 1440,
            end_minute: (22 * 60 + i * 12 + minutes) % 1440,
        };
        list.into_iter().map(slot).collect()
    })
}

fn any_schedule() -> impl Strategy<Value = Schedule> {
    let goal = prop_oneof![2 => Just(None), 1 => (1_000u32..6_000).prop_map(Some)];
    // A random start of half the charges, held by half their slot at most.
    let window = prop_oneof![Just(0u8), 1u8..=10];
    (slots(), any::<bool>(), goal, 0u8..20, window).prop_map(
        |(slots, sun_outside, goal_wh, off, random_start_min)| Schedule {
            enabled: off != 0,
            sun_outside,
            goal_wh,
            random_start_min,
            ..schedule(&slots)
        },
    )
}

fn mode() -> impl Strategy<Value = Mode> {
    prop_oneof![
        1 => Just(Mode::Normal),
        2 => Just(Mode::Solar),
        1 => Just(Mode::Off),
        5 => Just(Mode::Scheduled),
    ]
}

fn sun() -> impl Strategy<Value = Sun> {
    prop_oneof![2 => Just(DAY), 1 => Just(SOME), 3 => Just(NIGHT), 1 => Just(Sun::Silent)]
}

fn boost() -> impl Strategy<Value = Command> {
    let duration_s = prop_oneof![
        3 => (BOOST_MIN_S..1_500).prop_map(Some),
        1 => Just(Some(BOOST_MAX_S)),
        2 => Just(None),
    ];
    duration_s.prop_map(|duration_s| Command::Boost { duration_s })
}

/// What happens to a house without Boost nor schedule.
fn op() -> impl Strategy<Value = Op> {
    let command = prop_oneof![
        3 => mode().prop_map(Command::SetMode),
        1 => Just(Command::Pause),
        4 => Just(Command::Resume),
        1 => (6_000u32..32_000).prop_map(|limit_ma| Command::SetPermanentLimit { limit_ma }),
        1 => (1_000u32..4_000).prop_map(|wh| Command::SetSessionLimit(LimitValue::EnergyWh(wh))),
    ];
    prop_oneof![
        12 => (1_000u64..400_000).prop_map(Op::Run),
        6 => (100u64..20_000).prop_map(Op::Run),
        3 => sun().prop_map(Op::Sun),
        10 => command.prop_map(Op::Cmd),
        2 => Just(Op::Press),
        1 => Just(Op::LocalWake),
        3 => Just(Op::StopByItself),
        1 => (0u64..20_000).prop_map(Op::Fault),
        1 => Just(Op::Reboot),
        1 => (1_000u64..90_000).prop_map(Op::Cut),
        1 => prop_oneof![Just("FE"), Just("SC"), Just("GS"), Just("GG")].prop_map(Op::Mute),
        2 => prop_oneof![1 => Just(false), 2 => Just(true)].prop_map(Op::Plug),
        1 => prop_oneof![1 => Just(true), 2 => Just(false)].prop_map(Op::Gate),
        1 => prop_oneof![1 => Just(true), 2 => Just(false)].prop_map(Op::Shed),
        1 => prop_oneof![1 => Just(false), 2 => Just(true)].prop_map(Op::Solar),
        1 => (1u64..100_000).prop_map(Op::PowerCut),
        1 => (1u64..20_000).prop_map(Op::NovaOff),
    ]
}

/// What this change adds, and its worst neighbours.
fn schedule_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => boost().prop_map(Op::Cmd),
        3 => Just(Op::Cmd(Command::StopBoost)),
        3 => any_schedule().prop_map(Op::Schedule),
        2 => (-900i64..900).prop_map(Op::Clock),
        3 => (any::<bool>(), 1_000u64..30_000).prop_map(|(boost, ms)| Op::StartUnanswered(boost, ms)),
        3 => (900_000u64..1_600_000).prop_map(Op::Run),
        2 => any::<u32>().prop_map(Op::Noise),
    ]
}

/// `seed` draws the delays of the starts.
fn house(seed: u32, mode: Mode, schedule: Schedule) -> House {
    let cfg = ChargerConfig {
        installer_phases: 3,
        schedule_seed: seed,
        ..config()
    };
    let start = Some(at(0, 22, 0));
    House::with_schedule_of(cfg, car(), mode, schedule, NIGHT, start)
}

/// The answer to the command, if `op` is one.
fn run_op(house: &mut House, op: Op) -> Option<Result<(), Rejected>> {
    let now = house.h.now;
    let mut answer = None;
    match op {
        Op::Run(ms) => house.run(ms),
        Op::Sun(sun) => house.sun(sun),
        Op::Cmd(cmd) => {
            // A refusal is one of the outcomes.
            answer = Some(house.h.command(cmd).map(|_| ()));
        }
        Op::Schedule(schedule) => house.h.set_schedule(schedule),
        Op::Clock(by_s) => {
            let from = house.h.unix_now_s().unwrap_or(at(0, 22, 0));
            house.h.set_wall_clock(from.saturating_add_signed(by_s));
        }
        Op::Press => house.press(),
        Op::LocalWake => {
            house.h.ctl.wake_locally(now, Cause::Own);
            house.run(WAKE_MS);
        }
        Op::StopByItself if matches!(house.h.ctl.state, 0x01..=0x03) => {
            let at = house.h.ctl.sleep_by_itself(now, Cause::Own);
            house.h.inject(&at);
        }
        Op::StopByItself => {}
        Op::Fault(ms) if !house.h.ctl.boot_locked => {
            let at = house.h.ctl.enter_fault(now, 0x06);
            house.h.inject(&at);
            house.run(ms.max(1));
            house.h.ctl.recover_through_zero(house.h.now);
            house.run(WAKE_MS);
        }
        Op::Fault(_) => {}
        Op::Reboot => {
            // No answer is lost there: a `$SC` refused without a value (`StartUnanswered`) would leave
            // the stored maximum up to 1 s after the `$FS`, and the harness wants it lowered at once.
            house.h.ctl.clear_overrides();
            house.h.noise.clear();
            let at = house.h.ctl.boot(now, false);
            house.h.inject(&at);
        }
        Op::Cut(ms) => {
            house.h.ctl.mute = true;
            house.run(ms);
            house.h.ctl.mute = false;
        }
        Op::Noise(seed) => {
            let mut random = seed;
            let lost = core::iter::repeat_with(|| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                random >> 24 < 154
            });
            house.h.noise = lost.take(60).collect();
        }
        Op::Mute(name) => house.h.ctl.override_next(name, Override::Mute),
        Op::StartUnanswered(boost, ms) => {
            if house.h.ctl.state != 0xFE {
                let at = house.h.ctl.sleep_by_itself(now, Cause::Own);
                house.h.inject(&at);
                house.run(MIN_OFF_MS + 1_000);
            }
            house.h.ctl.override_next("FE", Override::Mute);
            let cmd = match boost {
                true => Command::Boost { duration_s: None },
                false => Command::Resume,
            };
            answer = Some(house.h.command(cmd).map(|_| ()));
            for _ in 0..200 {
                house.h.ctl.override_next("SC", Override::Nk(""));
            }
            if boost {
                house.run(500);
                house.command(Command::StopBoost);
            }
            house.run(ms);
            house.h.ctl.clear_overrides();
        }
        Op::Plug(there) => house.plug(there),
        Op::Gate(closed) => house.gate(closed),
        Op::Shed(heavy) => {
            shed(house);
            house.sun(if heavy { HEAVY } else { NIGHT });
        }
        Op::Solar(enabled) => house.settings().enabled = enabled,
        Op::PowerCut(ms) => {
            house.h.ctl.clear_overrides();
            house.h.noise.clear();
            house.power_cut(ms, 0, 0);
        }
        Op::NovaOff(ms) => {
            house.h.stored = house.h.flash.stored(now, 0, 0);
            let settings = house.h.ch.settings();
            house.h.jump(ms);
            house.h.restart_nova(settings);
        }
    }
    house.run(1);
    answer
}

/// Cases, and the runner for them. Longer by hand: `PROPTEST_CASES=20000`.
fn runner(default: u32) -> (u32, TestRunner) {
    let asked = std::env::var("PROPTEST_CASES").ok();
    let cases = asked.and_then(|n| n.parse().ok()).unwrap_or(default);
    let runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    (cases, runner)
}

fn finish<T: std::fmt::Debug>(result: Result<(), TestError<T>>) {
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
}

/// INV1: in modes Normal, Solar and Off, without a Boost, no schedule and no time change a frame, a
/// gate nor a current.
#[test]
fn a_schedule_decides_nothing_in_another_mode() {
    let other_mode = prop_oneof![Just(Mode::Normal), Just(Mode::Solar), Just(Mode::Off)];
    let clock = prop_oneof![
        2 => Just(None),
        1 => any_schedule().prop_map(|s| Some(Op::Schedule(s))),
        1 => (-900i64..900).prop_map(|s| Some(Op::Clock(s))),
        1 => Just(Some(Op::Cmd(Command::StopBoost))),
    ];
    let ops = proptest::collection::vec((op(), clock), 1..30);
    let (_, mut runner) = runner(256);
    let cases = (any::<u32>(), other_mode, any_schedule(), ops);
    let result = runner.run(&cases, |(seed, mode, s, ops)| {
        let mut without =
            House::with_schedule(car(), mode, Schedule::default(), NIGHT, Some(at(0, 22, 0)));
        let mut with = house(seed, mode, s);
        for (op, more) in ops {
            if matches!(op, Op::Cmd(Command::SetMode(Mode::Scheduled))) {
                continue;
            }
            if let Some(more) = more {
                run_op(&mut with, more);
                without.run(1);
            }
            run_op(&mut without, op);
            run_op(&mut with, op);
            if matches!(op, Op::PowerCut(_) | Op::NovaOff(_)) {
                for house in [&mut without, &mut with] {
                    house.h.set_wall_clock(at(0, 22, 0) + house.h.now / 1_000);
                }
            }
            let frames = |house: &House| {
                let sent = house.h.sent.iter();
                sent.map(|s| (s.at_ms, s.body.clone())).collect::<Vec<_>>()
            };
            prop_assert_eq!(frames(&without), frames(&with), "after {:?}", op);
            let decisions = |house: &House| {
                let s = house.h.ch.state(house.h.now);
                (
                    s.status,
                    s.permitted_ma,
                    s.binding,
                    s.closed,
                    s.requested,
                    s.resume_at_ms,
                )
            };
            prop_assert_eq!(decisions(&without), decisions(&with), "after {:?}", op);
        }
        Ok(())
    });
    finish(result);
}

/// What the sequences met, over all cases.
#[derive(Debug, Default)]
struct Met {
    held_by_a_start: usize,
    to_sun: usize,
    to_nothing: usize,
    goal_reached: usize,
    held_by_a_delay: usize,
    boost_timed_out: usize,
    boost_unplugged: usize,
    boost_paused: usize,
    boost_accepted: usize,
    boost_refused: usize,
    wakes_scheduled: usize,
    /// Steps in mode Scheduled without the time.
    time_unknown: usize,
    /// A resume was cut without an answer, and the stop was back.
    stop_back: usize,
}

impl Met {
    fn add(&mut self, seen: &Seen) {
        self.held_by_a_start += usize::from(seen.held_by_a_start > 0);
        self.to_sun += usize::from(seen.to_sun > 0);
        self.to_nothing += usize::from(seen.to_nothing > 0);
        self.goal_reached += usize::from(seen.goal_reached > 0);
        self.held_by_a_delay += usize::from(seen.held_by_a_delay > 0);
        self.boost_timed_out += usize::from(seen.boost_timed_out > 0);
        self.boost_unplugged += usize::from(seen.boost_unplugged > 0);
        self.boost_paused += usize::from(seen.boost_paused > 0);
        self.stop_back += usize::from(seen.stop_back > 0);
    }
}

/// INV4: between two answered `$FE` of a run of Nova, a pause of Nova's or a resume decision.
fn one_answer_per_decision(house: &House) -> Result<(), TestCaseError> {
    let mut last_ms = None;
    for f in &house.h.run_frames {
        let at_ms = house.h.sent[f.sent_idx].at_ms;
        if f.fs {
            last_ms = None;
        } else if f.answered {
            let resumed = |from: u64| house.h.resumes.iter().any(|r| *r >= from);
            prop_assert!(
                last_ms.is_none_or(resumed),
                "a second $FE at {at_ms} after {last_ms:?}, without a decision"
            );
            last_ms = Some(at_ms);
        }
    }
    Ok(())
}

/// One step, with INV2 and INV8.
fn step(house: &mut House, op: Op, met: &mut Met) -> Result<(), TestCaseError> {
    if matches!(op, Op::PowerCut(_) | Op::NovaOff(_)) {
        one_answer_per_decision(house)?;
    }
    let limited = house.h.ch.session_limit().is_some();
    let rev = house.h.ch.state(house.h.now).settings_rev;
    let from = house.h.sent.len();
    let answer = run_op(house, op);
    let state = house.h.ch.state(house.h.now);

    let others = state.caps.iter().filter(|c| c.source != CapSource::Solar);
    let lowest = others.filter_map(|c| c.state.value_ma()).min();
    prop_assert!(
        state.permitted_ma <= lowest.unwrap_or(0),
        "{:?}",
        state.caps
    );

    let writes = match op {
        Op::Cmd(cmd) => !matches!(
            cmd,
            Command::Boost { .. } | Command::StopBoost | Command::Pause | Command::Resume
        ),
        Op::Gate(_) | Op::PowerCut(_) | Op::NovaOff(_) => true,
        _ => false,
    };
    prop_assert!(writes || limited || state.settings_rev == rev, "{op:?}");
    if state.settings.mode == Mode::Scheduled {
        met.wakes_scheduled += house.wakes(from);
        met.time_unknown += usize::from(house.h.unix_now_s().is_none());
    }
    if let (Op::Cmd(Command::Boost { .. }), Some(answer)) = (op, answer) {
        met.boost_accepted += usize::from(answer.is_ok());
        met.boost_refused += usize::from(answer.is_err());
    }
    Ok(())
}

#[test]
fn any_sequence() {
    let ops = proptest::collection::vec(prop_oneof![3 => op(), 2 => schedule_op()], 5..60);
    let (cases, mut runner) = runner(1_000);
    let met = RefCell::new(Met::default());
    let drawn = (any::<u32>(), mode(), any_schedule(), ops);
    let result = runner.run(&drawn, |(seed, mode, s, ops)| {
        let mut house = house(seed, mode, s);
        let met = &mut *met.borrow_mut();
        for op in ops {
            step(&mut house, op, met)?;
        }
        // Whatever the line lost, it is good again, and the charge that must stop does.
        house.h.ctl.clear_overrides();
        house.h.noise.clear();
        house.run(30_000);
        prop_assert_eq!(house.h.health(), Health::Up);
        one_answer_per_decision(&house)?;
        met.add(&house.h.decision.seen);
        Ok(())
    });
    finish(result);
    let met = met.into_inner();
    eprintln!("{cases} cases: {met:?}");
    let floors = [
        ("held by a start", met.held_by_a_start, 0.02),
        ("to the sun", met.to_sun, 0.05),
        ("to nothing", met.to_nothing, 0.1),
        ("goal reached", met.goal_reached, 0.02),
        ("held by a delay", met.held_by_a_delay, 0.1),
        ("Boost timed out", met.boost_timed_out, 0.05),
        ("Boost unplugged", met.boost_unplugged, 0.02),
        ("Boost paused", met.boost_paused, 0.02),
        ("Boost accepted", met.boost_accepted, 0.5),
        ("Boost refused", met.boost_refused, 0.2),
        ("wakes in mode Scheduled", met.wakes_scheduled, 0.5),
        ("time unknown", met.time_unknown, 0.1),
        ("stop back", met.stop_back, 0.01),
    ];
    for (what, n, min) in floors {
        assert!(n as f64 > min * f64::from(cases), "{what}: {n} of {cases}");
    }
}
