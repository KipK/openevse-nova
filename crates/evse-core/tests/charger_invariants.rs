//! Random-sequence check of the charger against the fake controller's ground truth
//! (change `m1-charge-control`, groups 3–5; task 6.1 extends it). Every emitted frame is
//! checked by `charger_support::ChargerHarness::check_frame`: no `$SC` above the permitted
//! current, no `$FE`/`$SB` while Off, within the minimum off time (D11 as amended) or
//! after a sleep that was not Nova's without a resume decision; event `seq` +1; no panic.
//!
//! Local controller actions are delivered at once and only while the line works: a state
//! change Nova cannot observe is out of scope of the oracle (design "Failure modes").
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{config, normal, ChargerHarness};
use evse_core::charger::{Command, Mode, PLAUSIBLE_UNIX_S};
use link_support::{Cause, FakeController};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Op {
    Advance(u64),
    Cmd(Command),
    Press { long_press: bool },
    LocalSleep(Cause),
    LocalWake,
    Fault,
    Recover,
    Reboot { asleep: bool, notice: bool },
    Mute(bool),
    InstallerMax(u32),
    Clock(u64),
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
        1 => prop_oneof![Just(Cause::Own), Just(Cause::DelayTimer)].prop_map(Op::LocalSleep),
        1 => Just(Op::LocalWake),
        1 => Just(Op::Fault),
        1 => Just(Op::Recover),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notice)| Op::Reboot { asleep, notice }),
        1 => any::<bool>().prop_map(Op::Mute),
        1 => prop_oneof![Just(0u32), 6000u32..40_000].prop_map(Op::InstallerMax),
        1 => (0u64..2_000_000_000).prop_map(Op::Clock),
    ]
}

fn controller() -> impl Strategy<Value = FakeController> {
    (any::<bool>(), any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
        |(boot_lock, btn_menu, at_before_reply, idle)| {
            let mut ctl = if idle {
                FakeController::idle_v9()
            } else {
                FakeController::charging_v9()
            };
            ctl.at_events = true;
            ctl.boot_lock_enabled = boot_lock;
            ctl.btn_menu = btn_menu;
            ctl.at_before_reply = at_before_reply;
            ctl
        },
    )
}

fn apply(h: &mut ChargerHarness, op: Op) {
    let live = !h.ctl.mute;
    match op {
        Op::Advance(ms) => h.advance(ms),
        Op::Cmd(cmd) => {
            let _ = h.command(cmd);
        }
        Op::Press { long_press } if live => {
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
        _ => {}
    }
}

proptest! {
    // 256 cases by default; `PROPTEST_CASES` raises it.
    #[test]
    fn charger_frames_respect_the_ground_truth_invariants(
        ctl in controller(),
        off in any::<bool>(),
        ops in prop::collection::vec(op(), 1..40),
    ) {
        let settings = if off {
            evse_core::charger::UserSettings { mode: Mode::Off, ..normal(32_000) }
        } else {
            normal(32_000)
        };
        let mut h = ChargerHarness::new(config(), settings, ctl);
        h.start();
        for op in ops {
            apply(&mut h, op);
        }
        h.ctl.mute = false;
        h.advance(30_000);
        let s = h.ch.state(h.now);
        prop_assert!(s.settings.permanent_ma >= 6000);
    }
}
