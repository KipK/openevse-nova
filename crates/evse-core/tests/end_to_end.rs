//! End-to-end L1 tests (task 6.3): fake controller → link snapshot → resolver → link
//! target, refreshed at 1 Hz and right after every `Synced`.
//!
//! The fake controller, virtual clock and per-frame invariant checker of the `rapi` link
//! tests are included by path rather than exported from `rapi`, so no test-only API or
//! feature leaks into the codec crate. `rapi` is a dev-dependency only: `evse-core` keeps no
//! runtime dependency (design D1). The snapshot → inputs mapping below is the glue the
//! firmware will own.
//!
//! On top of the `rapi-link` invariants, the harness checks every `$SC n V` against the
//! permitted current of the latest resolution (n × 1000 ≤ `permitted_ma`).
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::cell::Cell;
use std::rc::Rc;

use evse_core::constraints::{resolve, ControllerTarget, Inputs, Reading, UserLimit};
use link_support::{FakeController, Harness};
use proptest::prelude::*;
use rapi::link::{Health, Link, LinkConfig, LinkEvent, Observed, TargetKind};

const INSTALLER_MAX_MA: u32 = 32_000;
/// Three `$GC` periods while idle (30 s each): the slowest poll of the value.
const CURRENT_RANGE_MAX_AGE_MS: u32 = 90_000;
/// Three `$GS` periods (5 s each).
const STATE_MAX_AGE_MS: u32 = 15_000;

/// J1772 fault states (`$GS`/`$AT` field 1), as in `rapi::link`.
fn is_fault_state(state: u8) -> bool {
    matches!(state, 0x04..=0x0B | 0x0E..=0x11)
}

fn reading<T, U>(o: &Observed<T>, max_age_ms: u32, f: impl Fn(&T) -> U) -> Reading<U> {
    Reading {
        value: f(&o.value),
        observed_at_ms: o.observed_at_ms,
        max_age_ms,
    }
}

/// Firmware glue: link snapshot and health → resolver inputs.
fn inputs(link: &Link, now_ms: u64, user: UserLimit) -> Inputs {
    let s = link.snapshot();
    let health = link.health();
    Inputs {
        now_ms,
        installer_max_ma: INSTALLER_MAX_MA,
        controller_max_ma: s
            .controller_max_a
            .as_ref()
            .map(|o| reading(o, CURRENT_RANGE_MAX_AGE_MS, |a| u32::from(*a) * 1000)),
        cable_cap_ma: s.cable_cap_a.as_ref().map(|o| {
            reading(o, CURRENT_RANGE_MAX_AGE_MS, |a| {
                a.map(|a| u32::from(a) * 1000)
            })
        }),
        user,
        // Comms loss is the controller's heartbeat fallback: only while the link is down.
        link_up: health != Health::Down,
        controller_fault: s
            .state
            .as_ref()
            .map(|o| reading(o, STATE_MAX_AGE_MS, |st| is_fault_state(*st))),
        heartbeat_available: s.heartbeat_available,
        controller_supported: health != Health::Unsupported,
        mode_off: false,
    }
}

fn target_kind(target: ControllerTarget) -> TargetKind {
    match target {
        ControllerTarget::Run { current_a } => TargetKind::Run { current_a },
        ControllerTarget::Pause => TargetKind::Pause,
    }
}

fn user_limit(limit_a: u32) -> UserLimit {
    UserLimit {
        permanent_ma: limit_a * 1000,
        temporary: None,
    }
}

/// Harness whose core is the resolver; the returned cell is the user's limit.
fn resolver_harness(ctl: FakeController, limit_a: u32) -> (Harness, Rc<Cell<UserLimit>>) {
    let user = Rc::new(Cell::new(user_limit(limit_a)));
    let mut h = Harness::new(LinkConfig::default(), ctl);
    let core_user = Rc::clone(&user);
    h.core_fn = Some(Box::new(move |link: &Link, now_ms: u64| {
        let r = resolve(&inputs(link, now_ms, core_user.get()));
        (target_kind(r.target), r.permitted_ma)
    }));
    h.start();
    (h, user)
}

fn index_of(h: &Harness, from: usize, body: &str) -> Option<usize> {
    h.sent[from..]
        .iter()
        .position(|s| s.body == body)
        .map(|i| i + from)
}

fn count(h: &Harness, from: usize, body: &str) -> usize {
    h.sent[from..].iter().filter(|s| s.body == body).count()
}

#[test]
fn resolver_core_charges_at_the_user_limit() {
    let (mut h, _) = resolver_harness(FakeController::charging_v9(), 16);
    h.advance(5000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.ctl.capacity_a, 16);
    assert!(h.bodies().contains(&"SC 16 V"));
    assert!(count(&h, 0, "SY") > 0, "pulses run with the resolver core");
}

#[test]
fn scenario_user_lowers_the_limit_during_charge() {
    let (mut h, user) = resolver_harness(FakeController::charging_v9(), 32);
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 32);
    let from = h.sent.len();
    let changed_at = h.now;
    user.set(user_limit(10));
    h.advance(3000);
    let sc = index_of(&h, from, "SC 10 V").expect("SC 10 V");
    // The core refreshes at 1 Hz; the decrease goes first in the scheduler (D4).
    assert!(h.sent[sc].at_ms <= changed_at + 1000);
    assert_eq!(h.ctl.capacity_a, 10);
    assert_eq!(h.core_ceiling_ma, Some(10_000));
}

fn reboot_mid_session(boot_lock: bool) {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = boot_lock;
    let (mut h, _) = resolver_harness(ctl, 16);
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 16);
    let generation = h.link.snapshot().sync_generation;
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    // The target in force is re-sent before the resync starts (D8), within the latest
    // resolution.
    assert_eq!(h.sent[from].body, "SC 16 V");
    assert_eq!(h.core_ceiling_ma, Some(16_000));
    assert_eq!(h.sent[from + 1].body, "GV");
    h.advance(10_000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.link.snapshot().sync_generation, generation + 1);
    assert_eq!(h.ctl.capacity_a, 16);
    assert!(h.link.snapshot().heartbeat_available);
    if boot_lock {
        let sb = index_of(&h, from, "SB").expect("SB after the reboot");
        let sc = h.sent[from + 1..]
            .iter()
            .position(|s| s.body == "SC 16 V")
            .map(|i| i + from + 1);
        assert!(sc.is_some_and(|sc| sc < sb), "SB after the post-sync SC");
        assert!(!h.ctl.boot_locked);
    } else {
        assert_eq!(count(&h, from, "SB"), 0);
    }
    assert_eq!(count(&h, from, "FS"), 0, "no pause across the reboot");
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: false }));
}

#[test]
fn scenario_controller_reboot_mid_session_boot_lock_on() {
    reboot_mid_session(true);
}

#[test]
fn scenario_controller_reboot_mid_session_boot_lock_off() {
    reboot_mid_session(false);
}

#[test]
fn scenario_restart_while_charging_emits_no_fs() {
    let (mut h, _) = resolver_harness(FakeController::charging_v9(), 16);
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 16);
    let from = h.sent.len();
    h.restart_nova();
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.link.snapshot().sync_generation, 1);
    assert_eq!(count(&h, from, "FS"), 0);
    assert_eq!(count(&h, from, "FE"), 0);
    assert_eq!(h.ctl.state, 0x03, "still charging");
    assert_eq!(h.ctl.capacity_a, 16);
}

/// Found by the proptest below (design D8). While the link is down the resolver's
/// decisions are not accepted (the comms-loss cap and a lowered user limit stay on the
/// Nova side). An `$AB` received then must not replay the last accepted, higher target:
/// the immediate re-send carries the comms-loss value, 6 A, until the resync completes.
#[test]
fn reboot_notice_while_down_resends_the_comms_loss_current() {
    let mut ctl = FakeController::charging_v9();
    ctl.boot_lock_enabled = false;
    let (mut h, user) = resolver_harness(ctl, 16);
    h.advance(5000);
    h.ctl.mute = true;
    h.advance(8000);
    assert_eq!(h.link.health(), Health::Down);
    user.set(user_limit(10));
    h.advance(1000);
    // Link down: comms-loss cap and heartbeat gate.
    assert_eq!(h.core_ceiling_ma, Some(6000));
    h.ctl.mute = false;
    let from = h.sent.len();
    let ab = h.ctl.reboot(h.now, 0x03);
    h.inject(&ab);
    // 32 A (EEPROM maximum) -> 6 A (re-send) -> 10 A once synced.
    assert_eq!(h.sent[from].body, "SC 6 V", "comms-loss value");
    assert_eq!(h.sent[from + 1].body, "GV");
    h.advance(5000);
    assert_eq!(h.link.health(), Health::Up);
    assert!(index_of(&h, from + 1, "SC 10 V").is_some());
    assert_eq!(count(&h, from, "SC 16 V"), 0);
    assert_eq!(h.ctl.capacity_a, 10);
}

#[derive(Clone, Debug)]
enum Op {
    Advance(u64),
    UserLimit(u32),
    Reboot { notified: bool, boot_lock: bool },
    NovaRestart,
    Mute(bool),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => (0u64..8000).prop_map(Op::Advance),
        3 => (0u32..=40).prop_map(Op::UserLimit),
        1 => (any::<bool>(), any::<bool>())
            .prop_map(|(notified, boot_lock)| Op::Reboot { notified, boot_lock }),
        1 => Just(Op::NovaRestart),
        1 => any::<bool>().prop_map(Op::Mute),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Every `$SC n V` stays within the resolver's permitted current, and every
    /// `rapi-link` invariant holds, over random limits, reboots, restarts and cuts.
    #[test]
    fn resolver_driven_link_never_exceeds_the_permitted_current(
        ops in prop::collection::vec(op(), 1..30),
    ) {
        let (mut h, user) = resolver_harness(FakeController::charging_v9(), 16);
        for op in ops {
            match op {
                Op::Advance(ms) => h.advance(ms),
                Op::UserLimit(a) => user.set(user_limit(a)),
                Op::Reboot { notified, boot_lock } => {
                    h.ctl.boot_lock_enabled = boot_lock;
                    let ab = h.ctl.reboot(h.now, 0x03);
                    if notified {
                        h.inject(&ab);
                    }
                }
                Op::NovaRestart => h.restart_nova(),
                Op::Mute(m) => h.ctl.mute = m,
            }
        }
        h.ctl.mute = false;
        h.advance(30_000);
        prop_assert_eq!(h.link.health(), Health::Up);
        // Settled: the controller follows the resolver's target.
        match h.link.target_in_force().map(|t| t.kind) {
            Some(TargetKind::Run { current_a }) => {
                prop_assert!(h.ctl.capacity_a <= current_a);
                prop_assert!(u32::from(current_a) * 1000 <= h.core_ceiling_ma.unwrap_or(0));
            }
            Some(TargetKind::Pause) => prop_assert_eq!(h.ctl.state, 0xFE),
            None => prop_assert!(false, "no target in force"),
        }
    }
}
