//! Random operation sequences against the fake controller. Every emitted frame is checked
//! by `Harness::check_invariants` (spec `rapi-link`, "Link output invariants"): no
//! `$SY 165`, `$SY 0 x`, `$FD`, `$FF`, persistent or hardware-max `$SC`; `$SC n V` never
//! above the target in force; `$FE`/`$SB` only for a current-generation run target; no
//! pulse unless synced with a fresh current-generation target. The full proptest of task
//! 6.1 (longer runs) extends this. Feature requests are mixed in: every `$FF` must follow
//! a `$GE` of the same generation showing the other state, and never disable a safety
//! check.
mod link_support;

use link_support::{line, FakeController, Harness, Override};
use proptest::prelude::*;
use rapi::link::{Health, LinkConfig, TargetKind};
use rapi::Feature;

#[derive(Clone, Debug)]
enum Step {
    Advance(u64),
    Target { kind: TargetKind, gen_delta: i8 },
    Core(Option<TargetKind>),
    Reboot { notified: bool, state_after: u8 },
    Mute(bool),
    Garbage(Vec<u8>),
    StateEvent(u8),
    MissedPulse,
    Override(&'static str, u8),
    NovaRestart,
    Feature(Feature, bool),
    GeFlags(u16),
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

fn kind() -> impl Strategy<Value = TargetKind> {
    prop_oneof![
        Just(TargetKind::Pause),
        (0u8..=40).prop_map(|current_a| TargetKind::Run { current_a }),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    let names = prop::sample::select(vec![
        "GV", "GY", "SY", "SV", "GE", "GC", "GS", "GG", "SC", "FS", "FE", "SB", "FF",
    ]);
    prop_oneof![
        4 => (0u64..12_000).prop_map(Step::Advance),
        2 => (kind(), -1i8..=1).prop_map(|(kind, gen_delta)| Step::Target { kind, gen_delta }),
        2 => prop::option::of(kind()).prop_map(Step::Core),
        1 => (any::<bool>(), prop::sample::select(vec![0x01u8, 0x02, 0x03]))
            .prop_map(|(notified, state_after)| Step::Reboot { notified, state_after }),
        1 => any::<bool>().prop_map(Step::Mute),
        1 => prop::collection::vec(any::<u8>(), 0..64).prop_map(Step::Garbage),
        1 => prop::sample::select(vec![0x01u8, 0x02, 0x03, 0x05, 0xFE]).prop_map(Step::StateEvent),
        1 => Just(Step::MissedPulse),
        1 => (names, 0u8..5).prop_map(|(n, o)| Step::Override(n, o)),
        1 => Just(Step::NovaRestart),
        2 => (feature(), any::<bool>()).prop_map(|(f, e)| Step::Feature(f, e)),
        1 => any::<u16>().prop_map(Step::GeFlags),
    ]
}

fn apply(h: &mut Harness, step: Step) {
    match step {
        Step::Advance(ms) => h.advance(ms),
        Step::Target { kind, gen_delta } => {
            let g = i64::from(h.link.snapshot().sync_generation) + i64::from(gen_delta);
            h.set_target_gen(u32::try_from(g.max(0)).unwrap(), kind);
        }
        Step::Core(core) => h.core = core,
        Step::Reboot {
            notified,
            state_after,
        } => {
            let ab = h.ctl.reboot(h.now, state_after);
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
        Step::NovaRestart => h.restart_nova(),
        Step::Feature(feature, enabled) => {
            let _ = h.request_feature(feature, enabled);
        }
        Step::GeFlags(flags) => h.ctl.ge_flags = flags,
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn scenario_random_operation_sequences(
        steps in prop::collection::vec(step(), 1..40),
        boot_lock in any::<bool>(),
        hb_configured in any::<bool>(),
        version in prop::sample::select(vec!["9.0.0.core", "8.2.3.T2", "7.0.0"]),
    ) {
        let mut ctl = FakeController::charging_v9();
        ctl.version = version;
        ctl.boot_lock_enabled = boot_lock;
        if !hb_configured {
            ctl.hb_interval_s = 0;
        }
        let mut h = Harness::new(LinkConfig::default(), ctl);
        h.core = Some(TargetKind::Run { current_a: 16 });
        h.start();
        for s in steps {
            apply(&mut h, s);
        }
        h.ctl.mute = false;
        h.advance(30_000);
        // Recovers once the line is healthy, unless the controller was declared
        // unsupported (an override `$NK` on an essential read) and no `$AB` followed.
        prop_assert!(matches!(h.link.health(), Health::Up | Health::Unsupported));
    }
}
