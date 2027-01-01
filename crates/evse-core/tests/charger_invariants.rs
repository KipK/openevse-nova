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
//!   above the bound, no `$FE`, nor `$SB` that ends the pause, while Off, during a user pause or
//!   closing the relay within the minimum off time (D11). A sleep that Nova cannot explain is a
//!   user pause (one after a `$FS` lost on a cut line counts as Nova's: it reads as that `$FS`
//!   with its reply lost, D5 "Attribution");
//! - after every operation: the core's target is a pause while Off; event `seq` is +1 with
//!   gaps equal to the drops; nothing panics;
//! - the end state, after the line is restored and 30 s settle: the link is up; a charging
//!   controller runs at most at the bound; it is not in B or C while Off, below 6000 mA, or
//!   while a user pause is held. Near the end of the clock (the last
//!   10 minutes before `u64::MAX`) every deadline saturates, so only the frame oracles
//!   apply there (design D13); the harness clock stops at `CLOCK_END_MS` and the case ends
//!   there.
//!
//! Coverage counters (share of cases that send `$FE`, `$SB`, a `$FE` ending an unexplained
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
//! hint's creation, and a user pause otherwise (I7).
//!
//! Change `m2-pause-across-restart` (task 4.3), `scenario_lost_wake_reports_never_shorten_the_
//! off_time` (P9): the operations of the first property plus "the next `$AT` is lost". The
//! oracle is the frame check of the minimum off time, from the fake's relay.
//!
//! Task 1.2 of the same change, `scenario_nova_crashes_never_end_a_stop_that_is_not_novas` (P6,
//! P7, P9, P11): Nova crashes too, with the hint only if the pause was offered, and wakes go
//! through 0x00 whoever causes them. Oracles, and what they do not demand: `charger_support::
//! crash`.
//!
//! Change `m2-stop-while-resyncing` (task 1.2), `scenario_stops_during_a_resync_are_held`: the
//! operations of the first property plus a stop of the controller in the middle of the resync that
//! follows a cut on which its wake was lost.
//!
//! Change `m2-solar-divert` task 3.5, `scenario_mode_solar_ends_no_stop` (INV9, INV10, INV14): the
//! operations of the first property with mode Solar for most changes to Normal, and grid readings
//! that follow the car. More oracles: a resume is accepted only with every gate open or closed by
//! the solar cap alone, the solar current is set before any wake, and the bound of the end state
//! holds the solar cap. A resume that waits for the sun ends the unexplained stop for good.
//!
//! Change `m3-restart-without-button` task 1.4: every property runs on the four kinds of front
//! button ([`FrontButton`]). More oracles: a pause is offered for a hand-over, and the boot lock
//! released, only where no press acts on the controller, and once Nova knows that there is no
//! button a wake of the controller ends no user pause.
//!
//! Change `m4-controller-display` task 1.1, `scenario_arbitrary_control_sequences_with_a_display`:
//! the operations of the first property with a screen that changes, and a controller that refuses
//! display commands, loses them or their answers. The same oracles, plus those of
//! `link_support::display`.
//!
//! Change `m4-rfid` task 2.3b, `scenario_no_wake_without_a_badge`: the operations of the solar
//! property with taps of three badges, edits of the list and of the flags, a reader that fails and
//! cars that come and go. More oracles, from the independent model of `charger_support::badge`: no
//! `$FE`, nor `$SB` that is no unlock, without a permission; none outlives a confirmed unplug, a
//! reboot or an edit; a tap changes no cap; the end state charges only with a permission.
//!
//! Change `m5-manual-start` task 1.11, `scenario_no_wake_without_a_start`: the operations of the
//! badge property with the option turned on and off, starts, modes that wait, and restarts of Nova
//! after a dip of the supply. More oracles, from the independent model of `charger_support::manual`:
//! invariants I1 to I3 and I6 to I9 of the design after each exchange, and the end state charges
//! only with a start.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::cell::RefCell;
use std::collections::BTreeMap;

use charger_support::crash::{Blind, STOP_DURING_WAKE, UNSEEN_STOP, WAKE_SENT_AGAIN};
use charger_support::{by_nova, config, normal, ChargerHarness, Grid, CLOCK_END_MS};
use evse_core::charger::{
    Command, Mode, PauseCause, UserSettings, MIN_LIMIT_MA, MIN_OFF_MS, PLAUSIBLE_UNIX_S,
};
use evse_core::constraints::{ControllerTarget, Gate};
use evse_core::measurement::{PayloadError, Quantity, RawReading};
use evse_core::shedding::Settings as Shedding;
use link_support::display::{any_screen, changing_screen};
use link_support::{Cause, FakeController, FrontButton, Override};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestError, TestRunner};
use rapi::link::{Health, RunOp, RunOutcome};

/// Longer by hand: `PROPTEST_CASES=20000`.
fn cases() -> u32 {
    let asked = std::env::var("PROPTEST_CASES").ok();
    asked.and_then(|n| n.parse().ok()).unwrap_or(10_000)
}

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
    /// unexplained stop depends on an active state having been read in between (D5).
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
    Crash(Crash),
    /// The installer maximum closes a gate, or opens it.
    Gate(bool),
    /// A press (if it acts locally) or the delay timer wakes the controller, through 0x00.
    WakeThroughZero,
    /// The relay closes with its `$AT` lost, after a 0x00 entered `before_poll_ms` before a
    /// `$GS` is due, opens `charge_ms` later, and a `Resume` comes `again_ms` after that.
    UnseenCharge {
        start: UnseenStart,
        before_poll_ms: u64,
        charge_ms: u64,
        end: ChargeEnd,
        again_ms: u64,
    },
    /// A gate closes on a charge, `stop` comes on top of it, Nova crashes, the gate opens.
    PauseThenCrash {
        stop: Option<Command>,
        pause_ms: u64,
        crash: Crash,
        run_ms: u64,
    },
    /// An unexplained stop, a `Resume` whose `$FE` the controller refuses, a gate closes at once,
    /// and Nova crashes `crash_ms` later.
    RefusedResumeThenCrash {
        crash_ms: u64,
    },
    /// This much spare power (`None`: `unavailable`) for this long, a reading every 10 s.
    Sun {
        spare_w: Option<i32>,
        ms: u64,
    },
    /// The installer's solar option.
    SolarOption(bool),
    /// Nova's gate pause (`gate`), or whatever holds the controller; the line is cut for `cut_ms`
    /// and the link goes down; the controller wakes unseen `wake_ms` before the line is back, and
    /// is stopped locally after `frames` more frames of the resync. The gate opens, and `run_ms`
    /// pass (change `m2-stop-while-resyncing`).
    StopWhileResyncing {
        gate: bool,
        cut_ms: u64,
        wake_ms: u64,
        frames: u8,
        run_ms: u64,
    },
    /// An unexplained stop, a `Resume` in the sun whose `$FE` gets no answer, and a gate closes.
    UnansweredResume,
    /// A badge presented `age_ms` ago.
    Tap {
        slot: u8,
        age_ms: u64,
    },
    /// The flags are stored.
    Access {
        required: bool,
        remote: bool,
    },
    /// Changed and changed back between two turns: remote start, or the requirement.
    FlipAccess {
        remote: bool,
    },
    RemoveBadge(u8),
    Reader(bool),
    /// A car comes or leaves.
    Car(bool),
    /// The installer stores the option of the manual start.
    ManualStart(bool),
    /// Nova alone restarts, by a dip of its supply.
    Dip,
}

/// See [`ChargerHarness::crash_nova_blind`].
#[derive(Clone, Copy, Debug)]
struct Crash {
    before_ms: u64,
    event: Blind,
    after_ms: u64,
    off_not_stored: bool,
}

/// What closes the relay in [`Op::UnseenCharge`], always through 0x00.
#[derive(Clone, Copy, Debug)]
enum UnseenStart {
    Resume,
    /// A press where it acts locally, else the delay timer.
    LocalWake,
    /// The controller ends a fault by itself.
    Fault,
}

/// What opens the relay in [`Op::UnseenCharge`]; `reported`: the `$AT fe` arrives, which shows
/// the relay closed.
#[derive(Clone, Copy, Debug)]
enum ChargeEnd {
    Nova { stop: Stop, reported: bool },
    OwnSleep { reported: bool },
    Reboot,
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

/// [`op`] plus the stops of change `m2-stop-while-resyncing`.
fn resync_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => op(),
        1 => (
            prop::bool::weighted(0.7),
            17_000u64..30_000,
            0u64..12_000,
            0u8..6,
            0u64..70_000,
        )
            .prop_map(|(gate, cut_ms, wake_ms, frames, run_ms)| Op::StopWhileResyncing {
                gate,
                cut_ms,
                wake_ms,
                frames,
                run_ms,
            }),
    ]
}

fn controller() -> impl Strategy<Value = FakeController> {
    (
        any::<bool>(),
        prop::sample::select(FrontButton::ALL.to_vec()),
        any::<bool>(),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(boot_lock, button, at_before_reply, late_at, idle)| {
            let mut ctl = if idle {
                FakeController::idle_v9()
            } else {
                FakeController::charging_v9()
            };
            ctl.at_events = true;
            ctl.boot_lock_enabled = boot_lock;
            ctl.button = button;
            if button == FrontButton::Old {
                ctl.version = "7.1.3";
            }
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

fn crash() -> impl Strategy<Value = Crash> {
    let event = prop_oneof![
        4 => Just(Blind::Nothing),
        1 => Just(Blind::Wake),
        1 => Just(Blind::WakeAndStop),
        3 => proptest::option::weighted(0.8, any::<bool>())
            .prop_map(|timer| Blind::Reboot { timer }),
    ];
    (0u64..3_000, event, 0u64..3_000, any::<bool>()).prop_map(
        |(before_ms, event, after_ms, off_not_stored)| Crash {
            before_ms,
            event,
            after_ms,
            off_not_stored,
        },
    )
}

fn stop() -> impl Strategy<Value = Stop> {
    prop_oneof![Just(Stop::Off), Just(Stop::Pause), Just(Stop::Gate)]
}

/// [`op`] plus crashes of Nova and every wake through 0x00 (change `m2-pause-across-restart`
/// task 1.2).
fn crash_op() -> impl Strategy<Value = Op> {
    let start = prop_oneof![
        Just(UnseenStart::Resume),
        Just(UnseenStart::LocalWake),
        Just(UnseenStart::Fault),
    ];
    // The 0x00 lasts 250 ms.
    let before_poll_ms = prop_oneof![1u64..250, 0u64..5_000];
    let end = prop_oneof![
        3 => (stop(), any::<bool>())
            .prop_map(|(stop, reported)| ChargeEnd::Nova { stop, reported }),
        3 => any::<bool>().prop_map(|reported| ChargeEnd::OwnSleep { reported }),
        1 => Just(ChargeEnd::Reboot),
    ];
    let user_stop = prop_oneof![Just(Command::Pause), Just(Command::SetMode(Mode::Off))];
    prop_oneof![
        16 => op().prop_map(|op| match op {
            Op::RestartNova => Op::Crash(Crash {
                before_ms: 0,
                event: Blind::Nothing,
                after_ms: 0,
                off_not_stored: false,
            }),
            op => op,
        }),
        3 => crash().prop_map(Op::Crash),
        1 => any::<bool>().prop_map(Op::Gate),
        1 => Just(Op::LoseNextAt),
        1 => Just(Op::WakeThroughZero),
        4 => (start, before_poll_ms, 0u64..5_000, end, 20_000u64..32_000).prop_map(
            |(start, before_poll_ms, charge_ms, end, again_ms)| Op::UnseenCharge {
                start,
                before_poll_ms,
                charge_ms,
                end,
                again_ms,
            }
        ),
        3 => (
            proptest::option::weighted(0.4, user_stop),
            0u64..40_000,
            crash(),
            0u64..70_000,
        )
            .prop_map(|(stop, pause_ms, crash, run_ms)| Op::PauseThenCrash {
                stop,
                pause_ms,
                crash,
                run_ms,
            }),
        1 => prop_oneof![Just(0u64), 0u64..6_000]
            .prop_map(|crash_ms| Op::RefusedResumeThenCrash { crash_ms }),
    ]
}

/// [`op`] in mode Solar, mostly, with grid readings.
fn solar_op() -> impl Strategy<Value = Op> {
    let sun = prop_oneof![
        4 => (1_400i32..8_000).prop_map(Some),
        3 => (-6_000i32..1_380).prop_map(Some),
        1 => Just(None),
    ];
    let ms = prop_oneof![1 => 0u64..60_000, 2 => 95_000u64..400_000];
    prop_oneof![
        8 => (op(), 0u8..4).prop_map(|(op, normal)| match op {
            Op::Cmd(Command::SetMode(Mode::Normal)) if normal > 0 => {
                Op::Cmd(Command::SetMode(Mode::Solar))
            }
            // The harness reads the reboots, after which it judges the current, from the events.
            Op::Drain(_) | Op::Overflow(_) => Op::Advance(1_000),
            op => op,
        }),
        1 => Just(Op::Cmd(Command::Resume)),
        4 => (sun, ms).prop_map(|(spare_w, ms)| Op::Sun { spare_w, ms }),
        1 => prop::bool::weighted(0.8).prop_map(Op::SolarOption),
        1 => Just(Op::UnansweredResume),
    ]
}

/// [`solar_op`] plus the operations of change `m4-rfid`.
fn badge_op() -> impl Strategy<Value = Op> {
    let age_ms = prop_oneof![4 => Just(0u64), 1 => 900u64..1_100];
    let access = (prop::bool::weighted(0.9), any::<bool>());
    prop_oneof![
        10 => solar_op(),
        5 => (0u8..3, age_ms).prop_map(|(slot, age_ms)| Op::Tap { slot, age_ms }),
        1 => access.prop_map(|(required, remote)| Op::Access { required, remote }),
        1 => any::<bool>().prop_map(|remote| Op::FlipAccess { remote }),
        1 => (0u32..2).prop_map(Op::UpdateHold),
        1 => (0u8..3).prop_map(Op::RemoveBadge),
        1 => prop::bool::weighted(0.7).prop_map(Op::Reader),
        2 => prop::bool::weighted(0.6).prop_map(Op::Car),
    ]
}

/// [`badge_op`] plus the operations of change `m5-manual-start`.
fn start_op() -> impl Strategy<Value = Op> {
    let mode = prop_oneof![
        4 => Just(Mode::Normal),
        1 => Just(Mode::Solar),
        1 => Just(Mode::Scheduled),
        1 => Just(Mode::Off),
    ];
    prop_oneof![
        10 => badge_op(),
        3 => Just(Op::Cmd(Command::Resume)),
        2 => mode.prop_map(|mode| Op::Cmd(Command::SetMode(mode))),
        2 => prop::bool::weighted(0.8).prop_map(Op::ManualStart),
        1 => prop::bool::weighted(0.2).prop_map(|required| Op::Access { required, remote: true }),
        2 => prop::bool::weighted(0.6).prop_map(Op::Car),
        1 => Just(Op::Dip),
        2 => (0u64..70_000).prop_map(Op::Advance),
    ]
}

/// One operation, or a row too rare by chance: Normal during a charge from the sun, and a start
/// under a boot lock that may last.
fn start_ops() -> impl Strategy<Value = Vec<Op>> {
    let sun = (95_000u64..300_000).prop_map(|ms| {
        vec![
            Op::Cmd(Command::SetMode(Mode::Solar)),
            Op::Sun {
                spare_w: Some(5_000),
                ms,
            },
            Op::Cmd(Command::SetMode(Mode::Normal)),
        ]
    });
    let locked = (any::<bool>(), 0u64..20_000, 0u64..150_000).prop_map(|(car, before_ms, ms)| {
        vec![
            Op::Car(car),
            Op::Reboot {
                asleep: false,
                notice: true,
                boot_lock: true,
            },
            Op::Advance(before_ms),
            Op::Cmd(Command::Resume),
            Op::Advance(ms),
        ]
    });
    prop_oneof![
        40 => start_op().prop_map(|op| vec![op]),
        2 => sun,
        3 => locked,
    ]
}

/// One operation, or the row "if refused, nothing changes" of design D2, too rare by chance: the
/// badge of a paused charge during an update.
fn badge_ops() -> impl Strategy<Value = Vec<Op>> {
    let refused = (0u8..3, 0u64..40_000).prop_map(|(slot, ms)| {
        let tap = Op::Tap { slot, age_ms: 0 };
        vec![
            tap.clone(),
            Op::Advance(ms),
            Op::Cmd(Command::Pause),
            Op::Advance(ms),
            Op::UpdateHold(1),
            tap,
        ]
    });
    prop_oneof![
        40 => badge_op().prop_map(|op| vec![op]),
        1 => refused,
    ]
}

/// [`controller`] whose relay opens up to 3 s after a sleep.
fn crash_controller() -> impl Strategy<Value = FakeController> {
    let sleep_relay_ms = prop_oneof![1 => Just(0u64), 1 => 0u64..3_000];
    (controller(), sleep_relay_ms).prop_map(|(mut ctl, sleep_relay_ms)| {
        ctl.sleep_relay_ms = sleep_relay_ms;
        ctl
    })
}

/// Clock origin: 0, or within about 200 s of `u64::MAX`, so the saturating deadline paths
/// run from the first operation (the harness clock stops at `CLOCK_END_MS`).
fn origin() -> impl Strategy<Value = u64> {
    prop_oneof![
        3 => Just(0u64),
        1 => (u64::MAX - 200_000)..=(u64::MAX - 100_000),
    ]
}

/// One period of the `$GS`, and its reply.
const READ_MS: u64 = 6_000;

fn apply(h: &mut ChargerHarness, op: Op) {
    let live = !h.ctl.mute;
    // A boot-locked controller only serves RAPI and its button until `$SB`: `setup()`
    // loops on `ProcessInputs()` and `Update()` (delay timer, faults) does not run yet
    // (open_evse `main.cpp`, `BOOTLOCK`).
    let running = live && !h.ctl.boot_locked;
    match op {
        Op::Advance(ms) => h.advance(ms),
        Op::Cmd(cmd) => {
            // INV14, on the gates of this very ms.
            h.advance(0);
            // The model of the badges judges a Resume that needs none. A start waits for the
            // current, a plain Resume does not.
            let closed = h.ch.state(h.now).closed.without(Gate::Rfid);
            let starts = closed.contains(Gate::ManualStart)
                && closed
                    .iter()
                    .all(|gate| matches!(gate, Gate::ManualStart | Gate::BelowMinimum));
            let gates_open = closed.is_empty() || starts || h.waits_for_sun();
            let accepted = h.command(cmd).is_ok();
            assert!(
                cmd != Command::Resume || !accepted || gates_open,
                "{:?}",
                h.ch.state(h.now)
            );
        }
        Op::Sun { spare_w, ms } => {
            let end = h.now.saturating_add(ms);
            loop {
                let car_ma = match h.ctl.state {
                    0x03 => i32::from(h.ctl.capacity_a) * 1_000,
                    _ => 0,
                };
                h.ctl.gg_ma = Some(car_ma);
                let value = spare_w
                    .map(|w| car_ma * 230 - w * 1_000)
                    .ok_or(PayloadError::NotANumber);
                let grid = h.grid.as_mut().expect("the solar property");
                grid.readings[Quantity::GridPower.index()] = Some(RawReading::live(value, h.now));
                h.advance(end.saturating_sub(h.now).min(10_000));
                if h.now >= end || h.now >= CLOCK_END_MS {
                    break;
                }
            }
        }
        Op::UnansweredResume if running => {
            apply(h, Op::LocalSleep(Cause::Own));
            apply(
                h,
                Op::Sun {
                    spare_w: Some(3_000),
                    ms: 100_000,
                },
            );
            h.ctl.override_next("FE", Override::Mute);
            let _ = h.command(Command::Resume);
            let max_ma = h.installer_max_ma;
            h.set_installer_max(0);
            h.ctl.clear_overrides();
            h.advance(3_000);
            h.set_installer_max(max_ma);
        }
        Op::SolarOption(on) => {
            h.grid.as_mut().expect("the solar property").solar.enabled = on;
            h.inject(&[]);
        }
        // A dropped `Button { Resumed }` event would hide a resume decision from the
        // oracle: presses only while events are drained.
        Op::Press { long_press } if live && h.drain => {
            h.read_the_boot();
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
            let absent = h.ctl.button == FrontButton::Absent;
            let cause = if absent && cause == Cause::Button {
                Cause::Own
            } else {
                cause
            };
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
        // Every byte of this boot is lost: the link detects it (relock, voltage reset) at its next
        // `$GS` or `$GG`, and whatever comes from outside may come before. Only with the boot
        // lock: without it a reboot during a cut is undetectable by design (D5 residual risk,
        // covered by scenario tests), so the oracle cannot tell what Nova may know.
        Op::Reboot { .. } => {
            h.ctl.boot_lock_enabled = true;
            let _lost = h.ctl.boot(h.now, false);
            h.unread_boot_until_ms = h.now.saturating_add(READ_MS);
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
            advance_to_poll(h, before_poll_ms);
            h.ctl.drop_next_at = true;
            let _ = h.command(Command::SetMode(Mode::Normal));
            h.advance(before_poll_ms + stop_ms);
            stop_at_once(h, stop);
            h.advance(again_ms);
            let _ = h.command(Command::Resume);
        }
        Op::RestartNovaSettled => {
            h.ctl.drop_next_at = false;
            h.advance(250);
            // The off time can end in that wait, and Nova's `$FE` leave in its last ms.
            while h.ctl.next_event_ms().is_some() && h.now < CLOCK_END_MS {
                h.advance(250);
            }
            apply(h, Op::RestartNova);
        }
        Op::Crash(crash) => apply_crash(h, crash),
        Op::Gate(open) => h.set_installer_max(if open { 32_000 } else { 0 }),
        Op::WakeThroughZero if running => {
            h.ctl.wake_locally(h.now, local_wake_cause(h));
        }
        Op::UnseenCharge {
            start,
            before_poll_ms,
            charge_ms,
            end,
            again_ms,
        } => {
            charge_again(h);
            match start {
                UnseenStart::Fault => apply(h, Op::Fault),
                UnseenStart::Resume | UnseenStart::LocalWake => {
                    let _ = h.command(Command::Pause);
                    h.advance(MIN_OFF_MS);
                }
            }
            advance_to_poll(h, before_poll_ms);
            h.ctl.drop_next_at = true;
            match start {
                UnseenStart::Fault => {
                    h.ctl.recover_through_zero(h.now);
                }
                UnseenStart::Resume => {
                    let _ = h.command(Command::Resume);
                }
                UnseenStart::LocalWake => apply(h, Op::WakeThroughZero),
            }
            h.advance(250 + charge_ms);
            match end {
                ChargeEnd::Nova { stop, reported } => {
                    h.ctl.drop_next_at = !reported;
                    stop_at_once(h, stop);
                }
                ChargeEnd::OwnSleep { reported } => {
                    if matches!(h.ctl.state, 0x01..=0x03) {
                        let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
                        if reported {
                            h.inject(&bytes);
                        }
                    }
                }
                ChargeEnd::Reboot => {
                    let bytes = h.ctl.boot(h.now, false);
                    h.inject(&bytes);
                }
            }
            h.advance(again_ms);
            let _ = h.command(Command::Resume);
        }
        Op::PauseThenCrash {
            stop,
            pause_ms,
            crash,
            run_ms,
        } => {
            charge_again(h);
            h.set_installer_max(0);
            h.advance(pause_ms);
            if let Some(cmd) = stop {
                let _ = h.command(cmd);
            }
            apply_crash(h, crash);
            h.set_installer_max(32_000);
            h.advance(run_ms);
        }
        Op::RefusedResumeThenCrash { crash_ms } if running => {
            apply(h, Op::LocalSleep(Cause::Own));
            h.advance(MIN_OFF_MS + 1000);
            h.ctl.override_next("FE", Override::Nk(""));
            let _ = h.command(Command::Resume);
            h.set_installer_max(0);
            h.ctl.clear_overrides();
            h.advance(crash_ms);
            h.crash_nova();
            h.set_installer_max(32_000);
        }
        Op::StopWhileResyncing {
            gate,
            cut_ms,
            wake_ms,
            frames,
            run_ms,
        } => {
            if gate {
                charge_again(h);
                h.set_installer_max(0);
                h.advance(READ_MS);
            }
            h.ctl.mute = true;
            h.advance(cut_ms - wake_ms);
            let cause = local_wake_cause(h);
            h.ctl.wake_locally(h.now, cause);
            h.advance(wake_ms);
            if h.start_resync() {
                for _ in 0..frames {
                    if h.health() == Health::Syncing {
                        h.step();
                    }
                }
                stop_in_the_resync(h, cause);
            }
            h.inject(&[]);
            if gate {
                h.set_installer_max(32_000);
            }
            h.advance(run_ms);
        }
        Op::Tap { slot, age_ms } => {
            h.tap_at(slot, h.now.saturating_sub(age_ms));
        }
        Op::Access { required, remote } => h.set_access(required, remote),
        Op::FlipAccess { remote: true } => h.flip_remote_start(),
        Op::FlipAccess { remote: false } => h.flip_required(),
        Op::RemoveBadge(slot) => h.remove_badge(slot),
        Op::Reader(works) => h.badges.reader = works,
        Op::Car(there) if running => {
            h.ctl.awake_state = if there { 0x03 } else { 0x01 };
            let bytes = match h.ctl.state {
                0x01..=0x03 => h.ctl.wake_by_itself(h.now),
                0xFE => h.ctl.at_line(),
                _ => Vec::new(),
            };
            h.inject(&bytes);
        }
        Op::ManualStart(on) => h.set_manual_start(on),
        Op::Dip => {
            let settings = h.ch.settings();
            h.restart_nova_after_a_dip(settings);
        }
        _ => {}
    }
}

/// The controller stops by itself, if it is awake and the resync is not over. One case is not
/// judged, Nova's `$FS` unsettled at the drop (`lost_pause_before` in `charger_support`), and it is
/// checked to be that one. Nor is a stop where no press can act: Nova takes it for a vehicle plugged
/// in (change `m4-unlock-every-pause`, D1).
fn stop_in_the_resync(h: &mut ChargerHarness, cause: Cause) {
    if h.health() != Health::Syncing || !matches!(h.ctl.state, 0x01..=0x03) {
        return;
    }
    let known_asleep = h.ch.link().snapshot().state.map(|o| o.value) == Some(0xFE);
    let at = h.ctl.sleep_by_itself(h.now, cause);
    h.receive(&at);
    if known_asleep && h.no_press_acts() {
        h.cov.plug_in_resync = true;
    } else if known_asleep {
        let held = h.unexplained_sleep_held();
        let rc = h.ch.link().snapshot().run_command;
        let unsettled = rc.is_some_and(|rc| {
            rc.op == RunOp::Sleep
                && matches!(rc.outcome, RunOutcome::Pending | RunOutcome::Unconfirmed)
                && !rc.not_asleep_after_outcome
        });
        assert!(held || unsettled, "stop at {} not judged: {rc:?}", h.now);
        h.cov.stop_in_resync |= held;
        h.cov.stop_in_resync_left_out |= !held;
    }
}

/// Up to `before_poll_ms` before the next `$GS`.
fn advance_to_poll(h: &mut ChargerHarness, before_poll_ms: u64) {
    if let Some(read) = h.ch.link().snapshot().state {
        let poll_ms = read
            .observed_at_ms
            .saturating_add(u64::from(h.ch.link().config().polls.status_ms));
        h.advance(poll_ms.saturating_sub(before_poll_ms).saturating_sub(h.now));
    }
}

/// Nova pauses now; for Off and the gate, the cause ends at once and the off time holds.
fn stop_at_once(h: &mut ChargerHarness, stop: Stop) {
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
}

fn apply_crash(h: &mut ChargerHarness, c: Crash) {
    h.crash_nova_blind(c.before_ms, c.event, c.after_ms, c.off_not_stored);
}

/// The user turns everything on again: the controller charges, if it can, whatever came before.
fn charge_again(h: &mut ChargerHarness) {
    h.ctl.mute = false;
    h.ctl.drop_next_at = false;
    h.ctl.delay_timer_valid = false;
    h.set_installer_max(32_000);
    let _ = h.command(Command::SetMode(Mode::Normal));
    if !matches!(h.ctl.state, 0x01..=0x03) {
        h.advance(MIN_OFF_MS + 6_000);
        let _ = h.command(Command::Resume);
        h.advance(1_000);
    }
}

/// A press where it acts locally, else the start time of the delay timer.
fn local_wake_cause(h: &ChargerHarness) -> Cause {
    if h.button_is_local() {
        Cause::Button
    } else {
        Cause::Own
    }
}

/// Coverage: cases that exercised each path.
#[derive(Default, Debug)]
struct Counts {
    /// Cases judged to their end.
    cases: u32,
    /// Cases ended by a `$SB` that crossed an unseen reset.
    crossed_a_reset: u32,
    fe: u32,
    sb: u32,
    /// Cases with a display command.
    display: u32,
    fe_after_unexplained: u32,
    events_dropped: u32,
    temporary_active: u32,
    update_gate: u32,
    handover_applied: u32,
    handover_refused: u32,
    fe_after_handover: u32,
    fs_after_unseen_closure: u32,
    fe_solar: u32,
    fe_solar_after_unexplained: u32,
    stop_in_resync: u32,
    stop_in_resync_left_out: u32,
    plug_in_resync: u32,
    /// Cases with a badge start, a stop by badge, a remote start, a permission ended by an unplug,
    /// a wake for a badge, and a restart of its holder that a gate refused.
    badge: [u32; 6],
    /// Cases with a start by hand, by a change of the option or of the requirement and by mode
    /// Normal, one restored, one ended by an unplug, one without a car, and a wake for a start.
    start: [u32; 7],
    /// Cases per path of [`crash::Crashes::hits`].
    crashes: BTreeMap<&'static str, u32>,
}

impl Counts {
    /// What is not judged stays rare: 1 case of 270 000 measured.
    fn check_crossed_resets(&self) {
        let (ended, all) = (self.crossed_a_reset, self.cases + self.crossed_a_reset);
        eprintln!("ended by a `$SB` that crossed a reset: {ended} of {all} cases");
        assert!(ended * 1_000 <= all, "more than 0.1 % of the cases");
    }
}

fn run_case(
    ctl: FakeController,
    off: bool,
    origin: u64,
    ops: Vec<Op>,
    counts: &RefCell<Counts>,
) -> Result<(), TestCaseError> {
    run_harness(harness(ctl, off, origin), ops, counts)
}

fn harness(ctl: FakeController, off: bool, origin: u64) -> ChargerHarness {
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
    h
}

fn run_harness(
    mut h: ChargerHarness,
    ops: Vec<Op>,
    counts: &RefCell<Counts>,
) -> Result<(), TestCaseError> {
    h.start();
    for op in ops {
        // A frozen clock reads nothing more from the controller: oracles built on what the
        // controller did would no longer match what Nova could see.
        if h.now >= CLOCK_END_MS {
            break;
        }
        apply(&mut h, op);
        // Which of a pause and a tap came last is not told by the same ms.
        if h.badges.is_followed() {
            h.advance(1);
        }
        if h.crossed_a_reset {
            counts.borrow_mut().crossed_a_reset += 1;
            return Ok(());
        }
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
        let bound_ma = h
            .current_bound_ma()
            .min(h.solar_cap_ma().unwrap_or(u32::MAX));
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
            || h.badges.missing()
            || h.start_is_missing();
        prop_assert!(
            !(must_stop && matches!(state, 0x02 | 0x03)),
            "controller in state {:#04x} while it must be stopped (off {}, bound {} mA, user \
             pause {:?})",
            state,
            h.mode_off,
            bound_ma,
            h.user_pause_truth()
        );
    }
    let mut c = counts.borrow_mut();
    c.cases += 1;
    c.fe += u32::from(h.cov.fe);
    c.sb += u32::from(h.cov.sb);
    c.display += u32::from(!h.display.sent.is_empty());
    c.fe_after_unexplained += u32::from(h.cov.fe_after_unexplained);
    c.events_dropped += u32::from(h.cov.events_dropped);
    c.temporary_active += u32::from(h.cov.temporary_active);
    c.update_gate += u32::from(h.cov.update_gate);
    c.handover_applied += u32::from(h.cov.handover_applied);
    c.handover_refused += u32::from(h.cov.handover_refused);
    c.fe_after_handover += u32::from(h.cov.fe_after_handover);
    c.fs_after_unseen_closure += u32::from(h.cov.fs_after_unseen_closure);
    c.fe_solar += u32::from(h.cov.fe_solar);
    c.fe_solar_after_unexplained += u32::from(h.cov.fe_solar_after_unexplained);
    c.stop_in_resync += u32::from(h.cov.stop_in_resync);
    c.stop_in_resync_left_out += u32::from(h.cov.stop_in_resync_left_out);
    c.plug_in_resync += u32::from(h.cov.plug_in_resync);
    let b = &h.badges;
    let seen = [b.started, b.stopped, b.remote, b.left, b.woken, b.refused];
    for (count, seen) in c.badge.iter_mut().zip(seen) {
        *count += u32::from(seen > 0);
    }
    let s = &h.starts;
    let seen = [
        s.by_hand,
        s.by_change,
        s.by_mode,
        s.restored,
        s.left,
        s.expired,
        s.woken,
    ];
    for (count, seen) in c.start.iter_mut().zip(seen) {
        *count += u32::from(seen > 0);
    }
    for what in h.crashes.iter().flat_map(|crashes| &crashes.hits) {
        *c.crashes.entry(what).or_default() += 1;
    }
    Ok(())
}

#[test]
fn scenario_arbitrary_control_sequences() {
    let config = Config {
        cases: cases(),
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
    c.check_crossed_resets();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    // Minimums at about 60 % of the shares measured over 10 000 cases (13.5, 10.6, 2.3,
    // 24.8 and 7.0 %): a strategy change that starves a path fails here.
    let shares = [
        ("$FE", pct(c.fe), 8.0),
        ("$SB", pct(c.sb), 6.0),
        (
            "$FE ending an unexplained stop",
            pct(c.fe_after_unexplained),
            1.2,
        ),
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

/// Change `m4-controller-display` task 1.1, 5 000 cases: see the module documentation.
#[test]
fn scenario_arbitrary_control_sequences_with_a_display() {
    let config = Config {
        cases: cases() / 2,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        any::<bool>(),
        origin(),
        prop::collection::vec(op(), 1..40),
        any::<(bool, bool, u64)>(),
    );
    let result = runner.run(
        &strategy,
        |(mut ctl, off, origin, ops, (every_turn, failures, seed))| {
            ctl.display.failures = failures.then_some(seed);
            let mut h = harness(ctl, off, origin);
            h.display.screen = Some(if every_turn {
                changing_screen(seed)
            } else {
                any_screen(seed)
            });
            run_harness(h, ops, &counts)
        },
    );
    if let Err(e) = result {
        panic!("{e}");
    }
    let c = counts.into_inner();
    c.check_crossed_resets();
    assert!(c.fe > 0 && c.sb > 0, "no start in {} cases", c.cases);
    assert!(
        c.display > c.cases * 9 / 10,
        "display commands in {} cases of {}",
        c.display,
        c.cases
    );
}

/// Change `m2-stop-while-resyncing` task 1.2, 2 000 cases: see the module documentation.
#[test]
fn scenario_stops_during_a_resync_are_held() {
    let config = Config {
        cases: cases() / 5,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        any::<bool>(),
        origin(),
        prop::collection::vec(resync_op(), 1..40),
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
    c.check_crossed_resets();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    let (share, left_out) = (pct(c.stop_in_resync), pct(c.stop_in_resync_left_out));
    let plugs = pct(c.plug_in_resync);
    eprintln!(
        "coverage over {} cases: a stop in a resync: {share:.1} %, one taken for a plug: \
         {plugs:.1} %, one left out: {left_out:.1} %",
        c.cases
    );
    // About 60 % of the shares measured over 2 000 cases (29.6 and 32.3 %).
    assert!(share >= 17.0, "coverage: {share:.1} % < 17 %");
    assert!(plugs >= 19.0, "coverage: {plugs:.1} % < 19 %");
}

/// Change `m2-solar-divert` task 3.5, 5 000 cases: see the module documentation.
#[test]
fn scenario_mode_solar_ends_no_stop() {
    let config = Config {
        cases: cases() / 2,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        prop_oneof![1 => Just(Mode::Off), 1 => Just(Mode::Normal), 4 => Just(Mode::Solar)],
        origin(),
        prop::collection::vec(solar_op(), 1..40),
    );
    let result = runner.run(&strategy, |(ctl, mode, origin, ops)| {
        run_harness(solar_harness(ctl, mode, origin), ops, &counts)
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, (ctl, mode, origin, ops))) => panic!(
            "Test failed: {reason}.\nminimal failing input: ctl = {ctl:#?}, mode = {mode:?}, \
             origin = {origin}, ops = {ops:#?}\n\tsuccesses: 0"
        ),
        Err(e) => panic!("{e}"),
    }
    let c = counts.into_inner();
    c.check_crossed_resets();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    // Minimums at about 60 % of the shares measured over 5 000 cases (44.7 and 10.3 %).
    let shares = [
        ("$FE in mode Solar", pct(c.fe_solar), 26.0),
        (
            "$FE in mode Solar ending an unexplained stop",
            pct(c.fe_solar_after_unexplained),
            6.0,
        ),
    ];
    eprintln!("coverage over {} cases:", c.cases);
    for (what, share, _) in shares {
        eprintln!("  {what}: {share:.1} %");
    }
    for (what, share, min) in shares {
        assert!(share >= min, "coverage of {what}: {share:.1} % < {min} %");
    }
}

/// [`harness`] with the solar option on and a grid meter.
fn solar_harness(ctl: FakeController, mode: Mode, origin: u64) -> ChargerHarness {
    let settings = UserSettings {
        mode,
        ..normal(32_000)
    };
    let mut h = ChargerHarness::new(config(), settings, ctl);
    h.now = origin;
    h.nova_start_ms = origin;
    h.mode_off = mode == Mode::Off;
    h.ctl.hb_last_pulse_ms = origin;
    let mut grid = Grid::new(Shedding::DISABLED);
    grid.solar.enabled = true;
    grid.configured = 1 << Quantity::GridPower.index();
    h.grid = Some(grid);
    h
}

/// Change `m4-rfid` task 2.3b, 5 000 cases: see the module documentation.
#[test]
fn scenario_no_wake_without_a_badge() {
    let config = Config {
        cases: cases() / 2,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        prop_oneof![1 => Just(Mode::Off), 3 => Just(Mode::Normal), 2 => Just(Mode::Solar)],
        origin(),
        any::<(bool, bool)>(),
        prop::collection::vec(badge_ops(), 1..40),
    );
    let result = runner.run(
        &strategy,
        |(mut ctl, mode, origin, (ev_flag, remote), ops)| {
            ctl.ev_flag = ev_flag;
            let mut h = solar_harness(ctl, mode, origin);
            h.set_access(true, remote);
            run_harness(h, ops.concat(), &counts)
        },
    );
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => {
            panic!("Test failed: {reason}.\nminimal failing input: {input:#?}")
        }
        Err(e) => panic!("{e}"),
    }
    let c = counts.into_inner();
    c.check_crossed_resets();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    let [started, stopped, remote, left, woken, refused] = c.badge.map(pct);
    // Minimums at about 60 % of the shares measured over 5 000 cases (66.3, 27.0, 2.0, 8.6, 38.4,
    // 8.8 %).
    let shares = [
        ("a badge start", started, 39.0),
        ("a stop by badge", stopped, 16.0),
        ("a remote start", remote, 1.2),
        ("a permission ended by an unplug", left, 5.0),
        ("a wake by badge", woken, 23.0),
        ("a refused restart", refused, 5.0),
    ];
    eprintln!("coverage over {} cases:", c.cases);
    for (what, share, _) in shares {
        eprintln!("  {what}: {share:.1} %");
    }
    for (what, share, min) in shares {
        assert!(share >= min, "coverage of {what}: {share:.1} % < {min} %");
    }
}

/// Change `m5-manual-start` task 1.11, 5 000 cases: see the module documentation.
#[test]
fn scenario_no_wake_without_a_start() {
    let config = Config {
        cases: cases() / 2,
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        controller(),
        prop_oneof![1 => Just(Mode::Off), 4 => Just(Mode::Normal), 1 => Just(Mode::Solar)],
        origin(),
        (
            any::<bool>(),
            prop::bool::weighted(0.8),
            prop::bool::weighted(0.2),
            proptest::option::weighted(0.7, prop::bool::weighted(0.3)),
        ),
        prop::collection::vec(start_ops(), 1..40),
    );
    let result = runner.run(
        &strategy,
        |(mut ctl, mode, origin, (ev_flag, option, badge, stored), ops)| {
            ctl.ev_flag = ev_flag;
            let mut h = solar_harness(ctl, mode, origin);
            h.set_access(badge, true);
            h.set_manual_start(option);
            // The first run of this test finds both in the storage.
            if stored.is_some() {
                h.starts.stored_instead = stored;
                let settings = h.ch.settings();
                h.restart_nova(settings);
            }
            run_harness(h, ops.concat(), &counts)
        },
    );
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => {
            panic!("Test failed: {reason}.\nminimal failing input: {input:#?}")
        }
        Err(e) => panic!("{e}"),
    }
    let c = counts.into_inner();
    c.check_crossed_resets();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    let [by_hand, by_change, by_mode, restored, left, expired, woken] = c.start.map(pct);
    // Minimums at about 60 % of the shares measured over 5 000 cases (25.6, 71.0, 6.9, 23.6, 32.1,
    // 0.4, 15.2 %).
    let shares = [
        ("a start by hand", by_hand, 15.0),
        ("a start by a change of the options", by_change, 42.0),
        ("a start by mode Normal", by_mode, 4.0),
        ("a start kept across a restart", restored, 14.0),
        ("a start ended by an unplug", left, 19.0),
        ("a start without a car", expired, 0.1),
        ("a wake for a start", woken, 9.0),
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
        cases: cases(),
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
    c.check_crossed_resets();
    let pct = |n: u32| f64::from(n) * 100.0 / f64::from(c.cases.max(1));
    // Minimums at about 60 % of the shares measured over 10 000 cases (89.6, 34.0, 23.6 and
    // 12.7 %). In mode Off nothing tells whether the hint was used: not counted.
    let shares = [
        ("update gate closed", pct(c.update_gate), 50.0),
        ("hand-over applied", pct(c.handover_applied), 20.0),
        ("hand-over refused", pct(c.handover_refused), 14.0),
        ("$FE after a hand-over", pct(c.fe_after_handover), 7.5),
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
        cases: cases(),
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
    c.check_crossed_resets();
    let share = f64::from(c.fs_after_unseen_closure) * 100.0 / f64::from(c.cases.max(1));
    eprintln!(
        "coverage over {} cases: $FS after an unseen closure: {share:.1} %",
        c.cases
    );
    // About 60 % of the share measured over 10 000 cases (24.3 %).
    assert!(share >= 14.0, "coverage: {share:.1} % < 14 %");
}

/// Seed 28c5d201: the off time ends in the last ms of the wait of [`Op::RestartNovaSettled`], so
/// Nova's `$FE` leaves in that ms. The restart waits for its closure: the new run must not start
/// on the 0x00 of a wake it did not send (design D7, accepted residual).
#[test]
fn settled_restart_waits_for_a_wake_sent_in_the_last_ms_of_its_wait() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
    let mut h = harness(ctl, false, 0);
    h.start();
    apply(
        &mut h,
        Op::UnseenClosure {
            before_poll_ms: 60,
            stop_ms: 190,
            stop: Stop::Gate,
            again_ms: 29_750,
        },
    );
    let (from, wait_end) = (h.sent.len(), h.now + 250);
    apply(&mut h, Op::RestartNovaSettled);
    let fe = h.index_of(from, "FE").expect("the `$FE` of the old run");
    assert_eq!(h.sent[fe].at_ms, wait_end);
    assert_eq!(h.nova_start_ms, wait_end + 250);
    assert_eq!(h.first_seen_state, Some(0x03), "the relay closed before");
    apply(&mut h, Op::Cut(3000));
    // The harness judges the next `$FE`.
    apply(
        &mut h,
        Op::UnseenClosure {
            before_poll_ms: 1,
            stop_ms: 0,
            stop: Stop::Off,
            again_ms: 20_000,
        },
    );
}

/// Change `m2-pause-across-restart` task 1.2 (P6, P7, P9, P11), 10 000 cases: whatever happens
/// around a crash of Nova, the next run ends no stop that is not Nova's own pause, and no relay
/// closes within the minimum off time of an opening that Nova was told of.
#[test]
fn scenario_nova_crashes_never_end_a_stop_that_is_not_novas() {
    let config = Config {
        cases: cases(),
        source_file: Some(file!()),
        ..Config::default()
    };
    let mut runner = TestRunner::new(config);
    let counts = RefCell::new(Counts::default());
    let strategy = (
        crash_controller(),
        any::<bool>(),
        origin(),
        prop::collection::vec(crash_op(), 1..40),
    );
    let result = runner.run(&strategy, |(ctl, off, origin, ops)| {
        let mut h = harness(ctl, off, origin);
        h.judge_crashes();
        run_harness(h, ops, &counts)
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
    c.check_crossed_resets();
    eprintln!("coverage over {} cases:", c.cases);
    for (what, n) in &c.crashes {
        eprintln!("  {what}: {n}");
    }
    // At about 60 % of the least count of twelve runs of 10 000 cases.
    for (what, min) in [
        ("$FE after a takeover", 1080),
        ("crash: Nova's pause, not offered", 1960),
        ("crash: pause offered, awake at the start", 454),
        ("crash: pause offered, nothing while down", 1160),
        ("crash: pause offered, then a stop while down", 650),
        ("crash: stopped by a user or the controller", 4280),
        ("crash: pause offered, no button", 830),
        ("opening: closure read", 2280),
        ("opening: only Nova's own wake known", 540),
        ("opening: Nova's own wake, 0xFE read before and after", 125),
        ("opening: only the fault read", 300),
        ("opening: only the 0x00 of a local wake read", 44),
        (
            "opening: only the fault or the 0x00 read, and no relay flag",
            118,
        ),
        ("opening: only the relay flag of the sleep read", 62),
    ] {
        let n = c.crashes.get(what).copied().unwrap_or(0);
        assert!(n >= min, "{what}: {n} cases < {min}");
    }
}

/// R7 of `m2-pause-across-restart` (CI 53155113939, "pause offered at 30250"): the controller woke and
/// stopped by itself between two `$GS`, and the report of the wake is lost. Every reading says 0xFE:
/// Nova takes the sleep for its own pause, and ends it after a crash too. The `$SB` that released the
/// boot lock before that wake tells Nova nothing of it ([`UNSEEN_STOP`]). One reading of the wake, its
/// 0x00 is enough, and the stop is held, over the crash too.
#[test]
fn only_a_stop_whose_wake_no_reading_shows_is_taken_for_novas_pause() {
    for locked in [false, true] {
        // The 0x00 of the wake lasts 250 ms.
        for (before_poll_ms, read) in [(5_000, false), (251, false), (249, true), (1, true)] {
            let case = format!("locked: {locked}, woken {before_poll_ms} ms before a `$GS`");
            let mut ctl = FakeController::charging_v9();
            ctl.at_events = true;
            ctl.boot_lock_enabled = locked;
            ctl.button = FrontButton::Obeys;
            let mut h = harness(ctl, false, 0);
            h.judge_crashes();
            h.start();
            let _ = h.command(Command::SetMode(Mode::Off));
            if locked {
                let boot = h.ctl.boot(h.now, false);
                h.inject(&boot);
            }
            h.advance(MIN_OFF_MS + READ_MS);
            assert_eq!(h.count(0, "SB"), usize::from(locked), "{case}");
            advance_to_poll(&mut h, before_poll_ms);
            h.set_installer_max(0);
            let _ = h.command(Command::SetMode(Mode::Normal));
            assert!(h.ch.own_pause_to_hand_over(), "{case}");

            h.ctl.drop_next_at = true;
            assert!(h.ctl.wake_locally(h.now, Cause::Own), "{case}");
            h.advance(250);
            assert_eq!(h.ctl.state, 0x03, "{case}");
            // The harness judges the offer after each exchange, and the `$FE`.
            let stop = h.ctl.sleep_by_itself(h.now, Cause::Own);
            h.inject(&stop);
            assert_eq!(h.unexplained_sleep_held(), read, "{case}");

            let from = h.sent.len();
            assert_eq!(h.crash_nova(), !read, "{case}");
            h.set_installer_max(32_000);
            h.advance(2 * MIN_OFF_MS);
            assert_eq!(h.count(from, "FE"), usize::from(!read), "{case}");
            let hits = h.crashes.map(|c| c.hits).unwrap_or_default();
            assert_eq!(hits.contains(UNSEEN_STOP), !read, "{case}");
        }
    }
}

/// The edge of the exclusion `STOP_DURING_WAKE` (design R8): the stop, a press or the delay
/// timer, counts only before the reply timeout of a `$FE` that got no answer. 2.5 s after it,
/// the stop is still judged. And that of `WAKE_SENT_AGAIN` (its third case): only if that `$FE`
/// closed the relay and the `$AT fe` of the stop is lost too.
#[test]
fn only_a_stop_before_the_reply_timeout_of_a_wake_is_excluded() {
    // The `$FE` is lost after a press woke the controller, or only its answer is.
    for woken_by_a_press in [false, true] {
        for cause in [Cause::Button, Cause::Own] {
            for reported in [true, false] {
                for (stop_ms, excluded) in [(300, true), (1000, true), (1999, true), (2500, false)]
                {
                    judge_a_stop_after_a_lost_wake(
                        woken_by_a_press,
                        cause,
                        reported,
                        stop_ms,
                        excluded,
                    );
                }
            }
        }
    }
}

fn judge_a_stop_after_a_lost_wake(
    woken_by_a_press: bool,
    cause: Cause,
    reported: bool,
    stop_ms: u64,
    excluded: bool,
) {
    let case = format!(
        "woken by a press: {woken_by_a_press}, {cause:?} at {stop_ms} ms, reported: {reported}"
    );
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let mut h = harness(ctl, false, 0);
    h.judge_crashes();
    h.start();
    let _ = h.command(Command::Pause);
    h.advance(MIN_OFF_MS + 5000);
    h.ctl.drop_next_at = true;
    if woken_by_a_press {
        h.ctl.wake_locally(h.now, Cause::Button);
        h.advance(300);
        h.ctl.override_next("FE", Override::Mute);
    } else {
        h.ctl.override_next("FE", Override::ReplyLost);
    }
    let _ = h.command(Command::Resume);
    h.advance(stop_ms);
    assert_eq!(h.ctl.state, 0x03, "{case}");
    let at = h.ctl.sleep_by_itself(h.now, cause);
    if reported {
        h.inject(&at);
    }
    assert_eq!(h.unexplained_sleep_held(), !excluded, "{case}");
    // The frame check judges every later `$FE`.
    h.advance(60_000);
    let hits = h.crashes.map(|c| c.hits).unwrap_or_default();
    assert_eq!(hits.contains(STOP_DURING_WAKE), excluded, "{case}");
    let sent_again = excluded && !reported && !woken_by_a_press;
    assert_eq!(hits.contains(WAKE_SENT_AGAIN), sent_again, "{case}");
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
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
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
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
        Op::Advance(MIN_OFF_MS - 6512),
        reboot_lost,
        Op::Advance(READ_MS),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
}

/// Regression (task 6.7 (b), "SB at 161000 ends an external stop of 160000 without a
/// resume"): Nova's last reading was 0xFE (a local sleep), a resume was accepted during a
/// cut, and the controller rebooted unseen into 0x00 (boot lock). A press slept it again
/// (`$AT fe`, read while the link was down, unchanged for Nova) before a second unseen
/// reboot. An `$AT FE` received while the link is down is a sleep of the controller's
/// own: an unexplained stop, so the resume has no effect and no `$SB` follows.
#[test]
fn regression_button_sleep_after_lost_reboot_cancels_stale_resume() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
        Op::Press { long_press: false },
        reboot_lost,
        Op::Advance(READ_MS),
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
/// sleep is an unexplained stop.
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
            Op::Advance(READ_MS),
            press.clone(),
            press.clone(),
            Op::Advance(60_000),
            normal.clone(),
        ],
        vec![
            lost_reboot,
            Op::Advance(READ_MS),
            press.clone(),
            normal,
            press,
            Op::Advance(60_000),
        ],
    ] {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        ctl.boot_lock_enabled = false;
        ctl.button = FrontButton::Kept;
        let counts = RefCell::new(Counts::default());
        run_case(ctl, true, 0, ops, &counts).unwrap();
    }
}

/// Nova's own pause, then a reboot into the boot lock unseen on a cut line, which is back at
/// t = 6000 ms: Nova still takes the controller for asleep, and its resync at 12000 ms shows the
/// reboot. Then the user presses the button, `gaps_ms` apart.
fn presses_after_an_unseen_reboot(gaps_ms: &[u64]) -> ChargerHarness {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let mut h = harness(ctl, true, 0);
    h.start();
    let _ = h.command(Command::SetMode(Mode::Normal));
    h.ctl.mute = true;
    let _lost = h.ctl.boot(h.now, false);
    h.advance(6000);
    h.ctl.mute = false;
    for gap_ms in gaps_ms {
        h.advance(*gap_ms);
        let bytes = h.ctl.press_button(h.now, false);
        h.inject(&bytes);
    }
    h
}

/// Seed 7fbd1054, and presses further apart: the second press undoes the stop of the first
/// before a `$GS` reads it. The user's last word is a wake, and Nova releases the boot lock.
#[test]
fn a_stop_undone_by_a_press_before_nova_read_it_is_not_held() {
    for gap_ms in [0, 1, 300, 3000, 5999] {
        let mut h = presses_after_an_unseen_reboot(&[0, gap_ms]);
        assert!(!h.unexplained_sleep_held(), "{gap_ms} ms apart");
        // The harness judges the `$SB`.
        h.advance(60_000);
        assert_eq!(h.count(0, "SB"), 1, "{gap_ms} ms apart");
        assert_eq!(h.ctl.state, 0x03, "{gap_ms} ms apart");
    }
}

/// The other side: a stop that is the last local action, or that Nova read before a press undid
/// it, is held. Nova sends no `$SB`, and the oracle refuses one.
#[test]
fn a_stop_that_is_the_last_press_or_was_read_is_held() {
    for gaps_ms in [&[0][..], &[0, 0, 0], &[0, 1000, 1000], &[0, 7000]] {
        let mut h = presses_after_an_unseen_reboot(gaps_ms);
        assert!(h.unexplained_sleep_held(), "{gaps_ms:?}");
        h.advance(60_000);
        assert_eq!(h.count(0, "SB") + h.count(0, "FE"), 0, "{gaps_ms:?}");
        assert!(h.unexplained_sleep_held(), "{gaps_ms:?}");
        let judged = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.check_frame("SB")));
        let refused = judged.expect_err("an `$SB` that ends the stop");
        let why = refused.downcast_ref::<String>().expect("a message");
        assert!(why.contains("during the user pause"), "{gaps_ms:?}: {why}");
    }
}

/// A v9 controller whose button acts locally.
fn local_button() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
    ctl
}

/// Change `m2-stop-while-resyncing`: Nova's gate pause, a wake lost on a cut line, and a local
/// stop during the resync. The frame check judges the `$FE` that must not follow.
#[test]
fn a_stop_in_the_resync_after_a_cut_is_held() {
    for frames in 0..5 {
        let ops = vec![
            Op::StopWhileResyncing {
                gate: true,
                cut_ms: 20_000,
                wake_ms: 5_000,
                frames,
                run_ms: 0,
            },
            Op::Advance(180_000),
        ];
        let counts = RefCell::new(Counts::default());
        run_case(local_button(), false, 0, ops, &counts).unwrap();
        assert_eq!(counts.into_inner().stop_in_resync, 1, "{frames} frames");
    }
}

/// CI run 51883666663: Nova's `$FS` is lost and the controller sleeps by itself, then it wakes on a
/// cut line and stops in the resync. The late `$AT 03` of the wake comes in the same chunk as the
/// `$AT fe` of the stop: Nova reads both, so the stop is held and the frame check judges the
/// `$FE` that must not follow. Without that `$AT 03`, nothing tells the stop from the lost `$FS`:
/// the one case left out.
#[test]
fn a_stop_in_the_resync_after_a_lost_pause_is_held_if_its_wake_was_read() {
    for wake_read in [true, false] {
        let mut ctl = local_button();
        ctl.late_at = true;
        let mut ops = vec![Op::LostPauseThenLocalSleep {
            cut_ms: 500,
            read_ms: 0,
        }];
        if !wake_read {
            ops.push(Op::LoseNextAt);
        }
        ops.extend([
            Op::StopWhileResyncing {
                gate: false,
                cut_ms: 25_500,
                wake_ms: 250,
                frames: 0,
                run_ms: 0,
            },
            Op::Advance(180_000),
        ]);
        let counts = RefCell::new(Counts::default());
        run_case(ctl, false, 0, ops, &counts).unwrap();
        let c = counts.into_inner();
        assert_eq!(
            (c.stop_in_resync, c.stop_in_resync_left_out, c.fe),
            if wake_read { (1, 0, 0) } else { (0, 1, 1) },
            "wake read: {wake_read}"
        );
    }
}

/// Without a button: Nova's accepted `$FS`, a wake, and a cut in which the controller stops by itself
/// (its `$AT fe` comes through) and wakes again. The first reading after the cut does not show who woke
/// it, so the pause stays; the end of the case judges that the controller is stopped.
#[test]
fn a_stop_reported_in_a_cut_outlasts_a_wake_in_the_same_cut() {
    let mut ctl = local_button();
    ctl.button = FrontButton::Absent;
    let stop_while_resyncing = |cut_ms, wake_ms, frames, run_ms| Op::StopWhileResyncing {
        gate: false,
        cut_ms,
        wake_ms,
        frames,
        run_ms,
    };
    let ops = vec![
        stop_while_resyncing(17_000, 0, 0, 2_689),
        Op::Cut(4_311),
        Op::LocalWake,
        Op::LostPauseThenLocalSleep {
            cut_ms: 1_263,
            read_ms: 737,
        },
        stop_while_resyncing(23_430, 250, 5, 0),
    ];
    run_case(ctl, false, 0, ops, &RefCell::new(Counts::default())).unwrap();
}

/// The oracle counts a sleep read in that resync as read: a press that undoes it with nothing on
/// the wire comes too late (see [`a_stop_that_is_the_last_press_or_was_read_is_held`]).
#[test]
fn a_stop_read_in_the_resync_after_a_cut_is_held_after_a_silent_press() {
    let mut h = harness(local_button(), false, 0);
    h.start();
    h.set_installer_max(0);
    h.advance(MIN_OFF_MS);
    h.ctl.mute = true;
    h.advance(20_000);
    h.ctl.boot_lock_enabled = true;
    let _lost = h.ctl.boot(h.now, false);
    assert!(h.start_resync());
    let at = h.ctl.press_button(h.now, false);
    h.receive(&at);
    assert_eq!(h.health(), Health::Syncing);
    assert!(h.ctl.press_button(h.now, false).is_empty());
    assert_eq!(h.ctl.state, 0x00);
    assert!(h.unexplained_sleep_held());
    h.set_installer_max(32_000);
    h.advance(180_000);
    assert_eq!(h.count(0, "SB") + h.count(0, "FE"), 0);
}

/// Regression (task 6.7 verification, "SB at 60000 ends an external stop of 26000 without
/// a resume"): Nova's accepted `$FS` holds a boot-locked controller asleep; a press wakes it
/// into 0x00, Nova reads the 0x00, and a second press sleeps it again. The 0x00 read after
/// the `$FS` outcome shows the controller left that sleep, so the new one is the user's and
/// Normal does not resume it.
#[test]
fn regression_button_sleep_after_a_seen_button_wake_is_held() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
    let ops = vec![
        Op::Advance(5960),
        Op::Reboot {
            asleep: false,
            notice: false,
            boot_lock: false,
        },
        Op::Advance(READ_MS),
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
/// latches an unexplained stop although Nova's last reading was 0xFE already, so the dwell
/// resume does not send `$SB` over it.
#[test]
fn regression_sleep_reported_while_down_after_an_undetectable_reboot() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
    let lost_reboot = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let ops = vec![
        Op::InstallerMax(0),
        lost_reboot.clone(),
        Op::Advance(READ_MS),
        Op::Mute(true),
        Op::Advance(1662),
        Op::Advance(3338),
        Op::Mute(false),
        Op::InstallerMax(6000),
        lost_reboot,
        Op::Advance(READ_MS),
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
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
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
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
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

/// Regression (CI 48844887270, a `$FE` at 65000 for a stop at 5000 that no resume had ended): on a cut line Nova's user-pause `$FS` is lost; the line comes back and, in the
/// same ms, a press sleeps the charging controller. Its `$AT FE` reaches Nova with that
/// `$FS` still pending, which reads the same as the `$FS` with its reply lost: the sleep is
/// Nova's (spec "Pause ownership survives a link cut", design D5 "Attribution"), and Off → Normal
/// may resume it once the minimum off time has run. The oracle ordered run frames against
/// transitions by ms only, so a `$FS` sent in the press's ms did not count as before it.
/// Either way it is a user pause (change `m4-unlock-every-pause`, D1), which Off → Normal ends once.
#[test]
fn regression_press_right_after_a_lost_user_pause_is_a_user_pause() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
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
    let mut h = ChargerHarness::new(config(), normal(32_000), ctl.clone());
    h.start();
    for op in before_off.clone() {
        apply(&mut h, op);
    }
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(
        h.status(),
        by_nova(PauseCause::UserPause),
        "a user pause, whoever caused the sleep"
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
    assert_eq!(
        counts.into_inner().fe,
        1,
        "Off → Normal must resume the pause with one $FE"
    );
}

/// Off → Normal after an unexplained stop, deferred by the minimum off time, a gate that closes before
/// the `$FE` (silent line) and reopens, then a reboot into the boot lock. The resume is final (change
/// `m4-unlock-every-pause`, D2): the charge starts once after the dwell, and again after the reboot.
#[test]
fn regression_deferred_resume_cancelled_by_a_gate_starts_after_the_dwell() {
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
    assert_eq!((c.fe, c.sb), (1, 1));
}

/// Regression (seed 61026e16, "SB at 41000 ends an external stop of 10000 without a
/// resume"): Nova's mode-Off `$FS` is lost on a cut line and the controller's own sleep
/// right after the line comes back is read as that `$FS` (D5 "Attribution"). The
/// controller then reboots unseen into its boot lock and, before the link (down since the
/// `$FS` timed out) resyncs, a press sleeps it and a second one wakes it into 0x00. The
/// press's `$AT FE` shows the boot lock again: the `$FS` belongs to the previous boot, so
/// the sleep is not explained, and the 0x00 read after the resync does not end it: `$FS`, and no
/// `$SB`.
#[test]
fn regression_relocked_sleep_reported_while_down_is_held() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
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
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), charger_support::BY_USER);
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
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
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
    ctl.button = FrontButton::Obeys;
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
        Op::Advance(READ_MS),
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

/// A `Resume` ends an unexplained stop, its `$FE` is lost on a cut line (no final answer), and the
/// controller reboots unseen into its boot lock. The gate closed by the detected reboot leaves Nova's
/// own pause (change `m4-unlock-every-pause`, D2): the lock is released after the dwell.
#[test]
fn a_lost_fe_then_an_unseen_reboot_starts_after_the_dwell() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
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
        Op::Advance(READ_MS),
        Op::Mute(false),
        Op::Advance(70_000),
    ];
    let counts = RefCell::new(Counts::default());
    run_case(ctl, false, 0, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().sb, 1);
}

/// Regression (seed b899a650, "FE at 165000 with 32 A set, cap 6000 mA", and "FE at 660818 with 32 A
/// set, cap 9000 mA" before proptest shrank it): the controller resets unseen into its boot lock, at
/// its stored maximum, and a resume comes before the next reading. The current of the target was
/// applied to the boot before, so `$SB` left alone and the charge started at 32 A (task 1.12).
#[test]
fn regression_resume_right_after_an_unseen_reset_starts_at_the_solar_current() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.late_at = true;
    ctl.boot_lock_enabled = false;
    ctl.button = FrontButton::Kept;
    let sun = |spare_w| Op::Sun {
        spare_w: Some(spare_w),
        ms: 31_000,
    };
    let unseen_reset = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let ops = vec![
        Op::UnansweredResume,
        sun(2_760),
        unseen_reset.clone(),
        sun(1_400),
        unseen_reset,
        Op::Cmd(Command::Resume),
    ];
    let counts = RefCell::new(Counts::default());
    run_harness(solar_harness(ctl, Mode::Solar, 0), ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Regression (seed d4832fb0, "SB at 38001 ends an external stop of 6002 without a resume"):
/// Nova restarts with the update hand-over hint over a boot-locked controller that a press
/// woke into 0x00, and a second press sleeps it before Nova's first reading, with nothing on
/// the wire. Since change `m2-pause-across-restart` (D2) that reading's boot lock refuses the
/// hand-over: the sleep is held as a user pause.
#[test]
fn regression_silent_press_before_the_first_reading_of_a_hand_over() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let mut h = harness(ctl, false, 0);
    h.set_installer_max(0);
    let notice = h.ctl.boot(h.now, false);
    h.inject(&notice);
    h.advance(READ_MS);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, true));
    assert!(h.ctl.press_button(h.now, false).is_empty());
    assert_eq!(h.ctl.state, 0x00);
    let settings = h.ch.settings();
    h.ctl.mute = true;
    h.restart_nova_handover(settings, h.now);
    let _ = h.ctl.press_button(h.now, false);
    h.ctl.mute = false;
    h.advance(READ_MS);
    assert_eq!((h.ctl.state, h.status()), (0xFE, charger_support::BY_USER));
    assert!(h.cov.handover_refused && !h.cov.handover_applied);
}

/// Regression (CI 52411292260, "2 of 110002": `Ignored`, the model expected `Stopped`; model bug): the
/// `$FE` of a resume stays unanswered, the user pauses the car that still sleeps, so with no `$FS`, and
/// a press wakes it. That wake may be the `$FE`'s: Nova keeps the pause and undoes it (`charge-control`,
/// "Local resume ends a user pause"). The tap is then a start, which the update refuses.
#[test]
fn regression_tap_after_a_press_that_an_unanswered_wake_explains() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.ev_flag = true;
    ctl.button = FrontButton::Kept;
    let tap = Op::Tap { slot: 2, age_ms: 0 };
    let ops = vec![
        Op::Access {
            required: true,
            remote: true,
        },
        Op::UnansweredResume,
        Op::Tap { slot: 0, age_ms: 0 },
        tap.clone(),
        Op::Advance(READ_MS),
        Op::Cmd(Command::Pause),
        Op::Advance(READ_MS),
        Op::UpdateHold(1),
        Op::Press { long_press: false },
        tap,
    ];
    let mut h = solar_harness(ctl, Mode::Normal, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Regression (seed d1ae3c5e, "outlived at 88000", model bug): the controller reboots unheard in a link
/// cut, its boot lock not released since the boot before. Nothing it says afterwards shows that reboot
/// (residual risk of `m1-charge-control` D5), so the permission stays, for 60 s at most without a car.
#[test]
fn regression_a_reboot_that_nothing_shows_keeps_the_permission() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let reboot = Op::Reboot {
        asleep: false,
        notice: false,
        boot_lock: false,
    };
    let ops = vec![
        Op::Advance(60_016),
        Op::Tap { slot: 2, age_ms: 0 },
        reboot.clone(),
        Op::RemoveBadge(2),
        Op::Cmd(Command::SetMode(Mode::Solar)),
        Op::Sun {
            spare_w: Some(1_400),
            ms: 978,
        },
        Op::Tap { slot: 0, age_ms: 0 },
        Op::Mute(true),
        Op::Advance(4_996),
        reboot,
    ];
    let mut h = solar_harness(ctl, Mode::Normal, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Regression (seed 56bd2fa8, "outlived at 107000", model bug): the car leaves between two link cuts. The
/// two readings that confirm an unplug count from the end of the second one, and end the permission.
#[test]
fn regression_an_unplug_between_two_cuts_is_confirmed_after_the_second() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.ev_flag = true;
    let ops = vec![
        Op::Advance(19),
        Op::Advance(0),
        Op::Advance(0),
        Op::Tap { slot: 1, age_ms: 0 },
        Op::Advance(321),
        Op::Advance(67_739),
        Op::Car(false),
        Op::Cut(6_397),
        Op::Sun {
            spare_w: Some(1_400),
            ms: 12_514,
        },
        Op::Cut(4_001),
        Op::Cmd(Command::Resume),
    ];
    let mut h = solar_harness(ctl, Mode::Normal, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    let [started, _, _, left, ..] = counts.into_inner().badge;
    assert_eq!((started, left), (1, 1));
}

/// Regression (seed 57f01e97, "at 1000", model bug): the car has left, the next driver taps, then a wake
/// of the controller brings first the late `$AT` of a sleep that still tells of the car, in one chunk.
/// The permission goes to that car and ends with its unplug: the driver taps again.
#[test]
fn regression_a_late_at_of_the_car_that_left_takes_the_tap() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.late_at = true;
    ctl.ev_flag = true;
    let ops = vec![
        Op::Cmd(Command::SetMode(Mode::Solar)),
        Op::Car(false),
        Op::Tap { slot: 0, age_ms: 0 },
        Op::LocalWake,
    ];
    let mut h = solar_harness(ctl, Mode::Off, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Regression (seed 366ebb34, "0 of 6004": `Started`, the model expected `Stopped`; model bug): the
/// sleep read during a boot is of the boot before for Nova, so 0x00 read next is no wake. In a user
/// pause the tap is then a start (`m4-rfid` D2, last state 0x00).
#[test]
fn regression_tap_on_a_controller_read_in_0x00_after_its_boot() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let tap = Op::Tap { slot: 0, age_ms: 0 };
    let ops = vec![
        Op::Reboot {
            asleep: true,
            notice: true,
            boot_lock: true,
        },
        tap.clone(),
        Op::Cmd(Command::Pause),
        Op::Press { long_press: false },
        tap,
    ];
    let mut h = solar_harness(ctl, Mode::Solar, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Regression (seed 337dafd1, "2 of 17000": `Ignored`, the model expected `Stopped`; model bug): the press comes in a
/// link cut. A wake first read after a cut may be a reboot: Nova keeps the user pause and undoes the
/// wake, so the tap is a start, which the update refuses.
#[test]
fn regression_tap_after_a_press_in_a_link_cut() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.button = FrontButton::Kept;
    let tap = |slot| Op::Tap { slot, age_ms: 0 };
    let ops = vec![
        tap(1),
        tap(1),
        tap(1),
        Op::Advance(0),
        tap(1),
        tap(2),
        Op::Advance(2_495),
        Op::Cmd(Command::Pause),
        Op::Advance(2_495),
        Op::UpdateHold(1),
        tap(2),
        Op::Cut(6_998),
        Op::Press { long_press: false },
        Op::Advance(4_998),
        tap(2),
    ];
    let mut h = solar_harness(ctl, Mode::Normal, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Regression (seed e03d4172, "1 of 95004": `Stopped`, the model expected `Started`; model bug): one
/// chunk has the late `$AT` of a sleep, then the `$OK` of the wake after it. That sleep does not tell
/// the outcome of the wake, so the tap is a stop.
#[test]
fn regression_a_late_at_does_not_tell_the_outcome_of_a_wake() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.late_at = true;
    let tap = Op::Tap { slot: 1, age_ms: 0 };
    let ops = vec![
        Op::MergeRx(true),
        Op::Sun {
            spare_w: Some(1_610),
            ms: 95_000,
        },
        tap.clone(),
        Op::Cmd(Command::Pause),
        tap,
    ];
    let mut h = solar_harness(ctl, Mode::Solar, 0);
    h.set_access(true, false);
    let counts = RefCell::new(Counts::default());
    run_harness(h, ops, &counts).unwrap();
    assert_eq!(counts.into_inner().cases, 1);
}

/// Accepted limit (owner, 2026-12-29): the first reading of a run is the 0x00 of a wake that the
/// previous one sent. The relay closes unseen and a reboot opens it: the minimum off time runs from
/// Nova's start at 60 s, not from the opening at 64 s.
#[test]
fn a_reboot_after_an_unseen_wake_of_the_previous_run_does_not_restart_the_off_time() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    ctl.boot_lock_enabled = false;
    let mut h = harness(ctl, false, 0);
    h.start();
    for op in [
        Op::Cmd(Command::SetMode(Mode::Off)),
        Op::Advance(60_000),
        Op::Cmd(Command::SetMode(Mode::Normal)),
        Op::RestartNova,
        Op::Cut(4_000),
        Op::Reboot {
            asleep: true,
            notice: true,
            boot_lock: true,
        },
    ] {
        apply(&mut h, op);
    }
    assert_eq!((h.nova_start_ms, h.first_seen_state), (60_000, Some(0x00)));
    let opened = h.ctl.transitions.iter().find(|t| t.cause == Cause::Boot);
    assert_eq!(opened.map(|t| (t.from, t.at_ms)), Some((0x03, 64_000)));
    let from = h.sent.len();
    h.advance(60_000);
    let sb = h.index_of(from, "SB").expect("its lock is released");
    assert_eq!(h.sent[sb].at_ms, 90_000);
}
