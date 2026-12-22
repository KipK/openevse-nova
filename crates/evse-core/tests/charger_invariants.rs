//! Spec scenario "Arbitrary control sequences" (change `m1-charge-control`, task 6.1):
//! random controller bytes, ticks, commands, wall-clock settings, installer changes, Nova
//! restarts and fake-controller behaviours (`$AT` before the reply, late `$AT`, merged rx
//! chunks, local sleeps by button, delay timer or on its own, faults, reboots with and
//! without notice and with the boot lock on or off, cuts), event-queue overflow, long
//! waits, and clocks near `u64::MAX`. L1, 10 000 cases.
//!
//! Oracles, from ground truth (the fake's record of who stopped it, the limits handed in),
//! never from the core's latches:
//! - every emitted frame, by `charger_support::ChargerHarness::check_frame`: no `$SC`
//!   above the bound, no `$FE`/`$SB` while Off, during a user pause, closing the relay
//!   within the minimum off time (D11) or after a sleep that was not Nova's without a
//!   `Resume` (a sleep after a `$FS` lost on a cut line counts as Nova's: it reads as
//!   that `$FS` with its reply lost, D5 "Attribution");
//! - after every operation: the core's target is a pause while Off; event `seq` is +1 with
//!   gaps equal to the drops; nothing panics;
//! - the end state, after the line is restored and 30 s settle: the link is up; a charging
//!   controller runs at most at the bound; it is not in B or C while Off, below 6000 mA, or
//!   while a user pause or an external stop is held. Near the end of the clock (the last
//!   10 minutes before `u64::MAX`) every deadline saturates, so only the frame oracles
//!   apply there (design D13); the harness clock stops at `CLOCK_END_MS` and the case ends
//!   there.
//!
//! Coverage counters (share of cases that send `$FE`, `$SB`, a `$FE` ending an external
//! stop, drop events, run a temporary limit) are printed and checked against minimums.
//!
//! Local controller actions are delivered at once and only while the line works: a state
//! change Nova cannot observe is out of scope of the oracle (design "Failure modes").
//!
//! Change `m2-ota-not-while-charging` (task 1.4), `scenario_hold_never_raises_the_current`:
//! the same operations plus firmware update hold numbers, debug-console commands (`$FE`,
//! `$FD`, `$FR` while a hold is in force, reads and `$SC n V` at any time; no `$FS`, see
//! `hold_op`) and Nova
//! restarts with the hand-over hint (random creation time, line cut at the start for a
//! random time, a controller reboot during it), after a hold or not. Extra oracles (see
//! `charger_support`): no `$FE`/`$SB` of Nova's and no console `$FE`/`$FD`/`$FR` while a hold
//! is in force within its bound (I1); the hold is applied in the call that raises it, as a
//! gate and a pause target only (I9; the resolver property `firmware_update_hold_changes_only
//! _its_gate` covers the current); a first sleeping reading is Nova's pause only with the
//! hint, the link up, no controller reboot before it and within `HANDOVER_MAX_MS` of the
//! hint's creation, and an external stop otherwise (I7).
//!
//! Change `m2-pause-across-restart` (task 4.3), `scenario_lost_wake_reports_never_shorten_the_
//! off_time` (P9): the operations of the first property plus "the next `$AT` is lost". The
//! oracle is the frame check of the minimum off time, from the fake's relay.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::cell::RefCell;

use charger_support::{by_nova, config, normal, ChargerHarness, CLOCK_END_MS};
use evse_core::charger::{
    Command, Mode, PauseCause, UserSettings, MIN_LIMIT_MA, MIN_OFF_MS, PLAUSIBLE_UNIX_S,
};
use evse_core::constraints::ControllerTarget;
use link_support::{Cause, FakeController};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestError, TestRunner};
use rapi::link::Health;

const CASES: u32 = 10_000;
/// Last 10 minutes of the clock: deadlines saturate, liveness is not required.
const CLOCK_TAIL_MS: u64 = 600_000;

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
        boot_lock: bool,
    },
    Mute(bool),
    /// The line is cut for that long, then restored.
    Cut(u64),
    /// A charging controller: Off then Normal on a cut line (the `$FS` is lost), the line
    /// is restored, `read_ms` later the controller sleeps on its own. Whether that is an
    /// external stop depends on an active state having been read in between (D5).
    LostPauseThenLocalSleep {
        cut_ms: u64,
        read_ms: u64,
    },
    InstallerMax(u32),
    Clock(u64),
    RestartNova,
    /// Answers delivered as one rx chunk.
    MergeRx(bool),
    /// Stop (or resume) draining events.
    Drain(bool),
    /// Stop draining, then emit about two events per limit change: the 32-event queue
    /// overflows.
    Overflow(u8),
    Garbage(Vec<u8>),
    /// Core 0's factory reset latch (`Charger::hold_local_resume`): no button resume is
    /// decided while it is set (asserted by the harness).
    Hold(bool),
    /// Core 0's firmware update hold (`Charger::hold_for_update`), 0: none.
    UpdateHold(u32),
    /// A debug-console command typed as this text. Run-state wakes are sent only while an
    /// update hold is in force (where they must be refused); the console's own guards are
    /// the link tests'.
    Console(&'static str),
    /// A Nova restart with the update hand-over hint created `created_before_ms` before it,
    /// after raising the hold `hold` and waiting `settle_ms` (the update), the line cut for
    /// `cut_ms` from the restart, and then the controller's `$AB` of a reboot into sleep
    /// (`reboot` 1) or its whole boot into sleep (2) delivered first.
    Handover {
        hold: Option<u32>,
        settle_ms: u64,
        created_before_ms: u64,
        cut_ms: u64,
        reboot: u8,
    },
    /// The next `$AT` that follows a command or a wake is lost.
    LoseNextAt,
    /// Off, then Normal `before_poll_ms` before a `$GS` is due, which reads the 0x00 of the
    /// wake; the `$AT` of the relay closure is lost; `stop_ms` later a pause, ended at once by
    /// a resume that waits for the off time, or asked for again after `again_ms`.
    UnseenClosure {
        before_poll_ms: u64,
        stop_ms: u64,
        stop: Stop,
        again_ms: u64,
    },
    /// [`Op::RestartNova`] once a wake under way has ended, its `$AT` not lost. P9 holds
    /// within one Nova run: a new run cannot know of a wake of the previous one (design D7,
    /// accepted residual).
    RestartNovaSettled,
}

/// What pauses in [`Op::UnseenClosure`].
#[derive(Clone, Copy, Debug)]
enum Stop {
    Off,
    Pause,
    Gate,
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
        // Valid and short enough to end within a run.
        (6000u32..32_000, 60u32..600).prop_map(|(limit_ma, duration_s)| {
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
        3 => (60_000u64..180_000).prop_map(Op::Advance),
        4 => command().prop_map(Op::Cmd),
        // Resume decisions, so `$FE` and the release of a held lock are exercised.
        2 => prop_oneof![Just(Command::Resume), Just(Command::SetMode(Mode::Normal))]
            .prop_map(Op::Cmd),
        2 => any::<bool>().prop_map(|long_press| Op::Press { long_press }),
        1 => prop_oneof![Just(Cause::Own), Just(Cause::DelayTimer), Just(Cause::Button)]
            .prop_map(Op::LocalSleep),
        1 => Just(Op::LocalWake),
        1 => Just(Op::Fault),
        1 => Just(Op::Recover),
        1 => (any::<bool>(), any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notice, boot_lock)| Op::Reboot { asleep, notice, boot_lock }),
        1 => any::<bool>().prop_map(Op::Mute),
        1 => (0u64..20_000).prop_map(Op::Cut),
        2 => (500u64..8_000, 0u64..8_000)
            .prop_map(|(cut_ms, read_ms)| Op::LostPauseThenLocalSleep { cut_ms, read_ms }),
        1 => prop_oneof![Just(0u32), 6000u32..40_000].prop_map(Op::InstallerMax),
        // Mostly plausible (≥ PLAUSIBLE_UNIX_S), so temporary limits are accepted.
        1 => (0u64..2_000_000_000).prop_map(Op::Clock),
        1 => Just(Op::RestartNova),
        1 => any::<bool>().prop_map(Op::MergeRx),
        1 => any::<bool>().prop_map(Op::Drain),
        1 => (17u8..=30).prop_map(Op::Overflow),
        1 => prop::collection::vec(any::<u8>(), 0..48).prop_map(Op::Garbage),
        1 => any::<bool>().prop_map(Op::Hold),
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

/// [`op`] plus the operations of change `m2-ota-not-while-charging`.
fn hold_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => op(),
        2 => (0u32..4).prop_map(Op::UpdateHold),
        // No console `$FS`: with `late_at` its `$AT` can reach Nova after a `$FS` of
        // Nova's (a gate closing, the hold), and the sleep then reads as Nova's (D5
        // "Attribution", the same before this change with any gate). Out of scope here,
        // as a silent press is; `console_reads_sleep_and_volatile_current_keep_their_
        // rules_during_the_hold` and the `rapi` link tests cover a console `$FS`.
        1 => prop_oneof![
            Just("$FE"),
            Just("$FD"),
            Just("$FR"),
            Just("$SC 10 V"),
            Just("$GS"),
        ]
        .prop_map(Op::Console),
        2 => (
            proptest::option::weighted(0.7, 1u32..4),
            0u64..60_000,
            prop_oneof![2 => 0u64..2_000, 1 => 0u64..20_000],
            prop_oneof![2 => Just(0u64), 1 => 0u64..25_000],
            0u8..3,
        )
            .prop_map(|(hold, settle_ms, created_before_ms, cut_ms, reboot)| Op::Handover {
                hold,
                settle_ms,
                created_before_ms,
                cut_ms,
                reboot,
            }),
    ]
}

/// [`op`] plus the losses of change `m2-pause-across-restart`.
fn lossy_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => op().prop_map(|op| match op {
            Op::RestartNova => Op::RestartNovaSettled,
            op => op,
        }),
        2 => Just(Op::LoseNextAt),
        1 => (
            1u64..250,
            0u64..6_000,
            prop_oneof![Just(Stop::Off), Just(Stop::Pause), Just(Stop::Gate)],
            20_000u64..32_000,
        )
            .prop_map(|(before_poll_ms, stop_ms, stop, again_ms)| Op::UnseenClosure {
                before_poll_ms,
                stop_ms,
                stop,
                again_ms,
            }),
    ]
}

/// Clock origin: 0, or within about 200 s of `u64::MAX`, so the saturating deadline paths
/// run from the first operation (the harness clock stops at `CLOCK_END_MS`).
fn origin() -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => Just(0u64),
        1 => (u64::MAX - 200_000)..=(u64::MAX - 100_000),
    ]
}

fn apply(h: &mut ChargerHarness, op: Op) {
    let live = !h.ctl.mute;
    // A boot-locked controller only serves RAPI and its button until `$SB`: `setup()`
    // loops on `ProcessInputs()` and `Update()` (delay timer, faults) does not run yet
    // (open_evse `main.cpp`, `BOOTLOCK`).
    let running = live && !h.ctl.boot_locked;
    match op {
        Op::Advance(ms) => h.advance(ms),
        Op::Cmd(cmd) => {
            let _ = h.command(cmd);
        }
        // A dropped `Button { Resumed }` event would hide a resume decision from the
        // oracle: presses only while events are drained.
        Op::Press { long_press } if live && h.drain => {
            // A boot-locked controller woken by a press sits in 0x00 and sends no `$AT`
            // (`press_button`). A second press that sleeps it again before Nova read the
            // 0x00 leaves Nova's last reading, 0xFE, unchanged: no transition on the wire,
            // out of scope (its `$AT`, if any, only repeats the state). After the poll delay
            // below this only happens when no `$GS` read the 0x00 (link not up). A 0x00
            // entered by a reboot stays in scope.
            let round_trip = h.ctl.boot_locked
                && h.ctl.state == 0x00
                && h.ctl
                    .transitions
                    .last()
                    .is_some_and(|t| t.cause == Cause::Button && t.from == 0xFE)
                && h.ch.link().snapshot().state.map(|o| o.value) == Some(0xFE);
            if !(round_trip && !long_press) {
                let state_before = h.ctl.state;
                let bytes = h.ctl.press_button(h.now, long_press);
                h.inject(&bytes);
                // A press that changed the state with nothing on the wire (boot-locked:
                // `Enable()` sends no `$AT`, and `Sleep()`'s is suppressed when it repeats
                // the last one sent) is seen only by the next `$GS` poll. A command of Nova's
                // in that interval races with it: no observer on the controller line can
                // see the press yet, as if the user pressed just after Nova's command. Out
                // of scope; on real hardware the race resolves at the next `$GS`. The case
                // is kept: one `$GS` period (5000 ms, plus the reply) passes first, so
                // the oracle still checks what Nova does once the poll shows the new state.
                if bytes.is_empty() && h.ctl.state != state_before {
                    h.advance(6000);
                }
            }
        }
        Op::LocalSleep(cause) if running && matches!(h.ctl.state, 0x01..=0x03) => {
            let bytes = h.ctl.sleep_by_itself(h.now, cause);
            h.inject(&bytes);
        }
        Op::LocalWake if running && h.ctl.state == 0xFE => {
            let bytes = h.ctl.wake_by_itself(h.now);
            h.inject(&bytes);
        }
        Op::Fault if running && matches!(h.ctl.state, 0x01..=0x03) => {
            let bytes = h.ctl.enter_fault(h.now, 0x06);
            h.inject(&bytes);
        }
        Op::Recover if running && h.ctl.state == 0x06 => {
            let bytes = h.ctl.recover(h.now);
            h.inject(&bytes);
        }
        // A reboot Nova does not hear about is only modelled awake: a lost boot into
        // sleeping is unobservable until the next reading (design "Failure modes").
        Op::Reboot {
            asleep,
            notice,
            boot_lock,
        } if live && notice => {
            h.ctl.boot_lock_enabled = boot_lock;
            let bytes = h.ctl.boot(h.now, asleep);
            h.inject(&bytes);
        }
        // Every byte of this boot is lost: give the link one `$GS`/`$GG` period to detect
        // the reboot (relock, voltage reset) before anything else happens. Only with the
        // boot lock: without it a reboot during a cut is undetectable by design (D5
        // residual risk, covered by scenario tests), so the oracle cannot tell what Nova
        // may know.
        Op::Reboot { .. } => {
            h.ctl.boot_lock_enabled = true;
            let _lost = h.ctl.boot(h.now, false);
            h.advance(6000);
        }
        Op::Mute(m) => h.ctl.mute = m,
        Op::Cut(ms) => {
            let was = h.ctl.mute;
            h.ctl.mute = true;
            h.advance(ms);
            h.ctl.mute = was;
        }
        Op::LostPauseThenLocalSleep { cut_ms, read_ms }
            if running && matches!(h.ctl.state, 0x01..=0x03) =>
        {
            h.ctl.mute = true;
            let _ = h.command(Command::SetMode(Mode::Off));
            h.advance(cut_ms);
            let _ = h.command(Command::SetMode(Mode::Normal));
            h.ctl.mute = false;
            h.advance(read_ms);
            if matches!(h.ctl.state, 0x01..=0x03) {
                let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
                h.inject(&bytes);
            }
        }
        Op::InstallerMax(max_ma) => h.set_installer_max(max_ma),
        Op::Clock(offset_s) => h.set_wall_clock(PLAUSIBLE_UNIX_S - 100_000_000 + offset_s),
        Op::RestartNova => {
            let settings = h.ch.settings();
            h.restart_nova(settings);
        }
        Op::MergeRx(m) => h.merge_rx = m,
        Op::Drain(d) => {
            h.drain = d;
            h.drain_events();
        }
        Op::Overflow(n) => {
            h.drain = false;
            let previous_ma = h.user_permanent_ma;
            for i in 0..n {
                let limit_ma = if i % 2 == 0 { 6000 } else { 7000 };
                let _ = h.command(Command::SetPermanentLimit { limit_ma });
            }
            let _ = h.command(Command::SetPermanentLimit {
                limit_ma: previous_ma,
            });
        }
        Op::Garbage(bytes) => h.inject(&bytes),
        Op::Hold(held) => h.hold_local_resume(held),
        Op::UpdateHold(upload) => {
            h.hold_for_update(upload);
        }
        Op::Console(text) => {
            let wakes = matches!(text, "$FE" | "$FD" | "$FR");
            if !wakes || h.hold_in_force() {
                let _ = h.console(text);
            }
        }
        Op::Handover {
            hold,
            settle_ms,
            created_before_ms,
            cut_ms,
            reboot,
        } => {
            if let Some(upload) = hold {
                h.hold_for_update(upload);
                h.advance(settle_ms);
            }
            let settings = h.ch.settings();
            let was_muted = h.ctl.mute;
            h.ctl.mute |= cut_ms > 0;
            let created_ms = h.now.saturating_sub(created_before_ms);
            h.restart_nova_handover(settings, created_ms);
            if cut_ms > 0 {
                h.advance(cut_ms);
                h.ctl.mute = was_muted;
                if !h.ctl.mute && !h.ctl.boot_locked {
                    let bytes = match reboot {
                        1 => h.ctl.reboot(h.now, 0xFE),
                        2 => h.ctl.boot(h.now, true),
                        _ => Vec::new(),
                    };
                    h.inject(&bytes);
                }
            }
        }
        Op::LoseNextAt => h.ctl.drop_next_at = true,
        Op::UnseenClosure {
            before_poll_ms,
            stop_ms,
            stop,
            again_ms,
        } => {
            let _ = h.command(Command::SetMode(Mode::Off));
            h.advance(MIN_OFF_MS + 1000);
            if let Some(read) = h.ch.link().snapshot().state {
                let poll_ms = read
                    .observed_at_ms
                    .saturating_add(u64::from(h.ch.link().config().polls.status_ms));
                h.advance(poll_ms.saturating_sub(before_poll_ms).saturating_sub(h.now));
            }
            h.ctl.drop_next_at = true;
            let _ = h.command(Command::SetMode(Mode::Normal));
            h.advance(before_poll_ms + stop_ms);
            match stop {
                Stop::Off => {
                    let _ = h.command(Command::SetMode(Mode::Off));
                    let _ = h.command(Command::SetMode(Mode::Normal));
                }
                Stop::Pause => {
                    let _ = h.command(Command::Pause);
                }
                Stop::Gate => {
                    let max_ma = h.installer_max_ma;
                    h.set_installer_max(0);
                    h.set_installer_max(max_ma);
                }
            }
            h.advance(again_ms);
            let _ = h.command(Command::Resume);
        }
        Op::RestartNovaSettled => {
            h.ctl.drop_next_at = false;
            h.advance(250);
            apply(h, Op::RestartNova);
        }
        _ => {}
    }
}

/// Coverage: cases that exercised each path.
#[derive(Default, Debug)]
struct Counts {
    cases: u32,
    fe: u32,
    sb: u32,
    fe_after_external: u32,
    events_dropped: u32,
    temporary_active: u32,
    update_gate: u32,
    handover_applied: u32,
    handover_refused: u32,
    fe_after_handover: u32,
    fs_after_unseen_closure: u32,
}

fn run_case(
    ctl: FakeController,
    off: bool,
    origin: u64,
    ops: Vec<Op>,
    counts: &RefCell<Counts>,
) -> Result<(), TestCaseError> {
    let settings = if off {
        UserSettings {
            mode: Mode::Off,
            ..normal(32_000)
        }
    } else {
        normal(32_000)
    };
    let mut h = ChargerHarness::new(config(), settings, ctl);
    h.now = origin;
    h.nova_start_ms = origin;
    h.ctl.hb_last_pulse_ms = origin;
    h.start();
    for op in ops {
        // A frozen clock reads nothing more from the controller: oracles built on what the
        // controller did would no longer match what Nova could see.
        if h.now >= CLOCK_END_MS {
            break;
        }
        apply(&mut h, op);
        if h.mode_off {
            prop_assert_eq!(h.ch.state(h.now).requested, ControllerTarget::Pause);
        }
    }
    h.ctl.mute = false;
    h.drain = true;
    h.drain_events();
    let clock_tail = h.now >= CLOCK_END_MS - CLOCK_TAIL_MS;
    h.advance(30_000);
    let s = h.ch.state(h.now);
    prop_assert!(s.settings.permanent_ma >= 6000);
    prop_assert!(s.resume_at_ms.is_none_or(|t| t > h.now));
    if !clock_tail {
        prop_assert_eq!(h.health(), Health::Up);
        let bound_ma = h.current_bound_ma();
        let state = h.ctl.state;
        if state == 0x03 {
            prop_assert!(
                u32::from(h.ctl.capacity_a) * 1000 <= bound_ma,
                "charging at {} A above the bound {} mA",
                h.ctl.capacity_a,
                bound_ma
            );
        }
        let must_stop = h.mode_off
            || bound_ma < MIN_LIMIT_MA
            || h.user_pause_truth().is_some()
            || h.external_stop_held();
        prop_assert!(
            !(must_stop && matches!(state, 0x02 | 0x03)),
            "controller in state {:#04x} while it must be stopped (off {}, bound {} mA, user \
             pause {:?}, external stop {})",
            state,
            h.mode_off,
            bound_ma,
            h.user_pause_truth(),
            h.external_stop_held()
        );
    }
    let mut c = counts.borrow_mut();
    c.cases += 1;
    c.fe += u32::from(h.cov.fe);
    c.sb += u32::from(h.cov.sb);
    c.fe_after_external += u32::from(h.cov.fe_after_external);
    c.events_dropped += u32::from(h.cov.events_dropped);
    c.temporary_active += u32::from(h.cov.temporary_active);
    c.update_gate += u32::from(h.cov.update_gate);
    c.handover_applied += u32::from(h.cov.handover_applied);
    c.handover_refused += u32::from(h.cov.handover_refused);
    c.fe_after_handover += u32::from(h.cov.fe_after_handover);
    c.fs_after_unseen_closure += u32::from(h.cov.fs_after_unseen_closure);
    Ok(())
}

#[test]
fn scenario_arbitrary_control_sequences() {
    let config = Config {
        cases: CASES,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        any::<bool>(),
        origin(),
        prop::collection::vec(op(), 1..40),
    );
    let result = runner.run(&strategy, |(ctl, off, origin, ops)| {
        run_case(ctl, off, origin, ops, &counts)
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, (ctl, off, origin, ops))) => panic!(
            "Test failed: {reason}.\nminimal failing input: ctl = {ctl:#?}, off = {off}, \
             origin = {origin}, ops = {ops:#?}\n\tsuccesses: 0"
        ),
        Err(e) => panic!("{e}"),
    }
    let c = counts.into_inner();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    // Minimums at about 60 % of the shares measured over 10 000 cases (13.5, 10.6, 2.3,
    // 24.8 and 7.0 %): a strategy change that starves a path fails here.
    let shares = [
        ("$FE", pct(c.fe), 8.0),
        ("$SB", pct(c.sb), 6.0),
        ("$FE ending an external stop", pct(c.fe_after_external), 1.2),
        ("events dropped", pct(c.events_dropped), 15.0),
        ("temporary limit active", pct(c.temporary_active), 4.0),
    ];
    eprintln!("coverage over {} cases:", c.cases);
    for (what, share, _) in shares {
        eprintln!("  {what}: {share:.1} %");
    }
    for (what, share, min) in shares {
        assert!(share >= min, "coverage of {what}: {share:.1} % < {min} %");
    }
}

/// Change `m2-ota-not-while-charging` task 1.4 (I1, I7, I9), 10 000 cases: see the module
/// documentation.
#[test]
fn scenario_hold_never_raises_the_current() {
    let config = Config {
        cases: CASES,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        any::<bool>(),
        origin(),
        prop::collection::vec(hold_op(), 1..40),
    );
    let result = runner.run(&strategy, |(ctl, off, origin, ops)| {
        run_case(ctl, off, origin, ops, &counts)
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, (ctl, off, origin, ops))) => panic!(
            "Test failed: {reason}.\nminimal failing input: ctl = {ctl:#?}, off = {off}, \
             origin = {origin}, ops = {ops:#?}\n\tsuccesses: 0"
        ),
        Err(e) => panic!("{e}"),
    }
    let c = counts.into_inner();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    // Minimums at about 60 % of the shares measured over 10 000 cases (89.5, 68.0, 25.5 and
    // 17.8 %).
    let shares = [
        ("update gate closed", pct(c.update_gate), 50.0),
        ("hand-over applied", pct(c.handover_applied), 40.0),
        ("hand-over refused", pct(c.handover_refused), 15.0),
        ("$FE after a hand-over", pct(c.fe_after_handover), 10.0),
    ];
    eprintln!("coverage over {} cases:", c.cases);
    for (what, share, _) in shares {
        eprintln!("  {what}: {share:.1} %");
    }
    for (what, share, min) in shares {
        assert!(share >= min, "coverage of {what}: {share:.1} % < {min} %");
    }
}

/// Change `m2-pause-across-restart` task 4.3 (P9), 10 000 cases: whatever reports are lost
/// after a wake, the relay stays open for the minimum off time between Nova's pause and its
/// next wake.
#[test]
fn scenario_lost_wake_reports_never_shorten_the_off_time() {
    let config = Config {
        cases: CASES,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        any::<bool>(),
        origin(),
        prop::collection::vec(lossy_op(), 1..40),
    );
    let result = runner.run(&strategy, |(ctl, off, origin, ops)| {
        run_case(ctl, off, origin, ops, &counts)
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, (ctl, off, origin, ops))) => panic!(
            "Test failed: {reason}.\nminimal failing input: ctl = {ctl:#?}, off = {off}, \
             origin = {origin}, ops = {ops:#?}\n\tsuccesses: 0"
        ),
        Err(e) => panic!("{e}"),
    }
    let c = counts.into_inner();
    let share = f64::from(c.fs_after_unseen_closure) * 100.0 / f64::from(c.cases.max(1));
    eprintln!(
        "coverage over {} cases: $FS after an unseen closure: {share:.1} %",
        c.cases
    );
    // About 60 % of the share measured over 10 000 cases (24.3 %).
    assert!(share >= 14.0, "coverage: {share:.1} % < 14 %");
}

/// Regression (CI on 3f2e5e4, "SB at 63000 within the minimum off time from 61000"): a
/// short press woke a boot-locked controller into state 0x03 in the fake, and an unseen
/// reboot from that state then counted as a relay opening. A real boot-locked controller
/// stays in 0x00 with its relay open until `$SB` (`press_button`), so Nova's `$SB` right
/// after that reboot closes the relay for the first time.
#[test]
fn regression_button_wake_while_boot_locked_closes_no_relay() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let ops = vec![
        Op::Reboot {
            asleep: true,
            notice: true,
            boot_lock: true,
        },
        Op::Press { long_press: false },
        Op::Press { long_press: false },
        Op::Advance(60_000),
        Op::Cut(1000),
        Op::Press { long_press: false },
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
}

/// Regression (seed "SB at 658000 within the minimum off time from 657225", found when
/// `MIN_OFF_MS` went to 30 s): the controller rebooted unseen in the 250 ms 0x00 phase of
/// Nova's `$FE` (Off → Normal). The fake carried that pending `Enable()` across the reset
/// and woke into 0x03 while boot-locked, then a second unseen reboot "opened" that relay
/// one second before Nova's `$SB`. A reset loses the pending `Enable()`: a boot-locked
/// controller stays in 0x00 with its relay open until `$SB`, so that `$SB` (held by the
/// minimum off time from the first reboot) is the first closure since the `$FS`. The
/// second reboot falls one second before the end of the window whatever `MIN_OFF_MS`.
#[test]
fn regression_reboot_during_the_wake_delay_cancels_the_wake() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let reboot_lost = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let ops = vec![
        Op::Advance(2422),
        Op::Cmd(Command::SetMode(Mode::Off)),
        Op::Advance(88_881),
        Op::Cmd(Command::SetPermanentLimit { limit_ma: 6000 }),
        Op::Cut(12_840),
        Op::Advance(66_369),
        // `$FE` at 170 512; the reboot in the same ms is detected at 171 000.
        Op::Cmd(Command::SetMode(Mode::Normal)),
        reboot_lost.clone(),
        Op::Advance(MIN_OFF_MS - 6512),
        reboot_lost,
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
}

/// Regression (task 6.7 (b), "SB at 161000 ends an external stop of 160000 without a
/// resume"): Nova's last reading was 0xFE (a local sleep), a resume was accepted during a
/// cut, and the controller rebooted unseen into 0x00 (boot lock). A press slept it again
/// (`$AT fe`, read while the link was down, unchanged for Nova) before a second unseen
/// reboot. An `$AT FE` received while the link is down is a sleep of the controller's
/// own: an external stop, so the resume has no effect and no `$SB` follows.
#[test]
fn regression_button_sleep_after_lost_reboot_cancels_stale_resume() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let reboot_lost = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let ops = vec![
        Op::Advance(8546),
        Op::LocalSleep(Cause::Own),
        Op::Advance(132_273),
        Op::Advance(5890),
        Op::Advance(2291),
        Op::Cut(5000),
        Op::Cmd(Command::Resume),
        reboot_lost.clone(),
        Op::Press { long_press: false },
        reboot_lost,
        Op::Advance(0),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
}

/// Regressions (task 6.7 verification, "SB at 66000 ends an external stop of 6000 without
/// a resume" and "SB at 60000 …"): Nova's pause holds a boot-locked controller asleep; a
/// press wakes it into 0x00 and a second one sleeps it again before Nova reads the 0x00.
/// Its `$AT FE` repeats the last one sent (nothing on the wire), or only carries the
/// capacity Nova set meanwhile: Nova's last reading stays 0xFE, so it cannot tell the stop
/// apart from its own pause. Out of scope of the oracle. Since the poll delay after a silent
/// press, the `$GS` reads the 0x00 first, so these sequences now check that the second
/// sleep is an external stop.
#[test]
fn regression_unseen_button_round_trip_while_boot_locked_is_out_of_scope() {
    let lost_reboot = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let press = Op::Press { long_press: false };
    let normal = Op::Cmd(Command::SetMode(Mode::Normal));
    for ops in [
        vec![
            lost_reboot.clone(),
            press.clone(),
            press.clone(),
            Op::Advance(60_000),
            normal.clone(),
        ],
        vec![
            lost_reboot,
            press.clone(),
            normal,
            press,
            Op::Advance(60_000),
        ],
    ] {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        ctl.boot_lock_enabled = false;
        ctl.btn_menu = false;
        let counts = RefCell::new(Counts::default());
        run_case(ctl, true, 0, ops, &counts).unwrap();
    }
}

/// Regression (task 6.7 verification, "SB at 60000 ends an external stop of 26000 without
/// a resume"): Nova's accepted `$FS` holds a boot-locked controller asleep; a press wakes it
/// into 0x00, Nova reads the 0x00, and a second press sleeps it again. The 0x00 read after
/// the `$FS` outcome shows the controller left that sleep, so the new one is external and
/// Normal does not resume it.
#[test]
fn regression_button_sleep_after_a_seen_button_wake_is_external() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let ops = vec![
        Op::Advance(5960),
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Advance(11_034),
        Op::Press { long_press: false },
        Op::Advance(3006),
        Op::Press { long_press: false },
        Op::Advance(4000),
        Op::Cmd(Command::SetMode(Mode::Normal)),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, true, 0, ops, &counts).unwrap();
}

/// Regression (task 6.7, third cause, "SB at 78000 ends an external stop of 17000 without a
/// resume"): Nova's pause keeps a boot-locked controller asleep, so the lock is never seen
/// released and a reboot during a cut is undetectable (`lock_released_seen` false). A press
/// then sleeps the rebooted controller; its `$AT FE`, received while the link is down,
/// latches an external stop although Nova's last reading was 0xFE already, so the dwell
/// resume does not send `$SB` over it.
#[test]
fn regression_sleep_reported_while_down_after_an_undetectable_reboot() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let lost_reboot = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let ops = vec![
        Op::InstallerMax(0),
        lost_reboot.clone(),
        Op::Mute(true),
        Op::Advance(1662),
        Op::Advance(3338),
        Op::Mute(false),
        Op::InstallerMax(6000),
        lost_reboot,
        Op::Press { long_press: false },
        Op::Advance(60_000),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
}

/// Regression (L1 run, "SB at 109000 within the minimum off time from 108907", shrunk to
/// "SB at 67000 … from 66000"): a boot-locked controller boots asleep; a press wakes it into
/// 0x00 (no `$AT`), which the next `$GS` reads; a `Resume` releases the lock with `$SB` and
/// the controller charges, then reboots unseen. The 0x00 reading's boot marker made the
/// detected reboot skip the minimum off time, so a second `$SB` closed the relay 1 s later.
#[test]
fn regression_reboot_after_boot_lock_release_from_pressed_0x00_starts_the_window() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    ctl.late_at = true;
    let ops = vec![
        Op::Reboot {
            asleep: true,
            notice: true,
            boot_lock: true,
        },
        Op::Advance(60_000),
        Op::Press { long_press: false },
        Op::Cmd(Command::Resume),
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
}

/// Regression (L1 run of round 5, "SB at 120000 within the minimum off time from 60250"):
/// Nova's `$FE` wakes the controller and Nova restarts at once; its first reading is the
/// 0x00 of `Enable()`. The relay closes 250 ms later and the controller reboots in the
/// same instant, both unseen during a cut. The detected reboot, last known in 0x00, did not
/// start the minimum off time, so `$SB` came 60 s after Nova's start, 250 ms short of 60 s
/// after the relay opened. Design D11 (`m1-charge-control`).
#[test]
fn regression_unseen_reboot_from_the_enable_0x00_phase_starts_the_window() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let ops = vec![
        Op::Cmd(Command::Pause),
        Op::Advance(60_000),
        Op::Cmd(Command::Resume),
        Op::RestartNova,
        Op::Cut(250),
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Advance(60_000),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl.clone(), false, 0, ops.clone(), &counts).unwrap();
    // The same run, read directly: the relay opened at the reboot, and the lock is released
    // once the minimum off time from it has passed, not before.
    let mut h = ChargerHarness::new(config(), normal(32_000), ctl);
    h.start();
    for op in ops {
        apply(&mut h, op);
    }
    let reboot_ms = h
        .ctl
        .transitions
        .iter()
        .rfind(|t| t.cause == Cause::Boot && matches!(t.from, 0x02 | 0x03))
        .map(|t| t.at_ms)
        .expect("the reboot opened the relay");
    let sb: Vec<u64> = h
        .sent
        .iter()
        .filter(|s| s.body == "SB" && s.at_ms > reboot_ms)
        .map(|s| s.at_ms)
        .collect();
    assert!(!sb.is_empty(), "the lock is released after the window");
    assert!(
        sb.iter().all(|at| *at >= reboot_ms + MIN_OFF_MS),
        "$SB at {sb:?}, reboot at {reboot_ms}"
    );
}

/// Regression (CI 48844887270, "FE at 65000 ends an external stop of 5000 without a
/// resume"): on a cut line Nova's user-pause `$FS` is lost; the line comes back and, in the
/// same ms, a press sleeps the charging controller. Its `$AT FE` reaches Nova with that
/// `$FS` still pending, which reads the same as the `$FS` with its reply lost: the sleep is
/// Nova's (spec "External stops are respected", design D5 "Attribution"), and Off → Normal
/// may resume it once the minimum off time has run. The oracle ordered run frames against
/// transitions by ms only, so a `$FS` sent in the press's ms did not count as before it.
/// Since Off → Normal also ends an external stop (owner decision 2026-12-13, Q1 reversed),
/// the final `$FE` no longer tells the two attributions apart, so the status is asserted
/// on a replay of the same operations stopped before Off.
#[test]
fn regression_press_right_after_a_lost_user_pause_is_attributed_to_nova() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let before_off = vec![
        Op::LostPauseThenLocalSleep {
            cut_ms: 500,
            read_ms: 4500,
        },
        Op::Press { long_press: false },
        Op::Mute(true),
        Op::Cmd(Command::Pause),
        Op::Mute(false),
        Op::Press { long_press: false },
        Op::Advance(6853),
    ];
    // The attribution itself, before Off → Normal (which would end either kind of stop).
    let mut h = ChargerHarness::new(config(), normal(32_000), ctl.clone());
    h.start();
    for op in before_off.clone() {
        apply(&mut h, op);
    }
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(
        h.status(),
        by_nova(PauseCause::UserPause),
        "the sleep is attributed to Nova's lost user-pause `$FS`"
    );
    let mut ops = before_off;
    ops.extend([
        Op::Cmd(Command::SetMode(Mode::Off)),
        Op::Advance(18_305),
        Op::Cmd(Command::SetMode(Mode::Normal)),
        Op::Advance(4842),
    ]);
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
    // The sleep is Nova's (ground truth): Off → Normal ends it with exactly one `$FE`,
    // which ends no external stop of the fake.
    let c = counts.into_inner();
    assert_eq!(
        c.fe, 1,
        "Off → Normal must resume Nova's own pause with a $FE"
    );
    assert_eq!(
        c.fe_after_external, 0,
        "the $FE must not end an external stop"
    );
}

/// Safety review of the Off → Normal change (2026-12-13), run through the invariant
/// oracle: an external stop, Off → Normal deferred by the minimum off time, a gate closing
/// before the `$FE` (silent line), the gate reopening, then a reboot into the boot lock.
/// The cancelled decision must leave the stop latched: no `$SB`, no `$FE`.
#[test]
fn regression_deferred_resume_cancelled_by_a_gate_keeps_the_external_stop() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let ops = vec![
        Op::Advance(70_000),
        Op::LocalSleep(Cause::Own),
        Op::Advance(5000),
        Op::Cmd(Command::SetMode(Mode::Off)),
        Op::Advance(5000),
        Op::Cmd(Command::SetMode(Mode::Normal)),
        Op::Mute(true),
        Op::Advance(25_000),
        Op::Mute(false),
        Op::Advance(120_000),
        Op::Reboot {
            asleep: false,
            notice: true,
            boot_lock: true,
        },
        Op::Advance(70_000),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
    let c = counts.into_inner();
    assert_eq!((c.fe, c.sb), (0, 0), "nothing ends the stop");
}

/// Regression (seed 61026e16, "SB at 41000 ends an external stop of 10000 without a
/// resume"): Nova's mode-Off `$FS` is lost on a cut line and the controller's own sleep
/// right after the line comes back is read as that `$FS` (D5 "Attribution"). The
/// controller then reboots unseen into its boot lock and, before the link (down since the
/// `$FS` timed out) resyncs, a press sleeps it and a second one wakes it into 0x00. The
/// press's `$AT FE` shows the boot lock again: the `$FS` belongs to the previous boot, so
/// the sleep is external, and the 0x00 read after the resync does not end it: no `$SB`.
#[test]
fn regression_relocked_sleep_reported_while_down_is_external() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let ops = vec![
        Op::LostPauseThenLocalSleep {
            cut_ms: 4000,
            read_ms: 0,
        },
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Press { long_press: false },
        Op::Press { long_press: false },
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl.clone(), false, 0, ops.clone(), &counts).unwrap();
    let mut h = ChargerHarness::new(config(), normal(32_000), ctl);
    h.start();
    for op in ops {
        apply(&mut h, op);
    }
    h.advance(60_000);
    assert_eq!(h.ctl.state, 0x00);
    assert_eq!(h.status(), charger_support::EXTERNAL);
    assert_eq!(h.count(0, "SB"), 0);
}

/// Regression (seed 1e01bd9d, "SB at 60000 within the minimum off time from 30250"): Nova's
/// `$FE` (Off → Normal) wakes the controller and the next `$GS` reads `Enable()`'s 0x00.
/// The relay closes 250 ms later and the controller reboots in the same instant, both
/// unseen during a cut. That 0x00 reading counted as an `$AT 00` boot marker, so the
/// detected reboot did not start the minimum off time and `$SB` came 250 ms short of it.
#[test]
fn regression_enable_0x00_read_after_the_wake_is_not_a_boot_marker() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let ops = vec![
        Op::Cut(1546),
        Op::Cmd(Command::SetMode(Mode::Normal)),
        Op::Advance(12_109),
        Op::Advance(16_345),
        Op::Cut(250),
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Advance(MIN_OFF_MS),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, true, 0, ops, &counts).unwrap();
    assert_eq!(
        counts.into_inner().sb,
        1,
        "the lock is released after the window"
    );
}

/// Regression (seed 09586d7e, "SB at 91000 ends an external stop of 1 without a resume"):
/// a `Resume` command ends a local stop and its `$FE` is taken at once; a press on the
/// button Nova owns decides a second resume before any reading, and the controller
/// reboots unseen in `Enable()`'s 0x00 phase. The resync's closing gate drops the press's
/// decision, then the factory reset hold takes it back (`ResumeCancelled`). The harness
/// removed the press's entry of `stop_resumes` twice, the command's with it, so the `$SB`
/// that releases the rebooted controller after the window looked unasked for. The
/// command's resume stands (the hold takes back button resumes only).
#[test]
fn regression_cancelled_press_after_a_gate_drop_keeps_the_command_resume() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = true;
    let ops = vec![
        Op::Advance(1),
        Op::LocalSleep(Cause::Own),
        Op::Advance(60_000),
        Op::Cmd(Command::Resume),
        Op::Press { long_press: false },
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Hold(true),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
    assert_eq!(
        counts.into_inner().sb,
        1,
        "the lock is released after the window"
    );
}

/// Regression (seed 90578e2f, "SB at 106000 ends an external stop of 5000 without a
/// resume", change `m2-cancelled-wake-keeps-external-stop`): a `Resume` ends an external
/// stop, its `$FE` is lost on a cut line (no final answer), and the controller reboots
/// unseen into its boot lock. The gate closed by the detected reboot cancels the decision,
/// which must latch the stop again: no `$SB` releases the lock.
#[test]
fn regression_lost_fe_then_unseen_reboot_keeps_the_external_stop() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.btn_menu = false;
    let ops = vec![
        Op::LostPauseThenLocalSleep {
            cut_ms: 500,
            read_ms: 4500,
        },
        Op::Advance(60_000),
        Op::Mute(true),
        Op::Cmd(Command::Resume),
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Mute(false),
        Op::Advance(5000),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().sb, 0, "the lock stays held");
}

/// Regression (seed d4832fb0, "SB at 38001 ends an external stop of 6002 without a resume"):
/// Nova restarts with the update hand-over hint over a boot-locked controller that a press
/// woke into 0x00, and a second press sleeps it before Nova's first reading, with nothing on
/// the wire. Nova reads the sleep the update left, its own pause by the spec ("A pause handed
/// over by a firmware update is Nova's"), and resumes it. The oracle was wrong, not Nova: the
/// firmware writes the hand-over note only while Nova owns the button (`m2-ota-not-while-
/// charging` D5 rule 5), and a press then only sends `$AN`.
#[test]
fn regression_silent_press_before_the_first_reading_of_a_hand_over() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.btn_menu = false;
    let handover = |reboot| Op::Handover {
        hold: None,
        settle_ms: 0,
        created_before_ms: 0,
        cut_ms: 1,
        reboot,
    };
    let ops = vec![
        handover(1),
        Op::Press { long_press: false },
        handover(0),
        Op::Press { long_press: false },
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().handover_applied, 1);
}
