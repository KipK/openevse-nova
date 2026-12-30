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
mod random_ops;

use link_support::display::{any_screen, changing_screen};
use link_support::{line, without_boot_notice, FakeController, Harness, Override};
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};
use random_ops::{
    apply, kind, permitted_ma, random_harness, run_sequence, run_steps, step, versions, Step,
};
use rapi::link::{
    ConsoleLimits, Health, LinkConfig, LinkEvent, Screen, ScreenText, Start, TargetKind,
};
use std::cell::Cell;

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

/// Spec "Screen that changes all the time" (change `m4-controller-display`, task 1.1): the same
/// operations with a screen that changes, on every turn or now and then, and a controller that
/// refuses display commands, loses them or their answers. The harness judges every frame, those of
/// the display included, and that none other was due before them. Longer by hand:
/// `PROPTEST_CASES=100000`.
#[test]
fn scenario_random_operation_sequences_with_a_display() {
    let asked = std::env::var("PROPTEST_CASES").ok();
    let cases = asked.and_then(|n| n.parse().ok());
    let config = ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases.unwrap_or(RANDOM_SEQUENCE_CASES))
    };
    let cases = config.cases;
    let shown = Cell::new(0);
    let versions = [
        "9.0.0.core",
        "9.4.3.core.lcd",
        "8.2.3.T2",
        "D9.0.0.legacy",
        "8.1.1",
        "7.0.0",
    ];
    proptest!(config, |(
        steps in prop::collection::vec(step(), 1..60),
        boot_lock in any::<bool>(),
        hb_configured in any::<bool>(),
        version in prop::sample::select(versions.to_vec()),
        menu in any::<bool>(),
        every_turn in any::<bool>(),
        failures in any::<bool>(),
        seed in any::<u64>(),
    )| {
        let mut h = random_harness(boot_lock, hb_configured, version);
        h.display.screen = Some(if every_turn { changing_screen(seed) } else { any_screen(seed) });
        h.ctl.display.failures = failures.then_some(seed);
        h.ctl.extra_vflags = if menu { 0x0800 } else { 0 };
        let mut h = run_steps(h, steps);
        let health = h.link.health();
        prop_assert!(
            health == Health::Up || (health == Health::Unsupported && h.ctl.refused_reads > 0),
            "{:?}, {} refused reads", health, h.ctl.refused_reads
        );
        // The menu closed, the controller answers: whatever happened before, one repeat later the
        // display shows the screen wanted. Not if the stream made another version up.
        let text = Screen::Nova(ScreenText::new(["Ready       16 A", "192.168.1.42"], 2));
        h.display.screen = Some(Box::new(move |_| text));
        h.ctl.display.failures = None;
        h.ctl.extra_vflags = 0;
        h.advance(80_000);
        let in_fault = matches!(h.ctl.state, 0x04..=0x11);
        if health == Health::Up && h.display.may_be_taken() && !in_fault {
            let d = &h.ctl.display;
            prop_assert_eq!(d.text(), ["Ready       16 A", "192.168.1.42    "]);
            prop_assert_eq!((d.by_controller, d.colour), (false, 2));
            shown.set(shown.get() + 1);
        }
    });
    let shown = shown.get();
    assert!(
        shown > cases / 4,
        "{shown} screens shown over {cases} cases"
    );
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
