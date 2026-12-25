//! Change `m2-grid-voltage`, task 1.6, spec "Random voltage sequences": the link against
//! a controller model whose `m_Voltage` is set by each `$SV` it runs and reset to its build
//! default (120000, 230000 or 240000 mV) by a reboot or a service-level change.
//!
//! Random effective voltages (in and out of range, defaults included), `$SV` answers
//! (`$OK`, `$NK` with and without sequence id, a reply lost before or after the controller
//! ran the frame, an unusable reply), lost `$GG` replies, link cuts, controller reboots with
//! and without `$AB` at any frame boundary (also just before a `$SV`), frames buffered
//! during a POST and run after it, service-level changes and Nova restarts.
//!
//! Checked on every frame by the harness: no `$SV` outside 80000..=480000 mV or at a
//! controller default (L1, L6); every synced `$SV` 30000 ms after the previous `$SV`, the
//! next frame after a `$GG` reply showing a value Nova sent (L2, L7), and not taken while a
//! control frame, pulse, `$SY` clear or `$SB` was due (L8). Checked by the independent
//! `voltage::Model`, the boot lock disabled and the controller idle so that the `$GG`
//! voltage is the only lost-reboot detector: every lost reboot the link reports is one the
//! model predicts, and the reverse; none while the controller kept a value Nova sent; every
//! `$GG` reply of a controller back at its default, while the check is on, is one (L3);
//! synced `$SV` only while the check is on, after a matching `$GG`, the unresolved value
//! first (L4, L5); the loop breaker as specified (L9).
mod link_support;

use link_support::voltage::Model;
use link_support::{
    hold_gg_then, without_boot_notice, FakeController, FrameHook, Harness, Override,
};
use proptest::prelude::*;
use rapi::link::{Health, LinkConfig, Start, TargetKind};

#[derive(Clone, Debug)]
enum Step {
    Advance(u64),
    Voltage(u32),
    SvAnswer(u8),
    GgLost(bool),
    Cut(bool),
    Reboot {
        notified: bool,
    },
    BeforeFrame(&'static str, FrameHook),
    PowerOn,
    FinishBoot {
        notified: bool,
    },
    ServiceLevel,
    Current(u8),
    NovaRestart,
    /// A `$GG` held in flight while the target current and the voltage change, then its
    /// reply: a control frame and a `$SV` may be due in the same slot (L8).
    HeldGg {
        current_a: u8,
        mv: u32,
    },
}

fn voltage() -> impl Strategy<Value = u32> {
    prop_oneof![
        3 => 80_000u32..=480_000,
        2 => prop::sample::select(vec![120_000u32, 230_000, 240_000]),
        2 => prop::sample::select(vec![
            119_999u32, 120_001, 229_999, 230_001, 239_999, 240_001, 231_000, 236_400, 236_900,
        ]),
        1 => prop::sample::select(vec![0u32, 79_999, 480_001, u32::MAX]),
    ]
}

fn hook() -> impl Strategy<Value = FrameHook> {
    prop::sample::select(vec![
        FrameHook::SilentReboot,
        FrameHook::NotifiedReboot,
        FrameHook::ServiceLevel,
        FrameHook::PowerOn,
    ])
}

fn step() -> impl Strategy<Value = Step> {
    let names = prop::sample::select(vec!["SV", "GG", "GS", "GC", "GP", "SC", "GV", "GE"]);
    prop_oneof![
        3 => (0u64..3000).prop_map(Step::Advance),
        3 => (25_000u64..40_000).prop_map(Step::Advance),
        4 => voltage().prop_map(Step::Voltage),
        3 => (0u8..6).prop_map(Step::SvAnswer),
        1 => any::<bool>().prop_map(Step::GgLost),
        1 => any::<bool>().prop_map(Step::Cut),
        1 => any::<bool>().prop_map(|notified| Step::Reboot { notified }),
        2 => (names, hook()).prop_map(|(n, h)| Step::BeforeFrame(n, h)),
        1 => Just(Step::PowerOn),
        1 => any::<bool>().prop_map(|notified| Step::FinishBoot { notified }),
        1 => Just(Step::ServiceLevel),
        1 => (6u8..=32).prop_map(Step::Current),
        1 => Just(Step::NovaRestart),
        2 => (6u8..=32, voltage()).prop_map(|(current_a, mv)| Step::HeldGg { current_a, mv }),
    ]
}

fn sv_answer(o: u8) -> Option<Override> {
    match o {
        0 => Some(Override::Nk("")),
        1 => Some(Override::BareNak),
        2 => Some(Override::Mute),
        3 => Some(Override::ReplyLost),
        4 => Some(Override::Corrupt),
        // `$OK`.
        _ => None,
    }
}

fn run(current_a: u8) -> TargetKind {
    TargetKind::Run {
        current_a,
        start: Start::Unlock,
    }
}

fn finish_boot(h: &mut Harness, notified: bool) {
    if !h.ctl.in_post() {
        return;
    }
    let bytes = h.ctl.finish_boot(h.now, false);
    if notified {
        h.inject(&bytes);
    } else {
        h.inject(&without_boot_notice(&bytes));
    }
}

fn apply(h: &mut Harness, step: Step) {
    match step {
        Step::Advance(ms) => h.advance(ms),
        Step::Voltage(mv) => h.set_voltage(mv),
        Step::SvAnswer(o) => {
            if let Some(o) = sv_answer(o) {
                h.ctl.override_next("SV", o);
            }
        }
        Step::GgLost(after_run) => {
            let o = if after_run {
                Override::ReplyLost
            } else {
                Override::Mute
            };
            h.ctl.override_next("GG", o);
        }
        Step::Cut(mute) => h.ctl.mute = mute,
        Step::Reboot { notified } => {
            if !h.ctl.in_post() {
                let ab = h.ctl.reboot(h.now, h.ctl.awake_state);
                if notified {
                    h.inject(&ab);
                }
            }
        }
        Step::BeforeFrame(name, hook) => h.before_frame = Some((name, hook)),
        Step::PowerOn => {
            if !h.ctl.in_post() {
                h.ctl.power_on(h.now);
            }
        }
        Step::FinishBoot { notified } => finish_boot(h, notified),
        Step::ServiceLevel => {
            if !h.ctl.in_post() {
                h.ctl.change_service_level();
            }
        }
        Step::Current(a) => h.core = Some(run(a)),
        Step::NovaRestart => h.restart_nova(),
        Step::HeldGg { current_a, mv } => {
            hold_gg_then(h, |h| {
                h.core = Some(run(current_a));
                h.set_target_only(run(current_a));
                h.set_voltage(mv);
            });
        }
    }
}

/// One sequence from a synced idle controller, then 60 s of healthy line; every check of
/// the harness and the model has run when this returns, and the liveness one too.
fn run_case(default_mv: u32, nominal_mv: u32, steps: Vec<Step>) -> Harness {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_lock_enabled = false;
    ctl.default_voltage_mv = default_mv;
    let cfg = LinkConfig {
        voltage_mv: nominal_mv,
        ..LinkConfig::default()
    };
    let mut h = Harness::new(cfg, ctl);
    h.core = Some(run(16));
    h.voltage_model = Some(Model::default());
    h.start();
    for s in steps {
        apply(&mut h, s);
    }
    // A healthy line from here on: long enough for a re-send (30 s spacing, 1 s `$GG`).
    h.before_frame = None;
    h.ctl.clear_overrides();
    h.ctl.mute = false;
    finish_boot(&mut h, true);
    h.advance(60_000);
    let model = h.voltage_model.as_ref().expect("model");
    model.finish();
    model.assert_settled(h.voltage_input_mv);
    h
}

/// Coverage of the property test: a plain sequence re-sends `$SV` while synced.
#[test]
fn random_voltage_sequences_send_synced_sv() {
    let h = run_case(
        240_000,
        230_000,
        vec![Step::Advance(31_000), Step::Voltage(236_400)],
    );
    let model = h.voltage_model.as_ref().expect("model");
    assert!(model.synced_svs > 0, "{:?}", h.bodies());
    assert_eq!(h.ctl.voltage_mv, 236_400);
}

/// The sequence that `scenario_random_voltage_sequences` found (change `m2-rapi-late-replies`, task
/// 1.1): the controller answers the `$SV` of the previous Nova after its boot, `$NK` with the id of
/// the new Nova's `$GV`. Kept as a test: a seed dies with a change of the generator.
#[test]
fn late_refusal_of_the_previous_nova_does_not_block_the_charge() {
    let h = run_case(
        120_000,
        120_000,
        vec![
            Step::GgLost(false),
            Step::SvAnswer(2),
            Step::SvAnswer(0),
            Step::NovaRestart,
            Step::BeforeFrame("SV", FrameHook::PowerOn),
            Step::Reboot { notified: true },
            Step::NovaRestart,
            Step::Advance(26_000),
            Step::FinishBoot { notified: false },
        ],
    );
    assert_eq!(h.link.health(), Health::Up);
    assert!(h.link.snapshot().heartbeat_available);
}

/// Spec "Random voltage sequences": at least 10 000 cases.
const CASES: u32 = 10_000;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(CASES))]

    #[test]
    fn scenario_random_voltage_sequences(
        default_mv in prop::sample::select(vec![120_000u32, 230_000, 240_000]),
        nominal_mv in prop_oneof![
            prop::sample::select(vec![120_000u32, 230_000, 240_000, 231_000, 236_437]),
            100_000u32..=260_000,
        ],
        steps in prop::collection::vec(step(), 1..40),
    ) {
        let h = run_case(default_mv, nominal_mv, steps);
        let model = h.voltage_model.as_ref().expect("model");
        prop_assert_eq!(h.link.health(), Health::Up);
        // The controller has the heartbeat: no late answer to an earlier Nova may turn it off.
        prop_assert!(h.link.snapshot().heartbeat_available);
        prop_assert_eq!(h.link.snapshot().voltage_check_disabled, model.tripped);
    }
}
