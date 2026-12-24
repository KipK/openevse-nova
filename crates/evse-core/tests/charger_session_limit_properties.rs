//! Session limits under random sun, commands, presses, wakes, faults and cuts, in the three
//! modes (change `m2-session-limits`, group 1): INV1. Every frame and every state also meet the
//! oracles of `charger_support`, of which `charger_support::limit` follows the limit. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::config;
use charger_support::house::{controller, option_on, House, Sun};
use evse_core::charger::{ChargerConfig, Command, LimitValue, Mode};
use link_support::Override;
use proptest::prelude::*;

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

fn run_op(house: &mut House, op: Op) {
    let now = house.h.now;
    match op {
        Op::Run(ms) => house.run(ms),
        Op::Sun(sun) => house.sun(sun),
        Op::Cmd(cmd) => {
            // A refusal is one of the outcomes.
            let _ = house.h.command(cmd);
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
        Op::Gate(closed) => house.gate(closed),
    }
    house.run(1);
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
