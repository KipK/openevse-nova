//! Session limits under random sun, commands, presses, wakes, faults, plugs and cuts, in the three
//! modes (change `m2-session-limits`, group 1): INV1, INV2, INV4, INV5, INV9. Every frame and every
//! state also meet the oracles of `charger_support`: `charger_support::limit` follows the limit, and
//! no `$FE` or `$SB` leaves while it is reached, nor during a user pause or an external stop, but
//! the release of the boot lock (`charger_support::unlock`), which wakes nothing. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::config;
use charger_support::house::{controller, option_on, House, Sun};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, LimitValue, Mode, PauseCause,
    PausedBy, Rejected,
};
use link_support::Override;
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
        Mode::Off => {}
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
