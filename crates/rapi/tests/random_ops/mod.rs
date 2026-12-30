//! The random operations of `link_invariants.rs` and how they are applied, also for the unit tests
//! of the installer commands, which alone can hold a grant (change `m3-cable-current-detection`).
#![allow(dead_code)]

use super::link_support::{
    hold_gg_then, is_essential_read, line, without_boot_notice, Cause, FakeController, FrontButton,
    Harness, Override,
};
use proptest::prelude::*;
use rapi::link::{ConsoleLimits, LinkConfig, LinkEvent, Start, TargetKind};
use rapi::Feature;
// For the unit tests of `rapi`, a `no_std` crate.
use std::{
    string::{String, ToString},
    vec::Vec,
};

/// One element of a received byte stream.
#[derive(Clone, Debug)]
pub enum Piece {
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
pub enum Step {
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
    /// An operation of the test that includes this module.
    Other(fn(&mut Harness)),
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

/// The link carries the button only: the others show that it refuses them.
fn feature() -> impl Strategy<Value = Feature> {
    let refused = prop::sample::select(vec![
        Feature::BootLock,
        Feature::DiodeCheck,
        Feature::GfiSelfTest,
        Feature::GroundCheck,
        Feature::StuckRelayCheck,
        Feature::TempCheck,
        Feature::VentRequired,
        Feature::OverCurrentCheck,
        Feature::ZeroCrossingRelay,
    ]);
    prop_oneof![4 => Just(Feature::ButtonEnable), 1 => refused]
}

fn start() -> impl Strategy<Value = Start> {
    prop::sample::select(vec![Start::Hold, Start::Unlock, Start::Wake])
}

pub fn kind() -> impl Strategy<Value = TargetKind> {
    prop_oneof![
        Just(TargetKind::Pause),
        Just(TargetKind::PauseUnlock),
        (0u8..=40, start()).prop_map(|(current_a, start)| TargetKind::Run { current_a, start }),
    ]
}

pub fn permitted_ma() -> impl Strategy<Value = u32> {
    prop_oneof![Just(0u32), 6_000u32..=32_000]
}

pub fn step() -> impl Strategy<Value = Step> {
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

pub fn apply(h: &mut Harness, step: Step) {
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
        Step::Other(operation) => operation(h),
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
pub fn run_sequence(
    steps: Vec<Step>,
    boot_lock: bool,
    hb_configured: bool,
    version: &'static str,
) -> Harness {
    run_steps(random_harness(boot_lock, hb_configured, version), steps)
}

/// The charging controller of [`run_sequence`], nothing sent yet.
pub fn random_harness(boot_lock: bool, hb_configured: bool, version: &'static str) -> Harness {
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
    h
}

/// The rest of [`run_sequence`].
pub fn run_steps(mut h: Harness, steps: Vec<Step>) -> Harness {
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

pub fn versions() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec!["9.0.0.core", "9.4.3.core.lcd", "8.2.3.T2", "7.0.0"])
}
