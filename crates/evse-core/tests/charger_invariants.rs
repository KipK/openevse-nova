//! Spec scenario "Arbitrary control sequences" (change `m1-charge-control`, task 6.1):
//! random controller bytes, ticks, commands, wall-clock settings, installer changes, Nova
//! restarts and fake-controller behaviours (`$AT` before the reply, late `$AT`, merged rx
//! chunks, local sleeps by button, delay timer or on its own, faults, reboots with and
//! without notice, cuts), event-queue overflow, and clocks near `u64::MAX`. Every emitted
//! frame is checked by `charger_support::ChargerHarness::check_frame` against ground truth
//! (the fake's record of who stopped it, the limits handed in): no `$SC` above the bound,
//! no `$FE`/`$SB` while Off, during a user pause, within the minimum off time (D11) or
//! after a sleep that was not Nova's without a resume decision. After every operation the
//! core's target is a pause while Off; event `seq` is +1 with gaps equal to the drops;
//! nothing panics. L1, 10 000 cases.
//!
//! Local controller actions are delivered at once and only while the line works: a state
//! change Nova cannot observe is out of scope of the oracle (design "Failure modes").
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, ChargerHarness};
use evse_core::charger::{Command, Mode, PLAUSIBLE_UNIX_S};
use evse_core::constraints::ControllerTarget;
use link_support::{Cause, FakeController};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Op {
    Advance(u64),
    Cmd(Command),
    Press {
        long_press: bool,
    },
    LocalSleep(Cause),
    LocalWake,
    Fault,
    Recover,
    Reboot {
        asleep: bool,
        notice: bool,
    },
    Mute(bool),
    InstallerMax(u32),
    Clock(u64),
    RestartNova,
    /// Answers delivered as one rx chunk.
    MergeRx(bool),
    /// Stop (or resume) draining events: the queue overflows.
    Drain(bool),
    Garbage(Vec<u8>),
}

fn command() -> impl Strategy<Value = Command> {
    prop_oneof![
        any::<bool>().prop_map(|off| Command::SetMode(if off { Mode::Off } else { Mode::Normal })),
        (0u32..40_000).prop_map(|limit_ma| Command::SetPermanentLimit { limit_ma }),
        (0u32..40_000, 0u32..100_000).prop_map(|(limit_ma, duration_s)| {
            Command::SetTemporaryLimit {
                limit_ma,
                duration_s,
            }
        }),
        Just(Command::ClearTemporaryLimit),
        Just(Command::Pause),
        Just(Command::Resume),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0u64..20_000).prop_map(Op::Advance),
        4 => command().prop_map(Op::Cmd),
        2 => any::<bool>().prop_map(|long_press| Op::Press { long_press }),
        1 => prop_oneof![Just(Cause::Own), Just(Cause::DelayTimer), Just(Cause::Button)]
            .prop_map(Op::LocalSleep),
        1 => Just(Op::LocalWake),
        1 => Just(Op::Fault),
        1 => Just(Op::Recover),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notice)| Op::Reboot { asleep, notice }),
        1 => any::<bool>().prop_map(Op::Mute),
        1 => prop_oneof![Just(0u32), 6000u32..40_000].prop_map(Op::InstallerMax),
        1 => (0u64..2_000_000_000).prop_map(Op::Clock),
        1 => Just(Op::RestartNova),
        1 => any::<bool>().prop_map(Op::MergeRx),
        1 => any::<bool>().prop_map(Op::Drain),
        1 => prop::collection::vec(any::<u8>(), 0..48).prop_map(Op::Garbage),
    ]
}

fn controller() -> impl Strategy<Value = FakeController> {
    (
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(boot_lock, btn_menu, at_before_reply, late_at, idle)| {
            let mut ctl = if idle {
                FakeController::idle_v9()
            } else {
                FakeController::charging_v9()
            };
            ctl.at_events = true;
            ctl.boot_lock_enabled = boot_lock;
            ctl.btn_menu = btn_menu;
            ctl.at_before_reply = at_before_reply;
            ctl.late_at = late_at;
            ctl
        })
}

/// Clock origin: 0, or close enough to `u64::MAX` that every deadline saturates sooner or
/// later in the run (the harness itself never adds more than a few hours).
fn origin() -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => Just(0u64),
        1 => (u64::MAX - 3_000_000_000)..=(u64::MAX - 2_000_000_000),
    ]
}

fn apply(h: &mut ChargerHarness, op: Op) {
    let live = !h.ctl.mute;
    match op {
        Op::Advance(ms) => h.advance(ms),
        Op::Cmd(cmd) => {
            let _ = h.command(cmd);
        }
        // A dropped `Button { Resumed }` event would hide a resume decision from the
        // oracle: presses only while events are drained.
        Op::Press { long_press } if live && h.drain => {
            let bytes = h.ctl.press_button(h.now, long_press);
            h.inject(&bytes);
        }
        Op::LocalSleep(cause) if live && matches!(h.ctl.state, 0x01..=0x03) => {
            let bytes = h.ctl.sleep_by_itself(h.now, cause);
            h.inject(&bytes);
        }
        Op::LocalWake if live && h.ctl.state == 0xFE => {
            let bytes = h.ctl.wake_by_itself(h.now);
            h.inject(&bytes);
        }
        Op::Fault if live && matches!(h.ctl.state, 0x01..=0x03) => {
            let bytes = h.ctl.enter_fault(h.now, 0x06);
            h.inject(&bytes);
        }
        Op::Recover if live && h.ctl.state == 0x06 => {
            let bytes = h.ctl.recover(h.now);
            h.inject(&bytes);
        }
        // A reboot Nova does not hear about is only modelled awake: a lost boot into
        // sleeping is unobservable until the next reading (design "Failure modes").
        Op::Reboot { asleep, notice } if live && notice => {
            let bytes = h.ctl.boot(h.now, asleep);
            h.inject(&bytes);
        }
        // Every byte of this boot is lost: give the link one `$GS`/`$GG` period to detect
        // the reboot (relock, voltage reset) before anything else happens.
        Op::Reboot { .. } => {
            let _lost = h.ctl.boot(h.now, false);
            h.advance(6000);
        }
        Op::Mute(m) => h.ctl.mute = m,
        Op::InstallerMax(max_ma) => h.set_installer_max(max_ma),
        Op::Clock(offset_s) => h.set_wall_clock(PLAUSIBLE_UNIX_S - 1_000_000_000 + offset_s),
        Op::RestartNova => {
            let settings = h.ch.settings();
            h.restart_nova(settings);
        }
        Op::MergeRx(m) => h.merge_rx = m,
        Op::Drain(d) => {
            h.drain = d;
            h.drain_events();
        }
        Op::Garbage(bytes) => h.inject(&bytes),
        _ => {}
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn scenario_arbitrary_control_sequences(
        ctl in controller(),
        off in any::<bool>(),
        origin in origin(),
        ops in prop::collection::vec(op(), 1..40),
    ) {
        let settings = if off {
            evse_core::charger::UserSettings { mode: Mode::Off, ..normal(32_000) }
        } else {
            normal(32_000)
        };
        let mut h = ChargerHarness::new(config(), settings, ctl);
        h.now = origin;
        h.nova_start_ms = origin;
        h.ctl.hb_last_pulse_ms = origin;
        h.start();
        for op in ops {
            apply(&mut h, op);
            if h.mode_off {
                prop_assert_eq!(h.ch.state(h.now).requested, ControllerTarget::Pause);
            }
        }
        h.ctl.mute = false;
        h.drain = true;
        h.drain_events();
        h.advance(30_000);
        let s = h.ch.state(h.now);
        prop_assert!(s.settings.permanent_ma >= 6000);
        prop_assert!(s.resume_at_ms.is_none_or(|t| t > h.now));
    }
}
