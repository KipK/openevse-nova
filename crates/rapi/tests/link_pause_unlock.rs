//! Spec `rapi-link`, "A paused controller may be unlocked asleep" and "The sleep behind a release
//! under a pause" (change `m2-session-limits`, design D4b, tasks 1.6 and 1.9). Every `$SB` also meets `link_support::pause_release`. L1.
mod link_support;

use link_support::{line, without_boot_notice, Cause, FakeController, Harness, Override};
use rapi::link::{
    BootLockRefusal, ConsoleLimits, Health, LinkConfig, LinkEvent, Start, TargetKind,
};
use rapi::ConsoleCommand;

/// Room for the `$GS` that follows each `$FS` and each refusal.
const SETTLED_MS: u64 = 20_000;
const HOLD: TargetKind = TargetKind::Run {
    current_a: 10,
    start: Start::Hold,
};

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

/// Asleep and locked under a pause that asks for nothing, right after a `$GS`.
fn just_read(prepare: impl FnOnce(&mut FakeController)) -> Harness {
    read_again(booted(TargetKind::Pause, prepare))
}

fn read_again(mut h: Harness) -> Harness {
    h.advance(SETTLED_MS);
    let polls = count(&h, "GS");
    h.advance_until(SETTLED_MS, |h| count(h, "GS") > polls);
    assert_eq!(h.ctl.state, 0xFE);
    assert_kept(&h);
    h
}

fn ask_for_the_release(h: &mut Harness) {
    h.core = Some(TargetKind::PauseUnlock);
    h.set_target(TargetKind::PauseUnlock);
}

/// With the 5000 ms period of the readings.
#[test]
fn scenario_old_reading() {
    for age_ms in [900, 1_100, 3_000] {
        let mut h = just_read(|_| {});
        let read = h.sent.iter().rfind(|s| s.body == "GS").unwrap().at_ms;
        h.advance(read + age_ms - h.now);
        let from = h.sent.len();
        ask_for_the_release(&mut h);
        assert_eq!(count(&h, "SB"), usize::from(age_ms <= 1_000));
        h.advance(6_000);
        assert_released(&h);
        let sb = h.bodies_from(from).iter().position(|b| *b == "SB").unwrap();
        assert_eq!(h.bodies_from(from)[..sb].contains(&"GS"), age_ms > 1_000);
        assert!(h.sent[from + sb].at_ms <= read + 5_100);
    }
}

/// The `$SB` would wait in the serial port, and start the charge at the end of the boot.
#[test]
fn scenario_reboot_between_the_reading_and_the_release() {
    let mut h = just_read(|_| {});
    h.advance(1_500);
    h.ctl.power_on(h.now);
    h.advance(200);
    ask_for_the_release(&mut h);
    h.advance(3_300);
    let waiting = h.ctl.buffered();
    assert!(!waiting.is_empty(), "nothing was sent meanwhile");
    assert!(!waiting.contains(&"SB".to_string()), "{waiting:?}");
    let boot = h.ctl.finish_boot(h.now, false);
    h.inject(&without_boot_notice(&boot));
    h.advance(3 * SETTLED_MS);
    assert_released(&h);
}

/// Unlocked, that controller would be woken each second of its window.
#[test]
fn scenario_delay_timer_enabled() {
    let mut h = unlocking(|ctl| {
        ctl.at_events = true;
        ctl.delay_timer_window = true;
    });
    h.advance(600_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert_kept(&h);
    h.ctl.delay_timer_window = false;
    h.advance(SETTLED_MS);
    assert_released(&h);

    // What the lock protects from.
    h.ctl.delay_timer_window = true;
    let from = h.ctl.transitions.len();
    h.advance(60_000);
    let wakes = h.ctl.transitions[from..]
        .iter()
        .filter(|t| t.cause == Cause::DelayTimer && t.to == 0x03);
    assert!(wakes.count() > 30);
}

/// The timer changes nothing for a run target.
#[test]
fn a_run_target_releases_a_controller_with_its_delay_timer_on() {
    let mut h = unlocking(|ctl| ctl.delay_timer_window = true);
    h.advance(SETTLED_MS);
    let run = TargetKind::Run {
        current_a: 10,
        start: Start::Wake,
    };
    h.core = Some(run);
    h.set_target(run);
    h.advance(SETTLED_MS);
    assert_eq!((count(&h, "SB"), h.ctl.state), (1, 0x03));
}

/// No voltmeter tells of the reboot either, and the answers to `$GS` are the only state readings.
#[test]
fn scenario_unseen_reboot_to_the_stored_maximum() {
    for at_events in [false, true] {
        let mut h = just_read(|ctl| {
            ctl.voltmeter = true;
            ctl.eeprom_max_a = 32;
            ctl.at_events = at_events;
        });
        assert!(h.ctl.capacity_a <= 10);
        h.advance(1_500);
        let _lost = h.ctl.boot(h.now, false);
        assert_eq!((h.ctl.state, h.ctl.capacity_a), (0x00, 32));
        let from = h.sent.len();
        ask_for_the_release(&mut h);
        // The `$AT` of the sleep tells the current, or the next poll of `$GC`.
        h.advance(if at_events { 10_000 } else { 40_000 });
        let after = h.bodies_from(from);
        let first = |body: &str| after.iter().position(|b| *b == body).unwrap();
        assert!(first("SC 10 V") < first("SB"), "{after:?}");
        assert_released(&h);
        assert_eq!(h.ctl.capacity_a, 10);
        let reboot = LinkEvent::ControllerRebooted { lost_notice: true };
        assert!(!h.has_event(reboot), "seen by something else");
    }
}

/// The controller wakes into 0x00, and the reading that would show it fails at once.
#[test]
fn scenario_console_frame_before_the_release() {
    for frame in ["$FE", "$G3"] {
        // The console wakes only at a current that Nova set in this boot.
        let mut h = booted(HOLD, |_| {});
        h.advance(SETTLED_MS);
        h.core = Some(TargetKind::Pause);
        let mut h = read_again(h);
        let limits = ConsoleLimits {
            ceiling_ma: 32_000,
            ..h.console_limits
        };
        h.set_console_limits(limits);
        let command = ConsoleCommand::parse(frame.as_bytes()).unwrap();
        h.console_only(command).expect("accepted");
        // A `$FE` needs readings of its own first.
        while h.console_bodies().is_empty() {
            assert!(h.step(), "no {frame}");
        }
        h.ctl.override_next("GS", Override::BareNak);
        assert_eq!(h.console_bodies(), [&frame[1..]]);
        let from = h.sent.len();
        ask_for_the_release(&mut h);
        assert_eq!(count(&h, "SB"), 0, "{:?}", h.bodies_from(from));
        // The 0x00 of a `$FE` looks like a reboot: the current is read again too.
        h.advance(2 * SETTLED_MS);
        let after = h.bodies_from(from);
        let sb = after.iter().position(|b| *b == "SB").expect("released");
        assert!(after[..sb].contains(&"GS"), "{after:?}");
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, false));
    }
}

/// The clear is lost, the controller read again and its current too high meanwhile: the `$SC` goes
/// first, then the clear, then the release.
#[test]
fn a_current_to_lower_does_not_let_the_release_pass_the_clear() {
    let mut h = just_read(|_| {});
    h.ctl.override_next("SY", Override::Nk(""));
    h.ctl.override_next("SY", Override::Mute);
    h.advance_until(SETTLED_MS, |h| count(h, "SY 30 6") == 1);
    let from = h.sent.len();
    h.ctl.capacity_a = 20;
    h.ctl.override_next("SC", Override::Nk(""));
    h.receive(&line("AT fe 01 20 4000"));
    h.link.request_status_now(h.now);
    ask_for_the_release(&mut h);
    h.advance(SETTLED_MS);
    let after = h.bodies_from(from);
    assert_eq!(after[..3], ["GS", "SC 10 V", "SY 30 6"]);
    assert_released(&h);
}

/// Nothing else is due, and the reading is fresh.
#[test]
fn the_clear_goes_before_the_release() {
    let mut h = just_read(|_| {});
    h.ctl.override_next("SY", Override::Nk(""));
    h.ctl.override_next("SY", Override::Mute);
    h.advance_until(SETTLED_MS, |h| count(h, "SY 30 6") == 1);
    let from = h.sent.len();
    h.link.request_status_now(h.now);
    ask_for_the_release(&mut h);
    h.advance(3_000);
    assert_eq!(h.bodies_from(from)[..3], ["GS", "SY 30 6", "SB"]);
    assert_released(&h);
}
