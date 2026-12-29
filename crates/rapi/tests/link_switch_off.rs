//! Vehicle-wake D4/D5. The wire checker judges the $GS/$FD pair from the replies it
//! delivered. The controller checks its relay when it executes the frame.
mod link_support;
mod random_ops;

use link_support::{line, Cause, FakeController, FrameHook, Harness, Override};
use proptest::prelude::*;
use random_ops::{apply, step, versions, Step};
use rapi::link::{
    vehicle_presence, ConsoleLimits, Health, LinkConfig, Start, SwitchOff, TargetKind,
};
use rapi::ConsoleCommand;

fn run(start: Start) -> TargetKind {
    TargetKind::Run {
        current_a: 16,
        start,
    }
}

fn sleeping() -> Harness {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0xfe;
    ctl.ev_flag = true;
    ctl.at_events = true;
    let mut h = Harness::started(ctl, Some(run(Start::Hold)));
    h.advance(1500);
    h
}

fn start(h: &mut Harness, start: Start) {
    h.core = Some(run(start));
    h.refresh_core();
}

fn switch_off(h: &mut Harness) {
    start(h, Start::WakeAfter(SwitchOff::TenSeconds));
}

fn times(h: &Harness, name: &str) -> Vec<u64> {
    h.sent
        .iter()
        .filter(|s| s.body == name)
        .map(|s| s.at_ms)
        .collect()
}

#[test]
fn scenario_disabled_pilot_is_not_read_and_local_button_can_wake() {
    let mut h = sleeping();
    switch_off(&mut h);
    assert_eq!(h.ctl.state, 0xff);
    assert!(!h.ctl.relay_closed());
    h.ctl.awake_state = 1;
    h.advance(5500);
    let snap = h.link.snapshot();
    assert!(snap.own_disabled && snap.switching_off);
    assert_ne!(snap.vflags.unwrap().value & 0x0100, 0);
    assert_eq!(vehicle_presence(snap, Health::Up, h.now, 5000), None);
    assert!(!h.ctl.wake_locally(h.now, Cause::DelayTimer));
    assert!(h.ctl.press_button(h.now, false).is_empty());
    assert_eq!(h.ctl.state, 0);
    h.advance(250);
    assert_eq!(h.ctl.state, 1);
    assert!(!h.link.snapshot().switching_off);
}

#[test]
fn scenario_wake_sets_current_again_after_each_switch_off() {
    for (duration, ms) in [
        (SwitchOff::TenSeconds, 10_000),
        (SwitchOff::ThirtySeconds, 30_000),
    ] {
        let mut h = sleeping();
        let now = h.now;
        start(&mut h, Start::WakeAfter(duration));
        h.advance(ms - 1);
        assert!(times(&h, "FE").is_empty());
        h.advance(1);
        assert_eq!(times(&h, "FE"), [now + ms]);
        assert!(h.bodies().windows(2).any(|pair| pair == ["SC 16 V", "FE"]));
        h.advance(35_000);
        assert_eq!(times(&h, "FD"), [now]);
        assert_eq!(h.ctl.state, 3);
    }
}

#[test]
fn scenario_no_vehicle_or_relay_still_closed() {
    for no_vehicle in [false, true] {
        let mut h = sleeping();
        if no_vehicle {
            h.ctl.awake_state = 1;
        } else {
            // The controller accepted sleep, but the relay is still carrying current.
            h.ctl.state = 3;
            h.ctl.sleep_relay_ms = 3000;
            let _lost = h.ctl.sleep_by_itself(h.now, Cause::Nova);
            assert!(h.ctl.relay_closed());
        }
        switch_off(&mut h);
        h.advance(2000);
        assert!(times(&h, "FD").is_empty());
        assert_eq!(times(&h, "FE").len(), 1);
    }
}

#[test]
fn scenario_stalled_turn_or_late_reply_requires_another_read() {
    for late_reply in [false, true] {
        let mut h = sleeping();
        h.ctl.at_events = false;
        h.set_target_only(run(Start::WakeAfter(SwitchOff::TenSeconds)));
        let reply = h.send_one().unwrap().concat();
        assert_eq!(h.sent.last().unwrap().body, "GS");
        if !late_reply {
            h.receive(&reply);
        }
        assert!(h.ctl.wake_locally(h.now, Cause::Button));
        h.now += 400;
        h.ctl.tick(h.now);
        assert!(h.ctl.relay_closed());
        if late_reply {
            h.receive(&reply);
        }
        let from = h.sent.len();
        switch_off(&mut h);
        h.advance(1000);
        assert!(h.bodies_from(from).contains(&"GS"));
        assert!(times(&h, "FD").is_empty());
    }
}

#[test]
fn scenario_another_state_even_in_the_same_millisecond_requires_another_read() {
    let mut h = sleeping();
    h.set_target_only(run(Start::WakeAfter(SwitchOff::TenSeconds)));
    assert!(h.step());
    let from = h.sent.len();
    h.inject(&line("AT fe 03 16 0100"));
    assert!(h.bodies_from(from).starts_with(&["GS", "FD"]));
}

#[test]
fn scenario_refused_or_unanswered_and_still_asleep() {
    for failure in [Override::Nk(""), Override::Mute] {
        let mut h = sleeping();
        h.ctl.override_next("FD", failure);
        switch_off(&mut h);
        h.advance(4000);
        assert_eq!(times(&h, "FD").len(), 1);
        assert_eq!(times(&h, "FE").len(), 1);
    }
}

#[test]
fn scenario_reply_lost() {
    let mut h = sleeping();
    h.ctl.at_events = false;
    h.ctl.override_next("FD", Override::ReplyLost);
    let now = h.now;
    switch_off(&mut h);
    h.advance(12_000);
    assert_eq!(times(&h, "FD"), [now]);
    assert_eq!(times(&h, "FE"), [now + 10_000]);
}

#[test]
fn scenario_reply_lost_then_a_late_report() {
    let mut h = sleeping();
    h.ctl.at_events = false;
    h.ctl.override_next("FD", Override::ReplyLost);
    switch_off(&mut h);
    h.inject(&line("AT fe 03 16 0100"));
    h.core = Some(TargetKind::Pause);
    h.refresh_core();
    h.inject(&line("AT ff 03 16 0100"));
    h.advance(3000);
    assert_eq!(h.ctl.state, 0xfe);
    assert!(times(&h, "FE").is_empty());
}

#[test]
fn scenario_run_by_a_restarting_controller() {
    let mut h = sleeping();
    h.before_frame = Some(("FD", FrameHook::PowerOn));
    switch_off(&mut h);
    assert_eq!(h.ctl.buffered(), ["FD"]);
    h.core = Some(TargetKind::Pause);
    h.refresh_core();
    let boot = h.ctl.finish_boot(h.now, false);
    assert_eq!(h.ctl.state, 0xff);
    h.inject(&boot);
    h.advance(5000);
    assert_eq!(h.ctl.state, 0xfe);
    assert!(times(&h, "FE").is_empty());
}

#[test]
fn scenario_console_during_a_switch_off() {
    let mut h = sleeping();
    switch_off(&mut h);
    h.advance(2000);
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 32_000,
        permitted_ma: 16_000,
        installer_max_ma: 32_000,
        ..ConsoleLimits::default()
    });
    h.console("$FD").unwrap();
    assert_eq!(h.console_bodies(), ["FD"]);
    assert!(!h.link.snapshot().own_disabled);
    h.advance(20_000);
    h.set_target(TargetKind::Pause);
    assert_eq!(h.ctl.state, 0xff);
    assert!(times(&h, "FE").is_empty());
    assert!(times(&h, "FS").is_empty());
}

#[test]
fn scenario_console_sleep_does_not_shorten_a_try() {
    let mut h = sleeping();
    switch_off(&mut h);
    let off = times(&h, "FD")[0];
    h.advance(2000);
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 32_000,
        permitted_ma: 16_000,
        installer_max_ma: 32_000,
        ..ConsoleLimits::default()
    });
    h.console("$FS").unwrap();
    assert_eq!(h.ctl.state, 0xfe);
    h.advance(12_000);
    let starts = times(&h, "FE");
    assert_eq!((starts.len(), times(&h, "FD").len()), (1, 1));
    assert!(starts[0] >= off + 10_000, "{starts:?}");
}

#[test]
fn scenario_old_reading_after_the_start() {
    let mut h = sleeping();
    switch_off(&mut h);
    h.advance(1000);
    h.link.request_status_now(h.now);
    h.pump();
    h.advance(9000);
    assert_eq!(h.ctl.state, 0);
    assert!(h.link.snapshot().own_disabled);
    start(&mut h, Start::Unlock);
    h.advance(1000);
    assert_eq!(h.ctl.state, 3);
    assert!(times(&h, "FS").is_empty());
}

#[test]
fn scenario_a_pause_or_held_run_cancels_the_switch_off() {
    for target in [TargetKind::Pause, run(Start::Unlock), run(Start::Hold)] {
        let mut h = sleeping();
        switch_off(&mut h);
        h.advance(2000);
        h.core = Some(target);
        h.refresh_core();
        assert_eq!(h.ctl.state, 0xfe);
        h.advance(35_000);
        assert!(times(&h, "FE").is_empty());
    }
}

#[test]
fn scenario_refused_enable_leaves_a_disabled_controller_asleep() {
    let mut h = sleeping();
    h.ctl.override_next("FE", Override::Nk(""));
    switch_off(&mut h);
    h.advance(20_000);
    assert_eq!(times(&h, "FE").len(), 1);
    assert_eq!(h.ctl.state, 0xfe);
}

#[test]
fn scenario_stall_between_pick_and_uart_write() {
    let mut h = sleeping();
    h.set_target_only(run(Start::WakeAfter(SwitchOff::TenSeconds)));
    assert!(h.step());
    let fd = h.link.poll_transmit(h.now).unwrap();
    assert!(fd.as_bytes().starts_with(b"$FD "));
    assert!(!h.link.confirm_switch_off(h.now + 51));
    h.now += 51;
    assert!(!h.link.snapshot().switching_off);
    let from = h.sent.len();
    switch_off(&mut h);
    h.advance(1500);
    // Another reading, spaced from the first one, then the switch-off right after it.
    let bodies = h.bodies_from(from);
    assert!(
        bodies.windows(2).any(|pair| pair == ["GS", "FD"]),
        "{bodies:?}"
    );
    assert_eq!(times(&h, "FD").len(), 1);
}

/// D4: two readings at most, then the wake goes on without its switch-off.
#[test]
fn every_reading_too_late_gives_a_start_without_switch_off() {
    let mut h = sleeping();
    h.delay_next_reply_ms = Some(150);
    start(&mut h, Start::WakeAfter(SwitchOff::TenSeconds));
    for _ in 0..500 {
        h.delay_next_reply_ms = Some(150);
        h.advance(10);
    }
    assert!(times(&h, "FD").is_empty());
    assert_eq!(times(&h, "FE").len(), 1);
    assert_eq!(h.ctl.state, 3);
}

/// A `$FD` without effect, then a pause that is already in force: nothing is sent, and the vehicle
/// must not stay unknown for the whole pause.
#[test]
fn a_switch_off_without_effect_gives_the_presence_back_under_a_pause() {
    let mut h = sleeping();
    h.core = Some(TargetKind::Pause);
    h.refresh_core();
    h.advance(1500);
    h.ctl.override_next("FD", Override::Mute);
    switch_off(&mut h);
    assert_eq!(times(&h, "FD").len(), 1);
    h.core = Some(TargetKind::Pause);
    h.refresh_core();
    h.advance(10_000);
    let snap = h.link.snapshot();
    assert!(!snap.switching_off);
    assert_eq!(
        vehicle_presence(snap, Health::Up, h.now, 10_000),
        Some(true)
    );
    assert_eq!(h.ctl.state, 0xfe);
    assert!(times(&h, "FE").is_empty());
}

#[test]
fn a_start_lost_in_state_0xff_is_sent_again() {
    let mut h = sleeping();
    switch_off(&mut h);
    let from = h.sent.len();
    h.ctl.override_next("FE", Override::Mute);
    h.advance(20_000);
    assert_eq!(times(&h, "FE").len(), 2);
    assert_eq!(times(&h, "FD").len(), 1);
    assert!(!h.bodies_from(from).contains(&"FS"));
    assert_eq!(h.ctl.state, 3);
}

/// Without a target in force nothing ends the switch-off: the relay is open, and the watchdog
/// restarts a Nova whose charger stays silent.
#[test]
fn no_run_command_without_a_target_during_a_switch_off() {
    let mut h = sleeping();
    switch_off(&mut h);
    h.core = None;
    h.advance(60_000);
    assert!(times(&h, "FS").is_empty() && times(&h, "FE").is_empty());
    assert_eq!(h.ctl.state, 0xff);
    start(&mut h, Start::WakeAfter(SwitchOff::TenSeconds));
    h.advance(1000);
    assert_eq!(times(&h, "FE").len(), 1);
    assert_eq!(times(&h, "FD").len(), 1);
}

/// The runtime drops a console frame that missed its deadline: an unsent `$FD` changes no owner.
#[test]
fn a_console_switch_off_not_written_leaves_the_state_to_nova() {
    let mut h = sleeping();
    switch_off(&mut h);
    h.advance(2000);
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 32_000,
        permitted_ma: 16_000,
        installer_max_ma: 32_000,
        ..ConsoleLimits::default()
    });
    h.console_only(ConsoleCommand::parse(b"$FD").unwrap())
        .unwrap();
    // The guards read the state first.
    let mut written = false;
    for _ in 0..8 {
        let Some(frame) = h.link.poll_transmit(h.now) else {
            break;
        };
        if h.link.console_sending().is_some() {
            assert!(!h.link.snapshot().own_disabled);
            h.link.console_not_sent(h.now);
            written = true;
            break;
        }
        for bytes in h.ctl.on_frame_chunks(h.now, frame.as_bytes()) {
            h.link.handle_bytes(h.now, &bytes);
        }
    }
    assert!(written, "the console command was never picked");
    let snap = h.link.snapshot();
    assert!(snap.own_disabled && snap.switching_off);
    h.set_target(TargetKind::Pause);
    h.advance(1000);
    assert_eq!(h.ctl.state, 0xfe);
}

#[test]
fn scenario_console_enable_cannot_shorten_a_try() {
    let mut h = sleeping();
    switch_off(&mut h);
    h.advance(2000);
    h.set_console_limits(ConsoleLimits {
        ceiling_ma: 32_000,
        permitted_ma: 16_000,
        installer_max_ma: 32_000,
        ..ConsoleLimits::default()
    });
    let outcome = h.console("$FE").unwrap_err();
    assert!(matches!(
        outcome.result,
        rapi::link::ConsoleResult::Refused(rapi::link::ConsoleRefused::TooSoon { .. })
    ));
    assert_eq!(h.ctl.state, 0xff);
}

#[test]
fn scenario_real_pause_after_the_answer_does_not_wait_for_a_reading() {
    let mut h = sleeping();
    switch_off(&mut h);
    h.advance(1000);
    h.link.request_status_now(h.now);
    h.pump();
    h.advance(9000);
    assert_eq!(h.ctl.state, 0);
    assert!(h.link.snapshot().own_disabled);
    let from = h.sent.len();
    h.set_target(TargetKind::Pause);
    assert!(h.bodies_from(from).starts_with(&["FS"]));
    assert_eq!(h.ctl.state, 0xfe);
}

proptest! {
    #[test]
    fn scenario_random_operation_sequences_with_switch_offs(
        steps in prop::collection::vec(step(), 1..60),
        version in versions(),
        long in any::<bool>(),
        late in any::<bool>(),
        lost in any::<bool>(),
    ) {
        let mut ctl = FakeController::charging_v9();
        ctl.version = version;
        ctl.state = 0xfe;
        ctl.ev_flag = true;
        ctl.at_events = true;
        ctl.late_at = late;
        if lost {
            ctl.override_next("FD", Override::ReplyLost);
        }
        let mut h = Harness::new(LinkConfig::default(), ctl);
        let duration = if long { SwitchOff::ThirtySeconds } else { SwitchOff::TenSeconds };
        let wake = run(Start::WakeAfter(duration));
        h.core = Some(wake);
        h.start();
        for action in steps {
            // A new Nova with no startup adoption could legitimately leave a foreign
            // 0xff. The startup rule is exercised by the charger crash properties.
            match action {
                Step::NovaRestart => apply(&mut h, Step::Console("$FD")),
                Step::Core(Some(TargetKind::Run { .. })) => h.core = Some(wake),
                other => apply(&mut h, other),
            }
        }
        h.ctl.mute = false;
        h.ctl.clear_overrides();
        h.core = Some(TargetKind::Pause);
        apply(&mut h, Step::FinishBoot { asleep: false, notified: true });
        h.advance(40_000);
        if h.link.health() == Health::Up && h.ctl.state == 0xff {
            // The most recent frame decides ownership even if it got no reply,
            // or if the controller was already in 0xff.
            prop_assert!(!h.own_disable);
        }
    }

    #[test]
    fn scenario_switch_off_waits_even_when_the_target_changes(
        stall_ms in 0u64..=500,
        long in any::<bool>(),
        lose_reply in any::<bool>(),
        local_wake in any::<bool>(),
        late_at in any::<bool>(),
    ) {
        let mut h = sleeping();
        h.ctl.late_at = late_at;
        if lose_reply {
            h.ctl.override_next("FD", Override::ReplyLost);
        }
        let (duration, ms) = if long {
            (SwitchOff::ThirtySeconds, 30_000)
        } else {
            (SwitchOff::TenSeconds, 10_000)
        };
        h.set_target_only(run(Start::WakeAfter(duration)));
        assert!(h.step());
        if local_wake {
            h.ctl.wake_locally(h.now, Cause::Button);
        }
        h.now += stall_ms;
        h.ctl.tick(h.now);
        start(&mut h, Start::WakeAfter(duration));
        start(&mut h, Start::Wake);
        h.advance(40_000);
        if let Some(sent) = times(&h, "FD").first() {
            prop_assert_eq!(times(&h, "FD").len(), 1);
            prop_assert!(times(&h, "FE").iter().all(|at| *at >= *sent + ms));
        }
        prop_assert_ne!(h.ctl.state, 0xff);
    }
}
