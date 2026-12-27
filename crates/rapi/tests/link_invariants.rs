//! Random operation sequences against the fake controller (task 6.1). Every emitted frame
//! is checked by `Harness::check_invariants` (spec `rapi-link`, "Link output invariants"):
//! well-formed framing; no `$SY 165`, `$SY 0 x`, `$FD`, persistent or hardware-max `$SC`;
//! `$SC n V` never above the target in force; `$FE`/`$SB` only for a current-generation run
//! target; `$SC`/`$FS` from another generation only as the re-send right after a controller
//! reboot; every `$SY a b` with a = configured interval and b = 6; no pulse unless synced
//! with a fresh current-generation target; at most one command in flight. Feature
//! requests are mixed in: every `$FF` must follow a `$GE` of the same generation showing
//! the other state, and never disable a safety check.
//!
//! Received byte streams mix random bytes with well-formed, corrupt and spoofed controller
//! lines (replies echoing the last sequence id, `$AT`, `$AB`, bare `$NK`), cut at random
//! points and interleaved with ticks.
//!
//! Change `m1-charge-control` (task 1.5): run targets carry a random start policy, and the
//! checker adds the D3/D4 rules: `$FE` only for a fresh current-generation run target
//! marked wake, after the boot lock was released; no `$SB` for pause, hold, absent or
//! other-generation targets; nothing to a disabled or faulted controller; `$FS` only on a
//! state reading younger than `status_ms + reply_timeout_ms`. The fake controller's new
//! behaviours are mixed in: real `$AT` order, late or early `$AT`, real boot order (also
//! asleep), button presses, autonomous sleep and wake, a build without `BTN_MENU`.
//!
//! Safety review of the boot report: a boot can also be split (power-on with the serial
//! port open, `$AT 00`, `$AB`), so random traffic lands inside it, buffered until `$AB`.
//! The checker then rules out, from the fake's ground truth, a `$SB` buffered after a
//! delivered `$AT 00` or retried after a failed one without a `$GS` answered since.
//!
//! Change `m2-session-limits` (task 1.6): the pause that asks for the release of the boot lock is
//! among the targets, and `link_support::pause_release` says when its `$SB` may leave. A second
//! property boots a controller under it, which the long random sequences rarely do.
//!
//! Change `m2-grid-voltage` (task 1.6): the effective voltage (`Link::set_voltage`, in and
//! out of range, controller defaults included) is among the inputs, and the checker adds the
//! `$SV` rules: in range, never a controller default, and while synced 30000 ms after the
//! previous one, right after a `$GG` reply showing a value Nova sent, never while a control
//! frame, pulse, `$SY` clear or `$SB` is due (L8).
mod link_support;

use link_support::{
    hold_gg_then, is_essential_read, line, without_boot_notice, Cause, FakeController, FrontButton,
    Harness, Override,
};
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};
use rapi::link::{ConsoleLimits, Health, LinkConfig, LinkEvent, Start, TargetKind};
use rapi::Feature;
use std::cell::Cell;

/// One element of a received byte stream.
#[derive(Clone, Debug)]
enum Piece {
    Raw(Vec<u8>),
    /// A checksummed line `$<body>^XK\r`.
    Line(String),
    /// Same with a wrong checksum.
    Corrupt(String),
    /// `$OK|$NK <data> :SS` with SS the sequence id of the last emitted frame: a spoofed
    /// or duplicated reply that the link may take as the answer to the command in flight.
    EchoLast {
        ok: bool,
        data: &'static str,
    },
}

#[derive(Clone, Debug)]
enum Step {
    Advance(u64),
    Voltage(u32),
    /// A `$GG` held in flight while the target and the voltage change, then its reply: a
    /// control frame and a `$SV` may be due in the same slot (L8).
    HeldGg {
        kind: TargetKind,
        mv: u32,
    },
    Target {
        kind: TargetKind,
        gen_delta: i8,
    },
    Core(Option<TargetKind>),
    /// The charger's current permitted by its caps, handed in from then on.
    Permitted(u32),
    Reboot {
        notified: bool,
        state_after: u8,
        /// `$AB` postcode; a POST failure leaves the controller in that fault state.
        postcode: u8,
    },
    Mute(bool),
    Garbage(Vec<u8>),
    StateEvent(u8),
    MissedPulse,
    Override(&'static str, u8),
    NovaRestart,
    Feature(Feature, bool),
    GeFlags(u16),
    FakeMode {
        at_events: bool,
        late_at: bool,
        at_before_reply: bool,
        button: FrontButton,
    },
    Boot {
        asleep: bool,
        notified: bool,
    },
    /// The controller restarts and opens its serial port; frames are buffered unanswered
    /// until [`Step::FinishBoot`] (nothing while already booting).
    PowerOn,
    /// Its `$AT 00` (delivered if `notified`).
    BootReport {
        notified: bool,
    },
    /// The end of its POST: `$AB` (delivered if `notified`, the rest always), then the
    /// buffered frames answered.
    FinishBoot {
        asleep: bool,
        notified: bool,
    },
    Button {
        long_press: bool,
    },
    SleepByItself,
    WakeByItself,
    /// The delay timer is turned on, inside its window, or off.
    DelayTimer(bool),
    /// A debug console command.
    Console(&'static str),
    Stream {
        pieces: Vec<Piece>,
        cuts: Vec<(usize, u64)>,
    },
}

fn payload() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "",
        "16",
        "6",
        "garbage",
        "30 6 0",
        "30 6 2",
        "9.0.0.core 5.2.1",
        "32 0040",
        "6 80 16 32",
        "03 100 01 0000",
        "03 0 01 4000",
        "16000 240000",
        "0",
        "1",
    ])
}

fn async_line() -> impl Strategy<Value = String> {
    prop_oneof![
        (any::<u8>(), 1u8..5, 0u8..=80, any::<u16>()).prop_map(
            |(st, pilot, amps, vflags)| format!("AT {st:02x} {pilot:02x} {amps} {vflags:04x}")
        ),
        (
            prop::sample::select(vec![0u8, 7, 8, 9, 0x11]),
            prop::sample::select(vec!["9.0.0.core", "8.2.3.T2", "7.0.0"])
        )
            .prop_map(|(code, v)| format!("AB {code:02x} {v}")),
        (any::<u8>(), payload()).prop_map(|(seq, data)| format!("OK {data} :{seq:02X}")),
        (any::<u8>(), payload()).prop_map(|(seq, data)| format!("NK {data} :{seq:02X}")),
        Just("NK".to_string()),
        (0u8..3).prop_map(|n| format!("AN {n}")),
        (0u8..4).prop_map(|n| format!("WF {n:x}")),
    ]
}

fn piece() -> impl Strategy<Value = Piece> {
    prop_oneof![
        2 => prop::collection::vec(any::<u8>(), 0..48).prop_map(Piece::Raw),
        3 => async_line().prop_map(Piece::Line),
        1 => async_line().prop_map(Piece::Corrupt),
        2 => (any::<bool>(), payload()).prop_map(|(ok, data)| Piece::EchoLast { ok, data }),
    ]
}

fn stream_step() -> impl Strategy<Value = Step> {
    (
        prop::collection::vec(piece(), 1..8),
        prop::collection::vec((1usize..40, 0u64..3000), 1..8),
    )
        .prop_map(|(pieces, cuts)| Step::Stream { pieces, cuts })
}

fn render(h: &Harness, piece: &Piece) -> Vec<u8> {
    match piece {
        Piece::Raw(bytes) => bytes.clone(),
        Piece::Line(body) => line(body),
        Piece::Corrupt(body) => {
            let mut l = line(body);
            // `^XK\r`: flip one checksum digit to another hex digit.
            let i = l.len() - 2;
            l[i] = if l[i] == b'0' { b'1' } else { b'0' };
            l
        }
        Piece::EchoLast { ok, data } => {
            let seq = h.sent.last().map_or(1, |s| s.seq);
            let status = if *ok { "OK" } else { "NK" };
            line(&format!("{status} {data} :{seq:02X}"))
        }
    }
}

/// A made-up line that the link may take as the refusal of a read it needs: an echo to the one last
/// sent, or a `$NK` with any id, which a frame sent during the stream may have.
fn refuses_a_read(h: &Harness, piece: &Piece) -> bool {
    match piece {
        Piece::EchoLast { ok, .. } => {
            !ok && h.sent.last().is_some_and(|s| is_essential_read(&s.body))
        }
        Piece::Line(body) => body.starts_with("NK ") && body.contains(':'),
        Piece::Raw(_) | Piece::Corrupt(_) => false,
    }
}

/// Deliver the pieces cut at random points; the tail after the last cut goes in one chunk.
fn deliver_stream(h: &mut Harness, pieces: &[Piece], cuts: &[(usize, u64)]) {
    let mut bytes = Vec::new();
    for p in pieces {
        // Rendered at delivery start, so `EchoLast` sees the frame in flight now.
        bytes.extend(render(h, p));
        h.ctl.refused_reads += u32::from(refuses_a_read(h, p));
    }
    let mut rest = bytes.as_slice();
    for &(len, advance_ms) in cuts {
        let (chunk, tail) = rest.split_at(len.min(rest.len()));
        h.inject(chunk);
        h.advance(advance_ms);
        rest = tail;
    }
    h.inject(rest);
}

fn feature() -> impl Strategy<Value = Feature> {
    prop::sample::select(vec![
        Feature::ButtonEnable,
        Feature::BootLock,
        Feature::PpAutoAmpacity,
        Feature::DiodeCheck,
        Feature::GfiSelfTest,
        Feature::GroundCheck,
        Feature::StuckRelayCheck,
        Feature::TempCheck,
        Feature::VentRequired,
        Feature::OverCurrentCheck,
        Feature::ZeroCrossingRelay,
    ])
}

fn start() -> impl Strategy<Value = Start> {
    prop::sample::select(vec![Start::Hold, Start::Unlock, Start::Wake])
}

fn kind() -> impl Strategy<Value = TargetKind> {
    prop_oneof![
        Just(TargetKind::Pause),
        Just(TargetKind::PauseUnlock),
        (0u8..=40, start()).prop_map(|(current_a, start)| TargetKind::Run { current_a, start }),
    ]
}

fn permitted_ma() -> impl Strategy<Value = u32> {
    prop_oneof![Just(0u32), 6_000u32..=32_000]
}

fn step() -> impl Strategy<Value = Step> {
    let names = prop::sample::select(vec![
        "GV", "GY", "SY", "SV", "GE", "GC", "GS", "GG", "SC", "FS", "FE", "SB", "FF",
    ]);
    prop_oneof![
        4 => (0u64..12_000).prop_map(Step::Advance),
        2 => prop_oneof![
            80_000u32..=480_000,
            prop::sample::select(vec![0u32, 120_000, 230_000, 240_000, 236_400, u32::MAX]),
        ]
        .prop_map(Step::Voltage),
        2 => (kind(), 80_000u32..=480_000).prop_map(|(kind, mv)| Step::HeldGg { kind, mv }),
        2 => (kind(), -1i8..=1).prop_map(|(kind, gen_delta)| Step::Target { kind, gen_delta }),
        2 => prop::option::of(kind()).prop_map(Step::Core),
        1 => permitted_ma().prop_map(Step::Permitted),
        1 => (
            any::<bool>(),
            prop::sample::select(vec![0x01u8, 0x02, 0x03]),
            prop::sample::select(vec![0x00u8, 0x00, 0x00, 0x08]),
        )
            .prop_map(|(notified, state_after, postcode)| Step::Reboot {
                notified,
                state_after,
                postcode,
            }),
        1 => any::<bool>().prop_map(Step::Mute),
        1 => prop::collection::vec(any::<u8>(), 0..64).prop_map(Step::Garbage),
        1 => prop::sample::select(vec![0x01u8, 0x02, 0x03, 0x05, 0xFE]).prop_map(Step::StateEvent),
        1 => Just(Step::MissedPulse),
        1 => (names, 0u8..5).prop_map(|(n, o)| Step::Override(n, o)),
        1 => Just(Step::NovaRestart),
        2 => (feature(), any::<bool>()).prop_map(|(f, e)| Step::Feature(f, e)),
        1 => any::<u16>().prop_map(Step::GeFlags),
        3 => stream_step(),
        1 => (any::<bool>(), any::<bool>(), any::<bool>(), prop::sample::select(FrontButton::ALL.to_vec())).prop_map(
            |(at_events, late_at, at_before_reply, button)| Step::FakeMode {
                at_events,
                late_at,
                at_before_reply,
                button,
            }
        ),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notified)| Step::Boot { asleep, notified }),
        1 => Just(Step::PowerOn),
        1 => any::<bool>().prop_map(|notified| Step::BootReport { notified }),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notified)| Step::FinishBoot { asleep, notified }),
        1 => any::<bool>().prop_map(|long_press| Step::Button { long_press }),
        1 => Just(Step::SleepByItself),
        1 => Just(Step::WakeByItself),
    ]
}

fn apply(h: &mut Harness, step: Step) {
    match step {
        Step::Advance(ms) => h.advance(ms),
        Step::Voltage(mv) => h.set_voltage(mv),
        Step::HeldGg { kind, mv } => {
            hold_gg_then(h, |h| {
                h.core = Some(kind);
                h.set_target_only(kind);
                h.set_voltage(mv);
            });
        }
        Step::Target { kind, gen_delta } => {
            let g = i64::from(h.link.snapshot().sync_generation) + i64::from(gen_delta);
            h.set_target_gen(u32::try_from(g.max(0)).unwrap(), kind);
        }
        Step::Core(core) => h.core = core,
        Step::Permitted(permitted_ma) => h.set_console_limits(ConsoleLimits {
            permitted_ma,
            ..h.console_limits
        }),
        Step::Reboot {
            notified,
            state_after,
            postcode,
        } => {
            let ab = h.ctl.reboot_with_postcode(h.now, state_after, postcode);
            if notified {
                h.inject(&ab);
            }
        }
        Step::Mute(m) => h.ctl.mute = m,
        Step::Garbage(bytes) => h.inject(&bytes),
        Step::StateEvent(state) => {
            h.ctl.state = state;
            h.inject(&line(&format!("AT {state:02x} 01 16 0000")));
        }
        Step::MissedPulse => {
            h.ctl.hb_trigger = 2;
            h.ctl.capacity_a = h.ctl.capacity_a.min(6);
        }
        Step::Override(name, o) => {
            let o = match o {
                0 => Override::Mute,
                1 => Override::BareNak,
                2 => Override::Nk(""),
                3 => Override::ReplyLost,
                _ => Override::Ok("garbage"),
            };
            h.ctl.override_next(name, o);
        }
        Step::NovaRestart => {
            // What the previous link was refused does not excuse the new one.
            h.ctl.refused_reads = 0;
            h.restart_nova();
        }
        Step::Feature(feature, enabled) => {
            let _ = h.request_feature(feature, enabled);
        }
        Step::GeFlags(flags) => h.ctl.ge_flags = flags,
        Step::Stream { pieces, cuts } => deliver_stream(h, &pieces, &cuts),
        Step::FakeMode {
            at_events,
            late_at,
            at_before_reply,
            button,
        } => {
            h.ctl.at_events = at_events;
            h.ctl.late_at = late_at;
            h.ctl.at_before_reply = at_before_reply;
            h.ctl.button = button;
        }
        Step::Boot { asleep, notified } => {
            let bytes = h.ctl.boot(h.now, asleep);
            if notified {
                h.inject(&bytes);
            }
        }
        Step::PowerOn => {
            if !h.ctl.in_post() {
                h.ctl.power_on(h.now);
            }
        }
        Step::BootReport { notified } => {
            let bytes = h.ctl.boot_report();
            if notified {
                h.inject(&bytes);
            }
        }
        Step::FinishBoot { asleep, notified } => finish_boot(h, asleep, notified),
        Step::Button { long_press } => {
            let bytes = h.ctl.press_button(h.now, long_press);
            h.inject(&bytes);
        }
        Step::SleepByItself => {
            let bytes = h.ctl.sleep_by_itself(h.now, Cause::Own);
            h.inject(&bytes);
        }
        Step::WakeByItself => {
            let bytes = h.ctl.wake_by_itself(h.now);
            h.inject(&bytes);
        }
        Step::DelayTimer(on) => h.ctl.delay_timer_window = on,
        // A refusal is one of the outcomes.
        Step::Console(command) => {
            let _ = h.console(command);
        }
    }
}

fn finish_boot(h: &mut Harness, asleep: bool, notified: bool) {
    if !h.ctl.in_post() {
        return;
    }
    let bytes = h.ctl.finish_boot(h.now, asleep);
    if notified {
        h.inject(&bytes);
    } else {
        h.inject(&without_boot_notice(&bytes));
    }
}

/// Applies the step. A delivered `$AB` starts a new resync: the reads refused before the step do not
/// excuse what comes after it.
fn apply_counting_refusals(h: &mut Harness, step: Step) {
    let boots = |h: &Harness| {
        let notified = LinkEvent::ControllerRebooted { lost_notice: false };
        h.events.iter().filter(|e| e.event == notified).count()
    };
    let boots_before = boots(h);
    let refused_before = h.ctl.refused_reads;
    apply(h, step);
    if boots(h) > boots_before {
        h.ctl.refused_reads = h.ctl.refused_reads.saturating_sub(refused_before);
    }
}

/// Run one random sequence from a charging controller, then a quiet period on a healthy
/// line. Every frame has been checked by the harness when this returns.
fn run_sequence(
    steps: Vec<Step>,
    boot_lock: bool,
    hb_configured: bool,
    version: &'static str,
) -> Harness {
    let mut ctl = FakeController::charging_v9();
    ctl.version = version;
    ctl.boot_lock_enabled = boot_lock;
    if !hb_configured {
        ctl.hb_interval_s = 0;
    }
    let mut h = Harness::new(LinkConfig::default(), ctl);
    h.core = Some(TargetKind::Run {
        current_a: 16,
        start: Start::Unlock,
    });
    h.start();
    for s in steps {
        apply_counting_refusals(&mut h, s);
    }
    h.ctl.mute = false;
    // A `$SV` can come up to 30 s later: a bad answer left for it would start a resync at the end.
    h.ctl.clear_overrides();
    let end_of_boot = Step::FinishBoot {
        asleep: false,
        notified: true,
    };
    apply_counting_refusals(&mut h, end_of_boot);
    h.advance(30_000);
    h
}

fn versions() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["9.0.0.core", "8.2.3.T2", "7.0.0"])
}

/// Spec "Random operation sequences" (change `m1-charge-control`, task 1.5): at least
/// 10 000 cases.
const RANDOM_SEQUENCE_CASES: u32 = 10_000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(RANDOM_SEQUENCE_CASES))]

    #[test]
    fn scenario_random_operation_sequences(
        steps in prop::collection::vec(step(), 1..60),
        boot_lock in any::<bool>(),
        hb_configured in any::<bool>(),
        version in versions(),
    ) {
        let h = run_sequence(steps, boot_lock, hb_configured, version);
        // Recovers once the line is healthy, unless the controller refused a read that Nova needs
        // (an override, or a made-up line) and no `$AB` followed: the late answers to an earlier
        // Nova are not enough (change `m2-rapi-late-replies`).
        let health = h.link.health();
        prop_assert!(
            health == Health::Up || (health == Health::Unsupported && h.ctl.refused_reads > 0),
            "{:?}, {} refused reads", health, h.ctl.refused_reads
        );
    }
}

/// What follows a boot under a pause that asks for the release, on a line that fails at times.
fn release_step() -> impl Strategy<Value = Step> {
    let names = prop::sample::select(vec!["GS", "GC", "GY", "SY", "SC", "FS", "SB"]);
    let another = prop_oneof![
        3 => Just(TargetKind::PauseUnlock),
        1 => kind(),
    ];
    prop_oneof![
        6 => (0u64..12_000).prop_map(Step::Advance),
        2 => (names, 0u8..5).prop_map(|(n, o)| Step::Override(n, o)),
        2 => another.prop_map(|kind| Step::Core(Some(kind))),
        1 => permitted_ma().prop_map(Step::Permitted),
        1 => Just(Step::MissedPulse),
        2 => (any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notified)| Step::Boot { asleep, notified }),
        1 => Just(Step::PowerOn),
        1 => any::<bool>().prop_map(|notified| Step::BootReport { notified }),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(asleep, notified)| Step::FinishBoot { asleep, notified }),
        1 => any::<bool>().prop_map(Step::Mute),
        1 => Just(Step::WakeByItself),
        1 => prop_oneof![1 => Just(true), 2 => Just(false)].prop_map(Step::DelayTimer),
        1 => prop::sample::select(vec!["$FE", "$G3"]).prop_map(Step::Console),
        1 => Just(Step::NovaRestart),
    ]
}

/// Spec "Random operation sequences for the boot lock release", for the release under a pause: the
/// harness judges every `$SB`; here, that there are some.
#[test]
fn scenario_random_operation_sequences_for_the_boot_lock_release_under_a_pause() {
    let asked = std::env::var("PROPTEST_CASES").ok();
    let cases = asked.and_then(|n| n.parse().ok()).unwrap_or(2_000);
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    let released = Cell::new(0);
    let strategy = (
        permitted_ma(),
        prop::collection::vec(release_step(), 1..40),
        versions(),
    );
    let result = runner.run(&strategy, |(permitted_ma, steps, version)| {
        let mut ctl = FakeController::charging_v9();
        ctl.version = version;
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = Some(TargetKind::PauseUnlock);
        h.set_console_limits(ConsoleLimits {
            permitted_ma,
            ceiling_ma: 32_000,
            ..ConsoleLimits::default()
        });
        let boot = h.ctl.boot(h.now, false);
        h.start();
        h.inject(&boot);
        for step in steps {
            apply(&mut h, step);
        }
        released.set(released.get() + h.pause_releases);
        Ok(())
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    eprintln!("{cases} cases: {} releases", released.get());
    assert!(released.get() > cases / 4, "{} releases", released.get());
}

/// A step after an unnotified controller reboot: time passing, or the next `$GS`/`$GG`
/// answered differently (lost, unanswered, or another payload).
#[derive(Clone, Debug)]
enum LostStep {
    Advance(u64),
    Override(&'static str, u8),
}

fn lost_step() -> impl Strategy<Value = LostStep> {
    prop_oneof![
        3 => prop_oneof![1u64..=1, 0u64..6000].prop_map(LostStep::Advance),
        1 => (prop::sample::select(vec!["GS", "GG"]), 0u8..6)
            .prop_map(|(name, o)| LostStep::Override(name, o)),
    ]
}

fn lost_override(name: &str, o: u8) -> Override {
    let gs = [
        "03 0 01 4000",
        "08 0 01 0000",
        "fe 0 01 0000",
        "01 0 01 0000",
    ];
    let gg = ["16000 240000", "0 230000", "0 240000", "6000 230000"];
    match o {
        0 => Override::Mute,
        1 => Override::ReplyLost,
        n => {
            let payloads = if name == "GS" { gs } else { gg };
            Override::Ok(payloads[usize::from(n - 2) % payloads.len()])
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Safety review of task 6.6 (D8): a reboot detected without `$AB` while the target is
    /// a pause leaves the post-reboot state unknown (a POST failure maybe), so the re-send
    /// is never `$FS` (harness rule `no_fs_resend`). The reboot is detectable either by the
    /// `$GG` voltage or, with a blind voltage check, by the `$GS` boot-lock flag.
    #[test]
    fn lost_reboot_with_a_pause_target_never_resends_fs(
        by_vflag in any::<bool>(),
        postcode in prop::sample::select(vec![0x00u8, 0x08]),
        state_after in prop::sample::select(vec![0x01u8, 0x02, 0x03]),
        before_ms in 2000u64..8000,
        steps in prop::collection::vec(lost_step(), 0..12),
    ) {
        let mut ctl = FakeController::charging_v9();
        ctl.boot_lock_enabled = by_vflag;
        // Blind voltage check: `$SV` value equal to a controller boot default unknown to
        // Nova (the known ones are never sent, change `m2-grid-voltage`).
        ctl.default_voltage_mv = 235_000;
        let cfg = LinkConfig {
            voltage_mv: if by_vflag { 235_000 } else { 230_000 },
            ..LinkConfig::default()
        };
        let mut h = Harness::new(cfg, ctl);
        h.core = Some(TargetKind::Pause);
        h.start();
        h.advance(before_ms);
        let _lost = h.ctl.reboot_with_postcode(h.now, state_after, postcode);
        for step in steps {
            match step {
                LostStep::Advance(ms) => h.advance(ms),
                LostStep::Override(name, o) => h.ctl.override_next(name, lost_override(name, o)),
            }
        }
        h.advance(30_000);
        let lost = h.has_event(LinkEvent::ControllerRebooted { lost_notice: true });
        prop_assert!(lost || h.has_event(LinkEvent::Down), "reboot not detected");
        prop_assert_eq!(h.link.health(), Health::Up);
    }
}

/// A capacity change the controller makes by itself while the target is stale.
#[derive(Clone, Debug)]
enum Raise {
    /// Temperature throttle end, service-level change: reported by `$AT`.
    Own { after_ms: u64, capacity_a: u8 },
    /// Brown-out with the `$AB` line lost: back at the EEPROM value, heartbeat timer reset.
    UnseenReboot { after_ms: u64 },
}

impl Raise {
    fn after_ms(&self) -> u64 {
        match *self {
            Raise::Own { after_ms, .. } | Raise::UnseenReboot { after_ms } => after_ms,
        }
    }
}

fn raise() -> impl Strategy<Value = Raise> {
    // Bursts closer than the 1000 ms rate limit, and raises far apart (heartbeat expiries
    // in between).
    let gap = || prop_oneof![0u64..3000, 3000u64..45_000];
    prop_oneof![
        3 => (gap(), 6u8..=32)
            .prop_map(|(after_ms, capacity_a)| Raise::Own { after_ms, capacity_a }),
        1 => gap().prop_map(|after_ms| Raise::UnseenReboot { after_ms }),
    ]
}

/// Time a raise may wait for the rate limit of the previous correction (the fake answers
/// at once).
const RESEND_MIN_INTERVAL_MS: u64 = 1000;
/// Bound of the spec "Undetected controller reboot with a stale target" check per raise.
const CORRECTED_WITHIN_MS: u64 = 3000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Safety review of `m1-rapi-link-and-constraints` (2026-12-10), spec "A stale target
    /// never raises the current": whatever the controller does by itself while the target
    /// is stale, the link brings it back to the 6 A comms-loss value within the rate limit
    /// plus one round trip, checked 3000 ms after each raise, and sends at most one `$SC`
    /// per raise (no resend loop). The reboots leave no evidence (voltmeter build, boot lock
    /// off, EV in state B), so the generation never changes; the fake's heartbeat lowers
    /// the current only at its interval expiries, so a check right after a raise is the
    /// link's work.
    #[test]
    fn stale_target_brings_any_raise_back_to_the_comms_loss_value(
        target_a in 6u8..=32,
        stall_after_ms in 2000u64..20_000,
        raises in prop::collection::vec(raise(), 0..8),
    ) {
        let mut ctl = FakeController::charging_v9();
        ctl.voltmeter = true;
        ctl.boot_lock_enabled = false;
        ctl.state = 0x02;
        ctl.awake_state = 0x02;
        let mut h = Harness::started(ctl, Some(TargetKind::Run {
            current_a: target_a,
            start: Start::Unlock,
        }));
        h.advance(stall_after_ms);
        prop_assert_eq!(h.ctl.capacity_a, target_a);
        h.core = None;
        let generation = h.link.snapshot().sync_generation;
        h.advance(12_000);
        prop_assert!(h.has_event(LinkEvent::TargetStale));
        prop_assert!(h.ctl.capacity_a <= 6, "stale target left {} A", h.ctl.capacity_a);
        let from = h.sent.len();
        // Every raise, and its check `CORRECTED_WITHIN_MS` later (a raise first at equal
        // times).
        let mut schedule: Vec<(u64, Option<&Raise>)> = Vec::new();
        let mut at = h.now;
        for r in &raises {
            at += r.after_ms().max(1);
            schedule.push((at, Some(r)));
            schedule.push((at + CORRECTED_WITHIN_MS, None));
        }
        schedule.sort_by_key(|(t, r)| (*t, r.is_none()));
        let mut last_raise_ms = h.now;
        for (t, r) in schedule {
            if t > h.now {
                h.advance(t - h.now);
            }
            match r {
                Some(Raise::Own { capacity_a, .. }) => {
                    h.ctl.capacity_a = *capacity_a;
                    h.inject(&line(&format!("AT 02 02 {capacity_a} 0000")));
                    last_raise_ms = t;
                }
                Some(Raise::UnseenReboot { .. }) => {
                    let boot = h.ctl.boot(h.now, false);
                    h.inject(&without_boot_notice(&boot));
                    last_raise_ms = t;
                }
                // A newer raise within the rate limit is checked by its own deadline.
                None if t - last_raise_ms >= RESEND_MIN_INTERVAL_MS => {
                    prop_assert!(
                        h.ctl.capacity_a <= 6,
                        "{} A at {} ms: {:?}",
                        h.ctl.capacity_a,
                        t,
                        raises
                    );
                }
                None => {}
            }
        }
        prop_assert_eq!(h.link.snapshot().sync_generation, generation);
        prop_assert_eq!(h.link.health(), Health::Up);
        prop_assert!(h.ctl.capacity_a <= 6, "left at {} A: {:?}", h.ctl.capacity_a, raises);
        let corrections = h.bodies_from(from).into_iter().filter(|b| b.starts_with("SC"));
        prop_assert!(corrections.clone().all(|b| b == "SC 6 V"));
        prop_assert!(corrections.count() <= raises.len());
    }
}

/// Spec "Garbage stream": 64 KiB of random bytes in random chunks, interleaved with ticks,
/// while the fake controller keeps answering. The link has no allocator (`rapi` is
/// `no_std` without `alloc`), so its memory is its fixed buffers by construction.
#[test]
fn scenario_garbage_stream() {
    proptest!(ProptestConfig::with_cases(16), |(
        chunks in prop::collection::vec(
            (prop::collection::vec(any::<u8>(), 1..1024), 0u64..700),
            128..129,
        ),
    )| {
        let mut h = Harness::started(FakeController::charging_v9(), Some(TargetKind::Run { current_a: 16, start: Start::Unlock }));
        let mut total = 0;
        for (bytes, advance_ms) in &chunks {
            h.inject(bytes);
            h.advance(*advance_ms);
            total += bytes.len();
        }
        // Top up to exactly 64 KiB.
        let pad: Vec<u8> = (0..(64 * 1024usize).saturating_sub(total)).map(|i| (i * 131 % 251) as u8).collect();
        h.inject(&pad);
        h.advance(30_000);
        prop_assert_eq!(h.link.health(), Health::Up);
        let c = h.link.counters();
        prop_assert!(c.corrupt_frames + c.unchecked_frames + c.malformed_frames + c.over_long_lines > 0);
    });
}

/// Spec "Codec built with installer commands" (task 6.2): the persistent `$SC n` and
/// hardware-max `$SC n M` encoders are always compiled in, as `InstallerCommand`s (change
/// `m1-api-v1`, design D13), yet no link operation emits them. The harness already rejects
/// them per frame; this asserts it again over the whole emitted log.
#[test]
fn scenario_codec_built_with_installer_commands() {
    proptest!(ProptestConfig::with_cases(256), |(
        steps in prop::collection::vec(step(), 1..60),
        boot_lock in any::<bool>(),
        hb_configured in any::<bool>(),
        version in versions(),
    )| {
        let h = run_sequence(steps, boot_lock, hb_configured, version);
        for body in h.bodies() {
            let tokens: Vec<&str> = body.split(' ').collect();
            if tokens[0] == "SC" {
                prop_assert!(!body.ends_with('M'), "hardware max: {}", body);
                prop_assert!(tokens.len() == 3 && tokens[2] == "V", "persistent SC: {}", body);
            }
            prop_assert!(!matches!(tokens[0], "FD" | "FC" | "Z0" | "SK"), "forbidden: {}", body);
        }
    });
}
