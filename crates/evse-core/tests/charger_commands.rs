//! Spec `charge-control` scenarios of task group 4 (change `m1-charge-control`): command
//! validation (D8), modes Normal/Off (D6), user limits and the wall clock (D7, D9), the
//! controller button (D6) and the installer maximum changed in place (D12). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, config, normal, ChargerHarness, Grid, BY_USER, INSTALLER_MAX_MA};
use evse_core::charger::{
    ButtonAction, ChargeStatus, ChargerConfig, Command, EventKind, Mode, PauseCause, Rejected,
    TemporarySetting, UserSettings, Warning, MIN_OFF_MS, PLAUSIBLE_UNIX_S,
};
use evse_core::constraints::{CapSource, Gate, Gates};
use link_support::{line, Cause, FakeController, FrontButton, Override};
use rapi::link::{Health, TargetKind};

const OUT_OF_RANGE: Rejected = Rejected::LimitOutOfRange {
    min_ma: 6000,
    max_ma: INSTALLER_MAX_MA,
};

/// Charging, past Nova's start window (D11 amendment B), at `limit_ma`.
fn charging(limit_ma: u32) -> ChargerHarness {
    let mut h = ChargerHarness::started(at_events(FakeController::charging_v9()), limit_ma);
    h.advance(60_000);
    h
}

/// The controller reports its state changes with `$AT` after each reply, as v9 does.
fn at_events(mut ctl: FakeController) -> FakeController {
    ctl.at_events = true;
    ctl
}

fn heartbeat_gate() -> Gates {
    let mut g = Gates::NONE;
    g.insert(Gate::HeartbeatUnavailable);
    g
}

fn button_events(h: &ChargerHarness, from: usize) -> Vec<(bool, ButtonAction)> {
    h.events[from..]
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::Button { long_press, action } => Some((long_press, action)),
            _ => None,
        })
        .collect()
}

// ---- 4.1 validation ----------------------------------------------------------------------

/// Spec `charge-schedule`, "Mode Scheduled needs the schedule", "Schedule off".
#[test]
fn scenario_mode_scheduled_with_the_schedule_off() {
    let mut h = charging(16_000);
    for from in [Mode::Normal, Mode::Off] {
        h.command(Command::SetMode(from)).unwrap();
        let rev = h.ch.state(h.now).settings_rev;
        assert_eq!(
            h.command(Command::SetMode(Mode::Scheduled)),
            Err(Rejected::ScheduleOff)
        );
        let s = h.ch.state(h.now);
        assert_eq!((s.settings.mode, s.settings_rev), (from, rev));
    }
}

/// Before core 0 gives the schedule, or without one.
#[test]
fn a_restored_mode_scheduled_does_not_charge_without_a_schedule() {
    let settings = UserSettings {
        mode: Mode::Scheduled,
        ..normal(16_000)
    };
    let ctl = at_events(FakeController::charging_v9());
    let mut h = ChargerHarness::new(config(), settings, ctl);
    h.start();
    h.advance(120_000);
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.mode, Mode::Scheduled);
    assert_eq!(h.ctl.state, 0xFE);
    assert!(s.closed.iter().eq([Gate::Schedule]));
}

#[test]
fn scenario_limit_below_the_j1772_minimum() {
    let mut h = charging(16_000);
    let rev = h.ch.state(h.now).settings_rev;
    assert_eq!(
        h.command(Command::SetPermanentLimit { limit_ma: 5000 }),
        Err(OUT_OF_RANGE)
    );
    let s = h.ch.state(h.now);
    assert_eq!((s.settings.permanent_ma, s.settings_rev), (16_000, rev));
}

#[test]
fn scenario_limit_above_the_installer_maximum() {
    let mut h = charging(16_000);
    assert_eq!(
        h.command(Command::SetPermanentLimit { limit_ma: 40_000 }),
        Err(OUT_OF_RANGE)
    );
    assert_eq!(h.ch.settings().permanent_ma, 16_000);
    assert_eq!(
        h.command(Command::SetTemporaryLimit {
            limit_ma: 40_000,
            duration_s: 600
        }),
        Err(OUT_OF_RANGE)
    );
    assert_eq!(
        h.command(Command::SetTemporaryLimit {
            limit_ma: 10_000,
            duration_s: 59
        }),
        Err(Rejected::DurationOutOfRange {
            min_s: 60,
            max_s: 86_400
        })
    );
}

#[test]
fn scenario_repeated_mode_command() {
    let mut h = charging(16_000);
    let before = h.settings_events();
    let a = h.command(Command::SetMode(Mode::Off));
    let b = h.command(Command::SetMode(Mode::Off));
    assert_eq!(a, b);
    assert!(a.is_ok());
    assert_eq!(h.settings_events(), before + 1);
}

/// `m6-github-update` 2.7: a command about the stored settings is told even when it changes nothing;
/// one that is refused or for the moment only is not.
#[test]
fn a_command_about_the_settings_is_told_even_without_a_change() {
    let mut h = charging(16_000);
    assert!(h
        .command(Command::SetPermanentLimit { limit_ma: 5_000 })
        .is_err());
    for transient in [Command::Pause, Command::Resume, Command::StopBoost] {
        let _ = h.command(transient);
    }
    assert!(!h.ch.settings_asked());
    let before = h.settings_events();
    h.command(Command::SetPermanentLimit { limit_ma: 16_000 })
        .expect("accepted");
    assert_eq!(h.settings_events(), before);
    assert!(h.ch.settings_asked());
}

#[test]
fn scenario_resume_with_a_closed_gate() {
    let mut ctl = FakeController::charging_v9();
    ctl.heartbeat_supported = false;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    assert!(h
        .ch
        .state(h.now)
        .closed
        .contains(Gate::HeartbeatUnavailable));
    let from = h.sent.len();
    let r = h.command(Command::Resume);
    assert_eq!(r, Err(Rejected::GateClosed(heartbeat_gate())));
    assert_eq!(Gate::HeartbeatUnavailable.reason(), "heartbeat unavailable");
    h.advance(5000);
    assert!(h.control_frames_from(from).is_empty());
}

// ---- 4.2 modes ---------------------------------------------------------------------------

#[test]
fn scenario_off_during_charge() {
    let mut h = charging(16_000);
    h.advance(100_000 - h.now - 1500);
    // A `$GG` poll is in flight (its reply is lost) when Off is accepted.
    h.ctl.override_next("GG", Override::Mute);
    h.advance_until(2000, |h| h.sent.last().is_some_and(|s| s.body == "GG"));
    let accepted_at = h.now;
    let from = h.sent.len();
    h.ch.command(h.now, Command::SetMode(Mode::Off)).unwrap();
    h.mode_off = true;
    // The link holds the pause target before any other call (D6).
    let target = h.target();
    assert!(
        matches!(target, Some(TargetKind::Pause | TargetKind::PauseUnlock)),
        "pause from the accepting call: {target:?}"
    );
    h.pump();
    h.advance(2000);
    assert_eq!(h.control_frames_from(from).first(), Some(&"FS"));
    let fs = h.index_of(from, "FS").unwrap();
    assert!(h.sent[fs].at_ms <= accepted_at + 2000);
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

#[test]
fn scenario_off_during_a_controller_fault() {
    let mut h = charging(16_000);
    let fault = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&fault);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(10_000);
    assert_eq!(h.count(from, "FS"), 0, "no $FS during the fault");
    let from = h.sent.len();
    let ok = h.ctl.recover(h.now);
    h.inject(&ok);
    assert_eq!(h.control_frames_from(from).first(), Some(&"FS"));
}

#[test]
fn scenario_off_while_the_link_is_down() {
    let mut h = charging(16_000);
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    assert!(h.command(Command::SetMode(Mode::Off)).is_ok());
    assert_eq!(h.status(), ChargeStatus::Unknown);
    let from = h.sent.len();
    h.ctl.mute = false;
    h.advance_until(20_000, |h| h.health() == Health::Up);
    h.advance(3000);
    let control = h.control_frames_from(from);
    let fs = control.iter().position(|b| *b == "FS").expect("FS");
    assert!(!control[..fs].contains(&"FE"));
    assert_eq!(h.ctl.state, 0xFE);
}

#[test]
fn scenario_local_resume_while_off() {
    let mut ctl = FakeController::charging_v9();
    ctl.button = FrontButton::Kept; // the button stays local
    ctl.at_events = true;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE);
    let from = h.sent.len();
    let pressed_at = h.now;
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x03);
    h.inject(&at);
    h.advance(1000);
    let fs = h.index_of(from, "FS").expect("FS again");
    assert!(h.sent[fs].at_ms <= pressed_at + 1000);
    assert_eq!(h.ctl.state, 0xFE);
}

// ---- 4.3 limits --------------------------------------------------------------------------

#[test]
fn scenario_user_lowers_the_limit_during_charge() {
    let mut h = charging(32_000);
    h.advance(50_000 + 60_000 - h.now);
    let at = h.now;
    let from = h.sent.len();
    h.command(Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    h.advance(2000);
    assert_eq!(h.control_frames_from(from).first(), Some(&"SC 10 V"));
    assert!(h.sent[h.index_of(from, "SC 10 V").unwrap()].at_ms <= at + 2000);
    assert_eq!(h.ctl.capacity_a, 10);
}

#[test]
fn scenario_raise_passes_through_the_caps() {
    let mut ctl = FakeController::charging_v9();
    ctl.pp_cable_a = Some(20);
    ctl.ge_flags |= 0x0040;
    ctl.state = 0x01;
    let mut h = ChargerHarness::started(ctl, 10_000);
    h.advance(31_000);
    h.ctl.state = 0x03;
    let at = h.ctl.at_line();
    h.inject(&at);
    h.advance(5000);
    assert_eq!(h.ctl.capacity_a, 10);
    let from = h.sent.len();
    h.command(Command::SetPermanentLimit { limit_ma: 32_000 })
        .unwrap();
    h.advance(2000);
    assert_eq!(h.control_frames_from(from), vec!["SC 20 V"]);
    assert_eq!(h.ch.state(h.now).binding, CapSource::Cable);
}

fn with_clock(limit_ma: u32) -> ChargerHarness {
    let mut h = charging(limit_ma);
    h.set_wall_clock(1_798_758_000);
    h
}

#[test]
fn scenario_temporary_limit_ends() {
    let mut h = with_clock(32_000);
    let t0 = h.now;
    h.command(Command::SetTemporaryLimit {
        limit_ma: 10_000,
        duration_s: 7200,
    })
    .unwrap();
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 10);
    h.advance(t0 + 7_200_000 - 1 - h.now);
    assert!(matches!(
        h.target(),
        Some(TargetKind::Run { current_a: 10, .. })
    ));
    let events = h.events.len();
    h.advance(2000);
    assert!(matches!(
        h.target(),
        Some(TargetKind::Run { current_a: 32, .. })
    ));
    assert_eq!(h.ctl.capacity_a, 32);
    assert!(h.events[events..]
        .iter()
        .any(|e| e.kind == EventKind::Settings(normal(32_000))));
    assert_eq!(h.ch.settings().temporary, None);
}

#[test]
fn scenario_clear_the_temporary_limit() {
    let mut h = with_clock(16_000);
    h.command(Command::SetTemporaryLimit {
        limit_ma: 10_000,
        duration_s: 3600,
    })
    .unwrap();
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 10);
    let rev = h.command(Command::ClearTemporaryLimit).unwrap();
    h.advance(1000);
    assert_eq!(h.ctl.capacity_a, 16);
    assert!(h.has_event(EventKind::Settings(normal(16_000))));
    assert_eq!(
        h.command(Command::ClearTemporaryLimit),
        Ok(rev),
        "idempotent"
    );
}

// ---- 4.4 clock and restored settings ------------------------------------------------------

#[test]
fn scenario_temporary_limit_without_a_clock() {
    let mut h = charging(32_000);
    assert_eq!(
        h.command(Command::SetTemporaryLimit {
            limit_ma: 10_000,
            duration_s: 3600
        }),
        Err(Rejected::ClockNotSet)
    );
    h.set_wall_clock(PLAUSIBLE_UNIX_S - 1);
    assert_eq!(
        h.command(Command::SetTemporaryLimit {
            limit_ma: 10_000,
            duration_s: 3600
        }),
        Err(Rejected::ClockNotSet),
        "implausible clock"
    );
}

fn restored(permanent_ma: u32, limit_ma: u32, set_at: u64, until: u64) -> ChargerHarness {
    let settings = UserSettings {
        mode: Mode::Normal,
        permanent_ma,
        temporary: Some(TemporarySetting {
            limit_ma,
            set_at_unix_s: set_at,
            until_unix_s: until,
        }),
    };
    let mut h = ChargerHarness::new(config(), settings, FakeController::charging_v9());
    h.start();
    h.advance(5000);
    h
}

#[test]
fn scenario_restored_before_the_clock_is_set() {
    let mut h = restored(32_000, 10_000, 1_798_758_000, 1_798_761_600);
    assert_eq!(h.ch.state(h.now).user_limit_ma, 10_000);
    assert_eq!(h.ctl.capacity_a, 10);
    h.advance(3_600_000);
    assert_eq!(
        h.ch.state(h.now).user_limit_ma,
        10_000,
        "never ends without a clock"
    );
}

#[test]
fn scenario_raising_temporary_limit_not_restored_after_a_restart() {
    let mut h = restored(16_000, 32_000, 1_798_758_000, 1_798_761_600);
    let s = h.ch.state(h.now);
    assert_eq!((s.user_limit_ma, s.settings.temporary), (16_000, None));
    assert_eq!(s.settings_rev, 1, "persisted without that limit");
    assert!(h.has_event(EventKind::Settings(normal(16_000))));
    assert!(!h.has_event(EventKind::Warning(Warning::SettingsClamped)));
    // A plausible clock (right or wrong) does not bring it back.
    h.set_wall_clock(1_798_758_100);
    h.advance(10_000);
    assert_eq!(h.ch.state(h.now).user_limit_ma, 16_000);
    assert!(h.ch.state(h.now).permitted_ma <= 16_000);
}

#[test]
fn scenario_clock_set_after_the_end_time() {
    let mut h = restored(32_000, 10_000, 1_798_758_000, 1_798_761_600);
    h.set_wall_clock(1_798_765_200);
    let s = h.ch.state(h.now);
    assert_eq!(s.user_limit_ma, 32_000);
    assert_eq!(s.settings.temporary, None);
    assert!(h.has_event(EventKind::Settings(normal(32_000))));
}

#[test]
fn scenario_clock_earlier_than_the_set_time() {
    let mut h = restored(32_000, 10_000, 1_798_758_000, 1_798_761_600);
    h.set_wall_clock(1_767_225_600);
    let s = h.ch.state(h.now);
    assert_eq!(s.user_limit_ma, 10_000);
    assert!(s.settings.temporary.is_some());
    // A plausible clock later fixes the end, never extending it.
    h.set_wall_clock(1_798_761_000);
    h.advance(599_000);
    assert_eq!(h.ch.state(h.now).user_limit_ma, 10_000);
    h.advance(2000);
    assert_eq!(h.ch.state(h.now).user_limit_ma, 32_000);
}

#[test]
fn scenario_restored_mode_off() {
    let settings = UserSettings {
        mode: Mode::Off,
        ..normal(32_000)
    };
    let mut h = ChargerHarness::new(config(), settings, FakeController::charging_v9());
    h.start();
    h.advance(70_000);
    let control = h.control_frames_from(0);
    assert_eq!(control.first(), Some(&"FS"), "{control:?}");
    assert_eq!(h.count(0, "FE"), 0);
    assert_eq!(h.status(), by_nova(PauseCause::ModeOff));
}

#[test]
fn scenario_restored_limit_above_the_installer_maximum() {
    let mut h = ChargerHarness::new(config(), normal(40_000), FakeController::charging_v9());
    h.start();
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.permanent_ma, 32_000);
    assert_eq!(s.settings_rev, 1);
    assert!(h.has_event(EventKind::Warning(Warning::SettingsClamped)));
}

#[test]
fn scenario_settings_change_survives_event_overflow() {
    let mut h = charging(32_000);
    let rev = h.ch.state(h.now).settings_rev;
    h.drain = false;
    h.ch.command(h.now, Command::SetPermanentLimit { limit_ma: 10_000 })
        .unwrap();
    let seq = h.ch.state(h.now).seq;
    // 40 more events (long presses are only reported) before any is drained.
    for _ in 0..40 {
        let an = h.ctl.press_button(h.now, true);
        h.ch.handle_bytes(h.now, &an);
    }
    let s = h.ch.state(h.now);
    assert_eq!(s.seq, seq + 40);
    assert!(s.events_dropped >= 8);
    assert_eq!(s.settings.permanent_ma, 10_000);
    assert_eq!(s.settings_rev, rev + 1);
}

// ---- 4.5 button --------------------------------------------------------------------------

#[test]
fn scenario_button_disabled_at_sync() {
    let h = charging(16_000);
    let ff = h.index_of(0, "FF B 0").expect("FF B 0");
    assert_eq!(h.count(0, "FF B 0"), 1);
    assert_eq!(h.sent[ff + 1].body, "GE", "verified with $GE");
    assert!(h.ch.state(h.now).button_owned);
    assert_eq!(h.ctl.ge_flags & 0x8000, 0x8000);
    // Already disabled: nothing written.
    let mut ctl = FakeController::charging_v9();
    ctl.ge_flags |= 0x8000;
    let h = ChargerHarness::started(ctl, 16_000);
    assert!(!h.sent.iter().any(|s| s.body.starts_with("FF")));
    assert!(h.ch.state(h.now).button_owned);
}

#[test]
fn scenario_short_press_while_charging() {
    let mut h = charging(16_000);
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    assert_eq!(an, line("AN 0"));
    h.inject(&an);
    assert_eq!(h.control_frames_from(from).first(), Some(&"FS"));
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::Paused)]
    );
}

#[test]
fn scenario_short_press_while_paused_by_the_button() {
    let cfg = ChargerConfig {
        resume_dwell_ms: 600_000,
        ..config()
    };
    let mut h = ChargerHarness::new(
        cfg,
        normal(16_000),
        at_events(FakeController::charging_v9()),
    );
    h.start();
    h.advance(65_000);
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(h.ctl.state, 0xFE);
    h.advance(60_001);
    let from = h.sent.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert!(
        h.index_of(from, "FE").is_some(),
        "{:?}",
        h.control_frames_from(from)
    );
    // `Enable()` passes 0x00 for 250 ms before the awake state.
    h.jump(250);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_short_press_with_a_closed_gate() {
    let mut ctl = FakeController::charging_v9();
    ctl.heartbeat_supported = false;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    assert_eq!(h.ctl.state, 0xFE, "held: heartbeat unavailable");
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert!(h.control_frames_from(from).is_empty());
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::ResumeRefused(heartbeat_gate()))]
    );
}

#[test]
fn scenario_short_press_while_held_after_a_reboot() {
    let mut h = charging(16_000);
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    assert_eq!(h.status(), BY_USER);
    h.advance(61_000);
    let boot = h.ctl.boot(h.now, false);
    h.receive(&boot);
    // Nova's `$FS` is lost until every gate is open: the press comes first.
    while !h.ch.state(h.now).closed.is_empty() {
        assert!(h.now < 200_000, "a gate stays closed");
        if h.ctl.pending_overrides() == 0 {
            h.ctl.override_next("FS", Override::Mute);
        }
        h.advance(10);
    }
    assert_eq!(h.status(), BY_USER);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::Resumed)]
    );
    // The lost `$FS` is still in flight for 2 s at most.
    h.advance(3000);
    assert!(
        h.wakes_from(from).any(|s| s.body == "SB"),
        "{:?}",
        h.control_frames_from(from)
    );
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x03, false));
}

/// 0x00 with the boot lock about to be released (no pause held, past the start window,
/// rebooted from state A so the relay was open): a press is only reported, not a resume.
#[test]
fn short_press_while_the_boot_lock_is_about_to_be_released() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.state = 0x01;
    ctl.awake_state = 0x01;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    let boot = h.ctl.boot(h.now, false);
    h.receive(&boot);
    assert_eq!(h.ctl.state, 0x00);
    let events = h.events.len();
    let an = line("AN 0");
    h.receive(&an);
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::Reported)]
    );
    h.pump();
    h.advance(5000);
    assert_eq!(h.ctl.state, 0x01, "reboot from A: the lock is released");
    assert!(!h.ctl.boot_locked);
}

/// Scenario "Controller reboot mid-charge": a reboot during a charge starts the minimum
/// off time (safety review 6.6 item 1, owner decision Q5). The current is re-sent at once,
/// the press is a resume attempt, refused as too soon, and the lock is released 60000 ms
/// after the reboot.
#[test]
fn scenario_controller_reboot_mid_charge() {
    let mut h = charging(16_000);
    let rebooted_at = h.now;
    let from = h.sent.len();
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    assert_eq!(h.sent[from].body, "SC 16 V");
    h.advance(1000);
    assert_eq!(h.status(), by_nova(PauseCause::MinOffTime));
    assert_eq!(
        h.ch.state(h.now).resume_at_ms,
        Some(rebooted_at + MIN_OFF_MS)
    );
    let events = h.events.len();
    let an = line("AN 0");
    h.receive(&an);
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::ResumeRefusedTooSoon)]
    );
    h.pump();
    h.advance(rebooted_at + MIN_OFF_MS - 1000 - h.now);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0x00, true));
    h.advance(2000);
    let sb = h.sent.iter().rev().find(|s| s.body == "SB").expect("SB");
    assert!(sb.at_ms >= rebooted_at + MIN_OFF_MS);
    assert_eq!(h.ctl.state, 0x03);
}

#[test]
fn scenario_short_press_while_unplugged() {
    let mut h = ChargerHarness::started(FakeController::idle_v9(), 16_000);
    h.advance(60_000);
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    h.advance(2000);
    assert!(h.control_frames_from(from).is_empty());
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::Reported)]
    );
}

#[test]
fn scenario_short_press_in_mode_off() {
    let mut h = charging(16_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.advance(2000);
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    h.advance(2000);
    assert!(h.control_frames_from(from).is_empty());
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::IgnoredModeOff)]
    );
}

#[test]
fn scenario_long_press() {
    let mut h = charging(16_000);
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, true);
    assert_eq!(an, line("AN 1"));
    h.inject(&an);
    h.advance(2000);
    assert!(h.control_frames_from(from).is_empty());
    assert_eq!(
        button_events(&h, events),
        vec![(true, ButtonAction::Reported)]
    );
}

#[test]
fn scenario_button_cannot_be_disabled() {
    let mut ctl = FakeController::charging_v9();
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    assert!(h.has_event(EventKind::Warning(Warning::ButtonNotOwned)));
    assert!(!h.ch.state(h.now).button_owned);
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0xFE, "acted on locally");
    h.inject(&at);
    assert_eq!(h.status(), BY_USER);
    h.advance(120_000);
    assert_eq!(h.count(0, "FE"), 0);
}

#[test]
fn scenario_local_resume_ends_a_user_pause() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.command(Command::Pause).unwrap();
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    h.advance(10_000);
    let from = h.sent.len();
    let at = h.ctl.press_button(h.now, false);
    assert_eq!(h.ctl.state, 0x03);
    h.inject(&at);
    h.advance(10_000);
    assert_eq!(h.count(from, "FS"), 0);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// Charging at 16 A on a controller that keeps its button.
fn charging_with_a_local_button() -> ChargerHarness {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(60_000);
    assert!(!h.ch.state(h.now).button_owned);
    h
}

/// Paused by Nova, for 40 s and with the pause read back, on such a controller.
fn paused_with_a_local_button() -> ChargerHarness {
    let mut h = charging_with_a_local_button();
    h.command(Command::Pause).unwrap();
    h.advance(40_000);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    h
}

/// Nova read the older wake of a press after the pause: it pauses once and the pause holds.
fn assert_paused_again(h: &mut ChargerHarness, from: usize) {
    h.advance(120_000);
    assert_eq!(h.count(from, "FS"), 1);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
}

/// Regression (`m2-pause-across-restart` 1.2): the pause was accepted, then dropped, and the
/// car went on charging.
#[test]
fn scenario_pause_after_a_press_whose_report_was_lost() {
    let mut h = paused_with_a_local_button();
    let from = h.sent.len();
    h.ctl.drop_next_at = true;
    assert!(h.ctl.wake_locally(h.now, Cause::Button));
    h.advance(1000);
    assert_eq!(h.ctl.state, 0x03);
    assert_eq!(h.command(Command::Pause), Ok(0));
    assert_paused_again(&mut h, from);
}

#[test]
fn scenario_pause_while_a_press_wakes_the_controller() {
    let mut h = paused_with_a_local_button();
    let from = h.sent.len();
    assert!(h.ctl.wake_locally(h.now, Cause::Button));
    h.advance(100);
    assert_eq!(h.ctl.state, 0x00);
    assert_eq!(h.command(Command::Pause), Ok(0));
    assert_paused_again(&mut h, from);
}

/// The accepted cost: a press made after the pause, but before Nova read the controller
/// asleep, is undone by one `$FS`. The next press resumes.
#[test]
fn scenario_press_before_the_pause_was_read_back() {
    let mut h = paused_with_a_local_button();
    let from = h.sent.len();
    h.command(Command::Pause).unwrap();
    assert!(h.ctl.wake_locally(h.now, Cause::Button));
    h.advance(1000);
    assert_eq!(h.count(from, "FS"), 1);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    h.advance(1000);
    assert!(h.ctl.wake_locally(h.now, Cause::Button));
    h.advance(60_000);
    assert_eq!(h.count(from, "FS"), 1, "one `$FS` per undone wake");
    assert_eq!(h.status(), ChargeStatus::Charging);
}

/// The same two sequences in mode Off, which no wake ends.
#[test]
fn off_holds_after_a_local_wake_not_read_yet() {
    for lost in [false, true] {
        let mut h = paused_with_a_local_button();
        let from = h.sent.len();
        h.ctl.drop_next_at = lost;
        assert!(h.ctl.wake_locally(h.now, Cause::Button));
        h.advance(if lost { 1000 } else { 100 });
        h.command(Command::SetMode(Mode::Off)).unwrap();
        h.advance(120_000);
        assert_eq!(h.count(from, "FS"), 1, "lost: {lost}");
        assert_eq!(h.count(from, "FE"), 0, "lost: {lost}");
        assert_eq!(h.ctl.state, 0xFE, "lost: {lost}");
        assert_eq!(h.status(), by_nova(PauseCause::ModeOff), "lost: {lost}");
    }
}

/// A pause while Nova's own `$FE` has no answer yet: the wake is not a local resume.
#[test]
fn pause_while_a_wake_of_nova_is_pending_holds() {
    for (answered, at_lost) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("answered: {answered}, $AT lost: {at_lost}");
        let mut h = paused_with_a_local_button();
        let from = h.sent.len();
        if !answered {
            h.ctl.override_next("FE", Override::ReplyLost);
        }
        h.ctl.drop_next_at = at_lost;
        h.command(Command::Resume).unwrap();
        assert_eq!(h.count(from, "FE"), 1, "{case}");
        h.advance(100);
        assert_eq!(h.ctl.state, 0x00, "{case}");
        h.command(Command::Pause).unwrap();
        h.advance(120_000);
        assert_eq!(h.count(from, "FE"), 1, "{case}");
        assert_eq!(h.ctl.state, 0xFE, "{case}");
        assert_eq!(h.status(), BY_USER, "{case}");
        h.command(Command::Resume).unwrap();
        h.advance(6000);
        assert_eq!(h.status(), ChargeStatus::Charging, "{case}");
    }
}

#[test]
fn scenario_controller_wake_does_not_end_a_user_pause() {
    // Without a button, no press explains the wake either (`m3-restart-without-button`).
    for button in [FrontButton::Obeys, FrontButton::Absent] {
        let mut ctl = at_events(FakeController::charging_v9());
        ctl.button = button;
        let mut h = ChargerHarness::started(ctl, 16_000);
        h.advance(60_000);
        let owned = h.ch.state(h.now).button_owned;
        assert_eq!(owned, button == FrontButton::Obeys);
        h.command(Command::Pause).unwrap();
        assert_eq!(h.ctl.state, 0xFE);
        h.advance(10_000);
        let from = h.sent.len();
        let woke_at = h.now;
        let at = h.ctl.wake_by_itself(h.now);
        h.inject(&at);
        h.advance(1000);
        let fs = h.index_of(from, "FS").expect("FS again");
        assert!(h.sent[fs].at_ms <= woke_at + 1000, "{button:?}");
        assert_eq!(h.status(), by_nova(PauseCause::UserPause), "{button:?}");
    }
}

#[test]
fn scenario_short_press_during_a_fault() {
    let mut h = charging(16_000);
    let fault = h.ctl.enter_fault(h.now, 0x06);
    h.inject(&fault);
    let from = h.sent.len();
    let events = h.events.len();
    let an = h.ctl.press_button(h.now, false);
    h.inject(&an);
    h.advance(2000);
    assert!(h.control_frames_from(from).is_empty());
    assert_eq!(
        button_events(&h, events),
        vec![(false, ButtonAction::Reported)]
    );
}

// ---- 4.6 installer maximum ---------------------------------------------------------------

#[test]
fn scenario_installer_lowers_the_maximum_during_a_charge() {
    let mut h = charging(32_000);
    assert_eq!(h.ctl.capacity_a, 32);
    let rev = h.ch.state(h.now).settings_rev;
    let from = h.sent.len();
    h.set_installer_max(16_000);
    assert_eq!(h.control_frames_from(from).first(), Some(&"SC 16 V"));
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.permanent_ma, 16_000);
    assert_eq!(s.settings_rev, rev + 1);
    assert!(h.has_event(EventKind::Warning(Warning::SettingsClamped)));
    assert_eq!(h.ctl.capacity_a, 16);
}

#[test]
fn scenario_user_pause_kept_across_an_installer_change() {
    let mut h = charging(16_000);
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    assert_eq!(h.status(), BY_USER);
    let from = h.sent.len();
    h.set_installer_max(20_000);
    h.advance(70_000);
    h.set_installer_max(10_000);
    h.advance(70_000);
    assert_eq!(h.count(from, "FE"), 0);
    assert_eq!(h.status(), BY_USER);
}

#[test]
fn scenario_installer_maximum_zero() {
    let cfg = ChargerConfig::new(0);
    let mut h = ChargerHarness::new(
        cfg,
        UserSettings::defaults(&cfg),
        FakeController::charging_v9(),
    );
    h.start();
    h.advance(5000);
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.permanent_ma, 6000);
    assert_eq!(s.user_limit_ma, 6000);
    assert!(s.closed.contains(Gate::InstallerConfigInvalid));
    assert_eq!(h.ctl.state, 0xFE, "paused");
    // Set at run time.
    let mut h = charging(16_000);
    h.set_installer_max(0);
    let s = h.ch.state(h.now);
    assert_eq!(s.settings.permanent_ma, 6000);
    assert!(s.closed.contains(Gate::InstallerConfigInvalid));
    assert_eq!(
        h.command(Command::SetPermanentLimit { limit_ma: 6000 }),
        Err(Rejected::LimitOutOfRange {
            min_ma: 6000,
            max_ma: 0
        })
    );
}

// ---- review fixes ------------------------------------------------------------------------

/// A refused command changes nothing, not even through an evaluation it would trigger:
/// a temporary limit that ended since the last call is not dropped by it (no `Settings`
/// event), and the next tick drops it.
#[test]
fn refused_command_emits_no_event() {
    let mut h = charging(32_000);
    h.set_wall_clock(1_798_758_000);
    h.command(Command::SetTemporaryLimit {
        limit_ma: 10_000,
        duration_s: 60,
    })
    .unwrap();
    let rev = h.ch.state(h.now).settings_rev;
    h.jump(61_000);
    let events = h.events.len();
    for cmd in [
        Command::SetPermanentLimit { limit_ma: 5000 },
        Command::SetTemporaryLimit {
            limit_ma: 10_000,
            duration_s: 10,
        },
    ] {
        // Directly: the harness would also take frames, which is an input call.
        assert!(h.ch.command(h.now, cmd).is_err());
        h.drain_events();
    }
    assert_eq!(h.events.len(), events, "{:?}", &h.events[events..]);
    assert_eq!(h.ch.state(h.now).settings_rev, rev);
    h.advance(10);
    assert_eq!(h.ch.state(h.now).settings.temporary, None);
    assert_eq!(h.ch.state(h.now).settings_rev, rev + 1);
}

/// "Button not under Nova control" is a change, not a per-resync report.
#[test]
fn button_warning_is_not_repeated_at_every_resync() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    for _ in 0..2 {
        let generation = h.ch.link().snapshot().sync_generation;
        h.ctl.mute = true;
        h.advance_until(20_000, |h| h.health() == Health::Down);
        h.ctl.mute = false;
        h.advance_until(30_000, |h| {
            h.health() == Health::Up && h.ch.link().snapshot().sync_generation > generation
        });
        h.advance(5000);
    }
    let warnings = h
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Warning(Warning::ButtonNotOwned))
        .count();
    assert_eq!(warnings, 1);
}

/// D10: an untested generation is read with the nearest table, so Nova still takes the
/// button over.
#[test]
fn scenario_button_ownership_on_an_untested_controller() {
    let mut ctl = FakeController::charging_v9();
    ctl.version = "10.0.0";
    let h = ChargerHarness::started(ctl, 16_000);
    assert!(h.has_event(EventKind::Warning(Warning::UntestedController)));
    assert!(!h.has_event(EventKind::Warning(Warning::ButtonNotOwned)));
    assert!(h.ch.state(h.now).button_owned);
}

/// A controller that answers `$OK` to `$FF B 0` but never shows the bit costs one takeover
/// (3 `$FF`, each an EEPROM write), not 3 per resync, until its firmware string changes.
#[test]
fn button_takeover_is_not_retried_while_the_bit_never_follows() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.button = FrontButton::Kept;
    let mut h = ChargerHarness::started(ctl, 16_000);
    h.advance(20_000);
    assert!(h.has_event(EventKind::Warning(Warning::ButtonNotOwned)));
    let first = h.ctl.ff_received;
    assert!(first >= 1);
    for _ in 0..3 {
        let generation = h.ch.link().snapshot().sync_generation;
        h.ctl.mute = true;
        h.advance_until(20_000, |h| h.health() == Health::Down);
        h.ctl.mute = false;
        h.advance_until(30_000, |h| {
            h.health() == Health::Up && h.ch.link().snapshot().sync_generation > generation
        });
        h.advance(10_000);
    }
    assert_eq!(h.ctl.ff_received, first, "no further EEPROM write");
    // A different firmware string earns a new attempt.
    h.ctl.version = "9.0.1.core";
    let generation = h.ch.link().snapshot().sync_generation;
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    h.ctl.mute = false;
    h.advance_until(30_000, |h| {
        h.health() == Health::Up && h.ch.link().snapshot().sync_generation > generation
    });
    h.advance(10_000);
    assert!(h.ctl.ff_received > first);
}

/// A reboot between `$FF B 0` and its `$GE` cancels the request (`Failed`): that is not
/// "the controller does not follow", so the next sync takes the button again.
#[test]
fn button_takeover_cancelled_by_a_reboot_is_retried_at_the_next_sync() {
    let mut ctl = at_events(FakeController::charging_v9());
    ctl.button = FrontButton::Kept;
    ctl.mute_after_ff_b = true;
    let mut h = ChargerHarness::new(config(), normal(16_000), ctl);
    h.start();
    // `$FF B 0` received, its verifying `$GE` unanswered: reboot now.
    h.advance_until(5_000, |h| h.ctl.ff_received >= 1);
    assert_eq!(h.ctl.ff_received, 1);
    let ab = h.ctl.reboot(h.now, 0x03);
    h.ctl.mute = false;
    h.ctl.mute_after_ff_b = false;
    h.inject(&ab);
    h.advance(20_000);
    assert!(
        h.ctl.ff_received > 1,
        "the next sync asks again: the cancelled request is not a verdict"
    );
}

/// Without a surplus to follow, mode Solar permits no current: no `$FE`, no `$SB`, whatever the
/// user asks for.
#[test]
fn solar_mode_without_a_surplus_never_charges() {
    let mut h = charging(32_000);
    let mut grid = Grid::new(evse_core::shedding::Settings::DISABLED);
    grid.solar.enabled = true;
    h.grid = Some(grid);
    h.advance(1_000);
    let from = h.sent.len();
    h.command(Command::SetMode(Mode::Solar)).unwrap();
    // The hold of a charge without any reading.
    h.advance(420_000);
    let state = h.ch.state(h.now);
    assert_eq!(state.binding, CapSource::Solar);
    assert_eq!(state.permitted_ma, 0);
    h.command(Command::Resume).unwrap();
    h.advance(120_000);
    h.command(Command::SetMode(Mode::Off)).unwrap();
    h.command(Command::SetMode(Mode::Solar)).unwrap();
    h.advance(600_000);
    assert_eq!(h.ch.state(h.now).permitted_ma, 0);
    assert_eq!((h.count(from, "FE"), h.count(from, "SB")), (0, 0));
}
