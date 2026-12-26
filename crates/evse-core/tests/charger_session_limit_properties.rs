//! Session limits under random sun, commands, presses, wakes, faults, plugs and cuts, in the three
//! modes (change `m2-session-limits`, group 1): INV1, INV2, INV4, INV5, INV9. Every frame and every
//! state also meet the oracles of `charger_support`: `charger_support::limit` follows the limit, and
//! no `$FE` or `$SB` leaves while it is reached, nor during a user pause or an external stop, but
//! the release of the boot lock (`charger_support::unlock`), which wakes nothing. INV3 with restarts of
//! Nova, from copies of the limit and of the meter as old as they may be. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::crash::Blind;
use charger_support::flash::{LIMIT_AGE_MS, METER_AGE_MS};
use charger_support::house::{controller, option_on, House, Sun};
use charger_support::limit::Restarts;
use charger_support::{by_nova, config};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, LimitValue, Mode, PauseCause,
    PausedBy, Rejected,
};
use link_support::{without_boot_notice, Override};
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};
use std::cell::RefCell;

/// Nova has read a wake that it did not ask for: one lost on a cut line is not judged by the oracle
/// of the minimum off time (`charger_invariants`).
const WAKE_MS: u64 = 1_000;

#[derive(Clone, Copy, Debug)]
enum Op {
    Run(u64),
    Sun(Sun),
    Cmd(Command),
    Press,
    LocalWake,
    StopByItself,
    /// A fault, ended by the controller this long after.
    Fault(u64),
    Reboot,
    /// A boot that lasts, its first and last notices read or lost. The last one was that long
    /// before, if given: the release of the boot lock may be due by then.
    SlowBoot {
        last_ms: Option<u64>,
        ms: u64,
        notified: bool,
    },
    /// Core 0's factory reset latch, held this long.
    ResetHold(u64),
    /// The line is cut for this long.
    Cut(u64),
    /// The next frame of this kind gets no reply. Not `$FS`: a stop of its own right after would be
    /// taken for Nova's (D5 "Attribution"), which the oracle knows on a cut line only.
    Mute(&'static str),
    Plug(bool),
    /// The gate "installer configuration invalid".
    Gate(bool),
}

fn mode() -> impl Strategy<Value = Mode> {
    prop_oneof![3 => Just(Mode::Normal), 3 => Just(Mode::Solar), 1 => Just(Mode::Off)]
}

fn sun() -> impl Strategy<Value = Sun> {
    prop_oneof![4 => Just(Sun::Spare(25_000)), 2 => Just(Sun::Spare(-300)), 1 => Just(Sun::Silent)]
}

fn slow_boot() -> impl Strategy<Value = Op> {
    let last_ms = prop_oneof![1 => Just(None), 2 => (1u64..12_000).prop_map(Some)];
    (last_ms, 1u64..12_000, any::<bool>()).prop_map(|(last_ms, ms, notified)| Op::SlowBoot {
        last_ms,
        ms,
        notified,
    })
}

/// Everything but the commands of the session limit.
fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        10 => (1_000u64..400_000).prop_map(Op::Run),
        2 => sun().prop_map(Op::Sun),
        2 => mode().prop_map(|m| Op::Cmd(Command::SetMode(m))),
        1 => Just(Op::Cmd(Command::Pause)),
        4 => Just(Op::Cmd(Command::Resume)),
        1 => (6_000u32..32_000).prop_map(|limit_ma| Op::Cmd(Command::SetPermanentLimit { limit_ma })),
        2 => Just(Op::Press),
        1 => Just(Op::LocalWake),
        1 => Just(Op::StopByItself),
        1 => (0u64..20_000).prop_map(Op::Fault),
        1 => Just(Op::Reboot),
        1 => slow_boot(),
        1 => (1u64..20_000).prop_map(Op::ResetHold),
        1 => (1_000u64..90_000).prop_map(Op::Cut),
        1 => prop_oneof![Just("FE"), Just("SC"), Just("GS"), Just("GG")].prop_map(Op::Mute),
        2 => prop_oneof![1 => Just(false), 2 => Just(true)].prop_map(Op::Plug),
        1 => prop_oneof![1 => Just(true), 2 => Just(false)].prop_map(Op::Gate),
    ]
}

/// 32 A on three phases, 22 kW: 1 kWh in 163 s.
fn house(mode: Mode) -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    let mut house = House::with(cfg, option_on(), mode, Sun::Spare(25_000), ctl);
    house.start();
    house.run(5_000);
    house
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
        Op::Press => house.press(),
        Op::LocalWake => {
            house.h.ctl.wake_locally(now, link_support::Cause::Own);
            house.run(WAKE_MS);
        }
        Op::StopByItself if matches!(house.h.ctl.state, 0x01..=0x03) => {
            let at = house.h.ctl.sleep_by_itself(now, link_support::Cause::Own);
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
            // The harness wants the correction after the re-send at once.
            house.h.ctl.clear_overrides();
            let at = house.h.ctl.boot(now, false);
            house.h.inject(&at);
        }
        Op::SlowBoot {
            last_ms,
            ms,
            notified,
        } => {
            house.h.ctl.clear_overrides();
            if let Some(last_ms) = last_ms {
                let at = house.h.ctl.boot(now, false);
                house.h.inject(&at);
                house.run(last_ms);
            }
            let now = house.h.now;
            house.h.ctl.power_on(now);
            if notified {
                let at = house.h.ctl.boot_report();
                house.h.inject(&at);
            }
            house.run(ms);
            let boot = house.h.ctl.finish_boot(house.h.now, false);
            let read = if notified {
                boot
            } else {
                without_boot_notice(&boot)
            };
            house.h.inject(&read);
        }
        Op::ResetHold(ms) => {
            house.h.hold_local_resume(true);
            house.run(ms);
            house.h.hold_local_resume(false);
        }
        Op::Cut(ms) => {
            house.h.ctl.mute = true;
            house.run(ms);
            house.h.ctl.mute = false;
        }
        Op::Mute(name) => house.h.ctl.override_next(name, Override::Mute),
        Op::Plug(there) => house.plug(there),
        Op::Gate(closed) => house.gate(closed),
    }
    house.run(1);
    answer
}

/// A session limit command between the others, that no sequence reaches.
fn limit_out_of_reach() -> impl Strategy<Value = Option<Command>> {
    prop_oneof![
        3 => Just(None),
        1 => Just(Some(Command::SetSessionLimit(LimitValue::DurationS(86_400)))),
        1 => Just(Some(Command::SetSessionLimit(LimitValue::EnergyWh(200_000)))),
        1 => Just(Some(Command::ClearSessionLimit)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// INV1: a limit that is not reached changes nothing, not a frame, a gate nor a current.
    #[test]
    fn a_limit_that_only_counts_decides_nothing(
        mode in mode(),
        ops in proptest::collection::vec((op(), limit_out_of_reach()), 1..30),
    ) {
        let (mut without, mut with) = (house(mode), house(mode));
        for (op, limit) in ops {
            if let Some(cmd) = limit {
                with.command(cmd);
            }
            run_op(&mut without, op);
            run_op(&mut with, op);
            let frames = |house: &House| {
                let sent = house.h.sent.iter();
                sent.map(|s| (s.at_ms, s.body.clone())).collect::<Vec<_>>()
            };
            prop_assert_eq!(frames(&without), frames(&with), "after {:?}", op);
            let decisions = |house: &House| {
                let s = house.h.ch.state(house.h.now);
                (s.status, s.permitted_ma, s.binding, s.closed, s.requested, s.resume_at_ms)
            };
            prop_assert_eq!(decisions(&without), decisions(&with), "after {:?}", op);
        }
        prop_assert!(!with.h.crossed_a_reset);
    }
}

/// Reached within a few steps of a charge.
fn small_limit() -> impl Strategy<Value = Op> {
    let value = prop_oneof![
        (300u32..900).prop_map(LimitValue::DurationS),
        (1_000u32..4_000).prop_map(LimitValue::EnergyWh),
    ];
    value.prop_map(|value| Op::Cmd(Command::SetSessionLimit(value)))
}

/// What the sequences met, over all cases.
#[derive(Debug, Default)]
struct Met {
    reached_normal: u32,
    reached_solar: u32,
    ended_by_command: u32,
    ended_by_press: u32,
    ended_by_leaving_off: u32,
    command_refused: u32,
    press_refused: u32,
    off_while_reached: u32,
    /// A limit set, replaced or removed during a user pause, during an external stop.
    during_user_pause: u32,
    during_external_stop: u32,
    /// The boot lock released under a reached limit, by the lack of sun alone.
    unlocked_reached: u32,
    unlocked_by_sun: u32,
}

fn held_by(house: &House) -> Option<PausedBy> {
    match house.h.status() {
        ChargeStatus::Paused {
            by: by @ (PausedBy::External | PausedBy::Nova(PauseCause::UserPause)),
        } => Some(by),
        _ => None,
    }
}

fn reached(house: &House) -> bool {
    house.h.ch.session_limit().is_some_and(|v| v.limit.reached)
}

/// A limit that was reached before this step still is, but if the car left in it: the answer to the
/// `$SC` of a new mode may be the second reading without a vehicle, which ends the limit. Whether it
/// still is.
fn still_reached(house: &House) -> Result<bool, TestCaseError> {
    let gone = house.h.ch.state(house.h.now).energy.presence == Some(false);
    prop_assert!(!gone || house.h.ctl.awake_state == 0x01, "the car is there");
    prop_assert_eq!(reached(house), !gone);
    Ok(!gone)
}

/// One step, with what INV4 and INV5 say of it.
fn step(house: &mut House, op: Op, met: &mut Met) -> Result<(), TestCaseError> {
    let before = reached(house);
    let times = house.h.limit.times_reached;
    let was_off = house.h.mode_off;
    let held = held_by(house);
    let events = house.h.events.len();
    let unlocks = house.h.unlocks.len();
    let answer = run_op(house, op);
    let after = reached(house);

    let unlocks = (house.h.unlocks.len() - unlocks) as u32;
    if after {
        met.unlocked_reached += unlocks;
    } else {
        met.unlocked_by_sun += unlocks;
    }
    let times = (house.h.limit.times_reached - times) as u32;
    match house.h.ch.settings().mode {
        Mode::Normal => met.reached_normal += times,
        Mode::Solar => met.reached_solar += times,
        Mode::Off | Mode::Scheduled => {}
    }
    let (Op::Cmd(cmd), Some(answer)) = (op, answer) else {
        if before && matches!(op, Op::Press) {
            // The press is read within a second.
            house.run(1_000);
            for event in &house.h.events[events..] {
                let EventKind::Button { action, .. } = event.kind else {
                    continue;
                };
                match action {
                    ButtonAction::Resumed => {
                        prop_assert_eq!(house.h.ch.session_limit(), None);
                        met.ended_by_press += 1;
                    }
                    ButtonAction::ResumeRefused(_) | ButtonAction::ResumeRefusedTooSoon => {
                        met.press_refused += u32::from(still_reached(house)?);
                    }
                    _ => {}
                }
            }
        }
        return Ok(());
    };
    match cmd {
        Command::Resume if before && answer.is_ok() => {
            prop_assert_eq!(house.h.ch.session_limit(), None);
            met.ended_by_command += 1;
        }
        Command::Resume if before => {
            met.command_refused += u32::from(still_reached(house)?);
        }
        Command::SetMode(Mode::Normal | Mode::Solar) if before && was_off => {
            prop_assert_eq!(house.h.ch.session_limit(), None);
            met.ended_by_leaving_off += 1;
        }
        Command::SetMode(mode) if before => {
            let still = still_reached(house)?;
            met.off_while_reached += u32::from(still && mode == Mode::Off);
        }
        Command::SetSessionLimit(_) | Command::ClearSessionLimit => {
            prop_assert_eq!(answer, Ok(()));
            prop_assert!(!after);
            let Some(by) = held else { return Ok(()) };
            prop_assert_eq!(held_by(house), Some(by));
            match by {
                PausedBy::External => met.during_external_stop += 1,
                PausedBy::Nova(_) => met.during_user_pause += 1,
            }
        }
        _ => {}
    }
    Ok(())
}

/// INV2: no wake while the limit is reached. INV4: an accepted resume of a reached limit
/// leaves none, a refused one leaves it reached. INV5: a limit set, reached, replaced, removed or
/// ended by an unplug never ends a user pause or an external stop. Longer by hand:
/// `PROPTEST_CASES=20000`.
#[test]
fn a_reached_limit_holds_until_a_resume_and_ends_nothing_else() {
    let ops = proptest::collection::vec(
        prop_oneof![
            20 => op(),
            // A charge that goes on, a resume, a reboot, and mode Off for a while: more often than
            // for INV1.
            8 => (100_000u64..400_000).prop_map(Op::Run),
            4 => Just(Op::Cmd(Command::Resume)),
            2 => mode().prop_map(|m| Op::Cmd(Command::SetMode(m))),
            2 => Just(Op::Cmd(Command::SetMode(Mode::Off))),
            2 => Just(Op::Press),
            2 => Just(Op::Reboot),
            2 => slow_boot(),
            3 => small_limit(),
            1 => Just(Op::Cmd(Command::ClearSessionLimit)),
        ],
        5..60,
    );
    let asked = std::env::var("PROPTEST_CASES").ok();
    let cases = asked.and_then(|n| n.parse().ok()).unwrap_or(1_000);
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    let met = RefCell::new(Met::default());
    let result = runner.run(&(mode(), small_limit(), ops), |(mode, first, ops)| {
        let mut house = house(mode);
        let met = &mut *met.borrow_mut();
        for op in core::iter::once(first).chain(ops) {
            step(&mut house, op, met)?;
        }
        prop_assert!(!house.h.crossed_a_reset);
        Ok(())
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    let met = met.into_inner();
    eprintln!("{cases} cases: {met:?}");
    let share = |n: u32| f64::from(n) / f64::from(cases);
    assert!(share(met.reached_normal) > 0.1, "{met:?}");
    assert!(share(met.reached_solar) > 0.1, "{met:?}");
    assert!(share(met.ended_by_command) > 0.05, "{met:?}");
    assert!(share(met.ended_by_press) > 0.03, "{met:?}");
    assert!(share(met.ended_by_leaving_off) > 0.005, "{met:?}");
    assert!(share(met.command_refused) > 0.03, "{met:?}");
    assert!(share(met.press_refused) > 0.003, "{met:?}");
    assert!(share(met.off_while_reached) > 0.02, "{met:?}");
    assert!(share(met.during_user_pause) > 0.1, "{met:?}");
    assert!(share(met.during_external_stop) > 0.05, "{met:?}");
    assert!(share(met.unlocked_reached) > 0.02, "{met:?}");
    assert!(share(met.unlocked_by_sun) > 0.02, "{met:?}");
}

/// Found by the property above: the resume starts the controller, which reboots unseen to its 32 A
/// maximum. The turn that learns of it takes the solar cap to 0 mA, and the `$SC 32 V` sent again gets
/// no answer. The next `$SC` is the minimum, at the reply timeout, and Nova pauses in that same turn.
#[test]
fn a_lost_resend_after_an_unseen_reboot_is_corrected_at_the_reply_timeout() {
    let mut house = house(Mode::Normal);
    let mut met = Met::default();
    let unseen_boot = Op::SlowBoot {
        last_ms: None,
        ms: 1,
        notified: false,
    };
    let ops = [
        Op::Cmd(Command::SetSessionLimit(LimitValue::DurationS(300))),
        Op::Run(6_499),
        Op::Run(135_743),
        Op::Run(187_754),
        Op::Cmd(Command::Resume),
        unseen_boot,
        Op::Mute("SC"),
    ];
    for op in ops {
        step(&mut house, op, &mut met).unwrap();
    }
    assert_eq!(met.ended_by_command, 1);
    let from = house.h.sent.len();
    for op in [Op::Cmd(Command::SetMode(Mode::Solar)), Op::Run(1_000)] {
        step(&mut house, op, &mut met).unwrap();
    }
    assert_eq!(house.h.control_frames_from(from), ["SC 32 V"]);
    assert_eq!((house.cap(), house.h.ctl.capacity_a), (0, 32));
    let resent_ms = house.h.sent[from..].iter().find(|s| s.body == "SC 32 V");
    let resent_ms = resent_ms.unwrap().at_ms;
    house.run(resent_ms + 2_000 - house.h.now);
    assert_eq!(
        house.h.control_frames_from(from),
        ["SC 32 V", "SC 6 V", "FS"]
    );
    assert_eq!((house.h.ctl.capacity_a, house.h.ctl.state), (6, 0xFE));
}

/// Which run of Nova comes to an end.
#[derive(Clone, Copy, Debug)]
enum End {
    /// Nova alone, its hand-over note kept: a crash or a planned restart.
    Restart,
    /// Nova alone loses its power, and the note.
    NovaOff,
    /// The controller too.
    PowerCut,
}

/// Nova is away for this long, and starts from copies of this age.
#[derive(Clone, Copy, Debug)]
struct Away {
    end: End,
    ms: u64,
    /// A vehicle there from then on, or none.
    plug: Option<bool>,
    meter_age_ms: u64,
    limit_age_ms: u64,
}

fn away() -> impl Strategy<Value = Away> {
    (
        prop_oneof![1 => Just(End::Restart), 1 => Just(End::NovaOff), 2 => Just(End::PowerCut)],
        1u64..100_000,
        prop_oneof![2 => Just(None), 2 => Just(Some(false)), 1 => Just(Some(true))],
        prop_oneof![1 => Just(0), 2 => 0..=METER_AGE_MS],
        prop_oneof![1 => Just(0), 2 => 0..=LIMIT_AGE_MS],
    )
        .prop_map(|(end, ms, plug, meter_age_ms, limit_age_ms)| Away {
            end,
            ms,
            plug,
            meter_age_ms,
            limit_age_ms,
        })
}

fn go_away(house: &mut House, away: Away) {
    let now = house.h.now;
    if let Some(there) = away.plug {
        house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
        if matches!(house.h.ctl.state, 0x01..=0x03) {
            let _lost = house.h.ctl.wake_by_itself(now);
        }
    }
    let (meter, limit) = (away.meter_age_ms, away.limit_age_ms);
    if matches!(away.end, End::PowerCut) {
        house.power_cut(away.ms, meter, limit);
        return;
    }
    house.h.stored = house.h.flash.stored(now, meter, limit);
    if matches!(away.end, End::Restart) {
        house.h.crash_nova_blind(away.ms, Blind::Nothing, 0, false);
    } else {
        let settings = house.h.ch.settings();
        house.h.jump(away.ms);
        house.h.restart_nova(settings);
    }
}

/// What the cases met beside `charger_support::limit::Restarts`.
#[derive(Debug, Default)]
struct NextCar {
    /// The lock is kept by a stop of the user's: nothing can be said of the car.
    locked: u32,
    held: u32,
    charges: u32,
    /// The limit was still reached before the last unplug, and then with the lock released before.
    ends_reached: u32,
    ends_reached_after_an_unlock: u32,
    /// The pause of a reached limit was handed over.
    handed_over: u32,
    /// A restart found the limit as it was before it was reached.
    reached_not_stored: u32,
}

/// The car leaves and another one comes, with nothing in the way of Nova any more.
fn next_car(house: &mut House, met: &mut NextCar) -> Result<(), TestCaseError> {
    house.h.ctl.clear_overrides();
    house.gate(false);
    house.sun(Sun::Spare(25_000));
    house.run(60_000);
    let was_reached = reached(house);
    let unlocked = !house.h.unlocks.is_empty();
    house.plug(false);
    house.run(150_000);
    let held = match house.h.status() {
        ChargeStatus::Paused { by } => by != PausedBy::Nova(PauseCause::Gate),
        _ => false,
    };
    if house.h.ctl.boot_locked {
        prop_assert!(held, "{:?}", house.h.status());
        met.locked += 1;
        return Ok(());
    }
    prop_assert_eq!(house.h.ch.state(house.h.now).energy.presence, Some(false));
    prop_assert!(!reached(house));
    met.ends_reached += u32::from(was_reached);
    met.ends_reached_after_an_unlock += u32::from(was_reached && unlocked);
    house.plug(true);
    house.run(20_000);
    prop_assert!(!reached(house));
    if held {
        met.held += 1;
    } else {
        prop_assert_eq!(house.h.status(), ChargeStatus::Charging);
        met.charges += 1;
    }
    Ok(())
}

/// INV3: a plug-in that Nova sees never finds a reached limit, for any order of power cuts, restarts
/// of Nova, reboots of the controller, unplugs and plug-ins; and the next car charges by itself.
/// The oracle goes on over each restart from what is stored. Longer by hand:
/// `PROPTEST_CASES=20000`.
#[test]
fn no_plug_in_finds_a_reached_limit() {
    #[derive(Clone, Copy, Debug)]
    enum Step {
        Op(Op),
        Away(Away),
        /// The power goes before a change of the limit is stored: it is reached, or the car leaves
        /// and the meter is saved at once.
        LimitNotStored {
            reached: bool,
        },
    }
    let steps = proptest::collection::vec(
        prop_oneof![
            // Long enough to reach a limit, or a car that leaves just before a restart.
            8 => (100_000u64..300_000).prop_map(|ms| Step::Op(Op::Run(ms))),
            3 => (1_000u64..20_000).prop_map(|ms| Step::Op(Op::Run(ms))),
            2 => Just(Step::Op(Op::Plug(false))),
            3 => Just(Step::Op(Op::Plug(true))),
            5 => away().prop_map(Step::Away),
            2 => any::<bool>().prop_map(|reached| Step::LimitNotStored { reached }),
            3 => (1_000u32..2_000)
                .prop_map(|wh| Step::Op(Op::Cmd(Command::SetSessionLimit(LimitValue::EnergyWh(wh))))),
            1 => small_limit().prop_map(Step::Op),
            1 => Just(Step::Op(Op::Reboot)),
            2 => op().prop_map(Step::Op),
        ],
        3..30,
    );
    let asked = std::env::var("PROPTEST_CASES").ok();
    let cases = asked.and_then(|n| n.parse().ok()).unwrap_or(1_000);
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    let met = RefCell::new((Restarts::default(), NextCar::default()));
    let result = runner.run(&(mode(), small_limit(), steps), |(mode, first, steps)| {
        let mut house = house(mode);
        let (restarts, cars) = &mut *met.borrow_mut();
        run_op(&mut house, first);
        for step in steps {
            match step {
                Step::Op(op) => {
                    run_op(&mut house, op);
                }
                Step::LimitNotStored {
                    reached: at_the_end,
                } => {
                    if at_the_end {
                        for _ in 0..200 {
                            if !reached(&house) {
                                house.run(1_000);
                            }
                        }
                    } else {
                        run_op(&mut house, Op::Plug(false));
                        house.run(15_000);
                    }
                    let was_reached = reached(&house);
                    let away = Away {
                        end: End::PowerCut,
                        ms: 1_000,
                        plug: None,
                        meter_age_ms: if at_the_end { METER_AGE_MS } else { 0 },
                        limit_age_ms: LIMIT_AGE_MS,
                    };
                    go_away(&mut house, away);
                    let counts = house.h.ch.session_limit().is_some() && !reached(&house);
                    cars.reached_not_stored += u32::from(was_reached && counts);
                    house.run(1);
                }
                Step::Away(away) => {
                    let was_reached = reached(&house);
                    let note =
                        matches!(away.end, End::Restart) && house.h.ch.own_pause_to_hand_over();
                    go_away(&mut house, away);
                    house.run(1);
                    let by_gate = house.h.status() == by_nova(PauseCause::Gate);
                    let kept = was_reached && reached(&house) && by_gate;
                    cars.handed_over += u32::from(note && kept);
                }
            }
        }
        next_car(&mut house, cars)?;
        prop_assert!(!house.h.crossed_a_reset);
        restarts.add(&house.h.limit.restarts);
        Ok(())
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    let (restarts, cars) = met.into_inner();
    eprintln!("{cases} cases: {restarts:?} {cars:?}");
    // A third at most of the shares measured over 20,000 cases.
    let restarts = [
        ("reached", restarts.reached, 0.08),
        ("counting", restarts.counting, 0.5),
        ("behind", restarts.behind, 0.01),
        ("gone, saved open", restarts.gone_open, 0.08),
        ("gone, reached", restarts.gone_reached, 0.004),
        ("gone, counting", restarts.gone_counting, 0.003),
        ("waits for the car", restarts.waits, 0.08),
    ];
    let cars = [
        ("next car", cars.charges, 0.3),
        ("ends reached", cars.ends_reached, 0.02),
        ("after an unlock", cars.ends_reached_after_an_unlock, 0.01),
        ("handed over", cars.handed_over, 0.001),
        ("reached, not stored", cars.reached_not_stored, 0.01),
    ];
    let cars = cars.map(|(what, n, min)| (what, n as usize, min));
    for (what, n, min) in restarts.into_iter().chain(cars) {
        assert!(n as f64 > min * f64::from(cases), "{what}: {n} of {cases}");
    }
}
