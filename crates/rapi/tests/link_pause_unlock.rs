//! Spec `rapi-link`, "A paused controller may be unlocked asleep" (change `m2-session-limits`,
//! design D4b, task 1.6). Every `$SB` also meets `link_support::pause_release`. L1.
mod link_support;

use link_support::{line, FakeController, Harness, Override};
use rapi::link::{
    BootLockRefusal, ConsoleLimits, Health, LinkConfig, LinkEvent, Start, TargetKind,
};

/// Room for the `$GS` that follows each `$FS` and each refusal.
const SETTLED_MS: u64 = 20_000;

/// The controller boots in state 0x00 with its lock, `core` in force, 10 A permitted.
fn booted(core: TargetKind, prepare: impl FnOnce(&mut FakeController)) -> Harness {
    let mut ctl = FakeController::charging_v9();
    let boot = ctl.boot(0, false);
    prepare(&mut ctl);
    let mut h = Harness::new(LinkConfig::default(), ctl);
    h.core = Some(core);
    h.set_console_limits(ConsoleLimits {
        permitted_ma: 10_000,
        ..ConsoleLimits::default()
    });
    h.start();
    h.inject(&boot);
    h
}

fn unlocking(prepare: impl FnOnce(&mut FakeController)) -> Harness {
    booted(TargetKind::PauseUnlock, prepare)
}

fn count(h: &Harness, body: &str) -> usize {
    h.bodies().iter().filter(|b| **b == body).count()
}

fn index(h: &Harness, body: &str) -> usize {
    let at = h.bodies().iter().position(|b| *b == body);
    at.unwrap_or_else(|| panic!("no {body}: {:?}", h.bodies()))
}

/// Asleep, unlocked, and never woken.
fn assert_released(h: &Harness) {
    assert_eq!(count(h, "SB"), 1, "{:?}", h.bodies());
    assert_eq!(count(h, "FE"), 0);
    assert_eq!(h.ctl.state, 0xFE);
    assert!(!h.ctl.boot_locked);
    assert!(h.ctl.transitions.iter().all(|t| !matches!(t.to, 1..=3)));
}

fn assert_kept(h: &Harness) {
    assert_eq!(count(h, "SB"), 0, "{:?}", h.bodies());
    assert_eq!(count(h, "FE"), 0);
    assert!(h.ctl.boot_locked);
}

#[test]
fn scenario_asleep_and_locked() {
    let mut h = unlocking(|_| {});
    h.advance(SETTLED_MS);
    assert_released(&h);
    let last = h.link.snapshot();
    assert_eq!(last.state.unwrap().value, 0xFE);
    assert_eq!(last.vflags.unwrap().value & 0x4000, 0);
    // Not sent again, whatever the time.
    h.advance(600_000);
    assert_released(&h);
}

/// The `$FS` answered, the controller stays in 0x00 for a while.
#[test]
fn scenario_not_asleep_yet() {
    let mut h = unlocking(|ctl| ctl.at_events = false);
    let awake = "00 0 00 4000";
    for _ in 0..3 {
        h.ctl.override_next("GS", Override::Ok(awake));
    }
    h.advance_until(SETTLED_MS, |h| h.ctl.pending_overrides() == 0);
    assert!(count(&h, "FS") > 0);
    assert_kept(&h);
    h.advance(SETTLED_MS);
    assert_released(&h);
}

#[test]
fn scenario_current_not_lowered_yet() {
    let mut h = unlocking(|ctl| {
        ctl.eeprom_max_a = 32;
        ctl.capacity_a = 32;
        for _ in 0..12 {
            ctl.override_next("SC", Override::Nk(""));
        }
    });
    h.advance_until(SETTLED_MS, |h| h.ctl.pending_overrides() == 0);
    assert_eq!((h.ctl.state, h.ctl.capacity_a), (0xFE, 32));
    let polls = h.bodies().iter().filter(|b| **b == "GS").count();
    assert!(polls >= 2, "asleep read: {polls} GS");
    assert_kept(&h);
    h.advance(SETTLED_MS);
    assert_released(&h);
    assert_eq!(h.ctl.capacity_a, 10);
    assert!(index(&h, "SC 10 V") < index(&h, "SB"));
}

#[test]
fn scenario_pause_that_does_not_ask_for_it() {
    let mut h = booted(TargetKind::Pause, |_| {});
    h.advance(600_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_kept(&h);
}

#[test]
fn scenario_release_refused() {
    let mut h = unlocking(|ctl| ctl.override_next("SB", Override::Ok("1")));
    h.advance_until(SETTLED_MS, |h| count(h, "SB") == 1);
    let refused = LinkEvent::BootLockRefused(BootLockRefusal::ControllerFault);
    assert!(h.has_event(refused));
    let from = index(&h, "SB");
    h.advance(SETTLED_MS);
    let after = h.bodies_from(from);
    assert_eq!(after.iter().filter(|b| **b == "SB").count(), 2);
    let retry = after.iter().rposition(|b| *b == "SB").unwrap();
    assert!(after[..retry].contains(&"GS"), "{after:?}");
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(count(&h, "FE"), 0);
}

#[test]
fn a_refused_sleep_keeps_the_lock() {
    let mut h = unlocking(|ctl| {
        for _ in 0..10 {
            ctl.override_next("FS", Override::Nk(""));
        }
        ctl.state = 0xFE;
    });
    h.advance(SETTLED_MS);
    assert!(count(&h, "FS") > 0);
    assert_kept(&h);
}

/// Woken then asleep again: that sleep may be a stop of the controller's own.
#[test]
fn a_sleep_after_another_state_needs_its_own_reading() {
    let mut h = booted(TargetKind::Pause, |_| {});
    h.advance(SETTLED_MS);
    let from = h.sent.len();
    h.receive(&line("AT 02 01 10 4000"));
    h.receive(&line("AT fe 01 10 4000"));
    h.core = Some(TargetKind::PauseUnlock);
    h.set_target(TargetKind::PauseUnlock);
    h.advance(SETTLED_MS);
    let after = h.bodies_from(from);
    let sb = after.iter().position(|b| *b == "SB").expect("released");
    assert!(after[..sb].contains(&"GS"), "{after:?}");
}

#[test]
fn a_missed_pulse_is_cleared_before_the_release() {
    let mut h = unlocking(|ctl| {
        ctl.at_events = false;
        for _ in 0..3 {
            ctl.override_next("GS", Override::Ok("00 0 00 4000"));
        }
    });
    h.advance_until(SETTLED_MS, |h| h.ctl.pending_overrides() == 1);
    h.ctl.hb_trigger = 2;
    h.ctl.override_next("SY", Override::Nk(""));
    h.advance(3 * SETTLED_MS);
    assert_released(&h);
    let clears = h.bodies().iter().filter(|b| **b == "SY 30 6").count();
    assert!(clears > 0, "{:?}", h.bodies());
}

/// The link was handed no cap: nothing says which current a wake would find.
#[test]
fn no_cap_no_release() {
    let mut ctl = FakeController::charging_v9();
    let boot = ctl.boot(0, false);
    let mut h = Harness::new(LinkConfig::default(), ctl);
    h.core = Some(TargetKind::PauseUnlock);
    h.start();
    h.inject(&boot);
    h.advance(SETTLED_MS);
    assert_eq!(h.ctl.state, 0xFE);
    assert_kept(&h);
}

#[test]
fn a_stale_target_releases_nothing() {
    let mut h = booted(TargetKind::Pause, |_| {});
    h.advance(SETTLED_MS);
    h.core = None;
    h.set_target_only(TargetKind::PauseUnlock);
    let jump = u64::from(h.link.config().target_ttl_ms);
    h.now += jump;
    h.link.handle_tick(h.now);
    h.pump();
    h.advance(SETTLED_MS);
    assert_kept(&h);
}

/// Each boot is locked again: its own `$FS`, its own reading, its own `$SB`.
#[test]
fn a_reboot_after_the_release_is_released_again() {
    let mut h = unlocking(|_| {});
    h.advance(SETTLED_MS);
    assert_released(&h);
    let from = h.sent.len();
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(SETTLED_MS);
    let after = h.bodies_from(from);
    let (fs, sb) = (
        after.iter().rposition(|b| *b == "FS").unwrap(),
        after.iter().position(|b| *b == "SB").unwrap(),
    );
    assert!(after[fs..sb].contains(&"GS"), "{after:?}");
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, false));
    assert_eq!(h.link.health(), Health::Up);
}

/// The sun is back: the released controller needs `$FE` alone.
#[test]
fn a_wake_target_after_the_release_sends_fe_alone() {
    let mut h = unlocking(|_| {});
    h.advance(SETTLED_MS);
    let from = h.sent.len();
    let run = TargetKind::Run {
        current_a: 10,
        start: Start::Wake,
    };
    h.core = Some(run);
    h.set_target(run);
    h.advance(SETTLED_MS);
    let after = h.bodies_from(from);
    assert!(after.contains(&"FE") && !after.contains(&"SB"), "{after:?}");
    assert_eq!(h.ctl.state, 0x03);
}
