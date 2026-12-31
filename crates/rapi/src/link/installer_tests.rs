//! The installer command against the fake controller (change `m3-cable-current-detection`, tasks 2.3
//! to 2.6). Unit tests and not integration tests: only here can `rapi` make a grant for a test.
//! On top of each scenario, the harness judges every frame (`check_installer_frame`). L1.
#[path = "../../tests/link_support/mod.rs"]
mod link_support;
#[path = "../../tests/random_ops/mod.rs"]
mod random_ops;
#[path = "installer_tools_tests.rs"]
mod tools;

use super::{
    ConsoleLimits, ConsoleResult, EnergyReadError, FeatureOutcome, Health, InstallerNotSent,
    InstallerOutcome, LinkConfig, LinkEvent, Rejected, SafetyCheck, Start, TargetKind,
};
use crate::installer::test_grant;
use crate::{ConsoleCommand, DisplayType, Feature, InstallerCommand, SeqId, ServiceLevel};
use link_support::{
    is_installer_body, line, without_boot_notice, FakeController, FrameHook, Harness, Override,
};
use proptest::prelude::*;
use random_ops::{run_sequence, step, versions, Step};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::string::String;
use std::vec::Vec;
use InstallerCommand::{HeartbeatAck, SetCableDetection};
use InstallerNotSent::*;
use InstallerOutcome::*;

const ON: InstallerCommand = SetCableDetection(true);
const OFF: InstallerCommand = SetCableDetection(false);
const RUN_16: TargetKind = TargetKind::Run {
    current_a: 16,
    start: Start::Unlock,
};
/// The `$GE` flag of the detection.
const DETECTION: u16 = 0x0040;

/// Synced, no vehicle, the target applied, nothing due for a while.
fn idle_with(detection: bool, change: impl FnOnce(&mut FakeController)) -> Harness {
    let mut ctl = FakeController::idle_v9();
    if detection {
        ctl.ge_flags = DETECTION;
    }
    change(&mut ctl);
    let mut h = Harness::started(ctl, Some(RUN_16));
    h.advance(3500);
    assert_eq!(h.link.health(), Health::Up);
    h
}

fn idle(detection: bool) -> Harness {
    idle_with(detection, |_| {})
}

fn submit(h: &mut Harness, command: InstallerCommand) -> Result<(), InstallerOutcome> {
    let grant = test_grant(h.now + 10_000);
    h.installer(command, grant)
}

/// Accepted, and no frame taken yet.
fn accept(h: &mut Harness, command: InstallerCommand) {
    let grant = test_grant(h.now + 10_000);
    assert_eq!(h.installer_only(command, grant), Ok(()));
}

/// Takes the next frame, checks it, and delivers its answer.
fn exchange(h: &mut Harness, body: &str) {
    assert!(h.step(), "{body} expected, no frame");
    assert_eq!(h.sent.last().unwrap().body, body);
}

fn writes(h: &Harness) -> usize {
    let bodies = h.bodies();
    bodies.iter().filter(|b| b.starts_with("FF P")).count()
}

fn outcome(h: &Harness) -> Option<InstallerOutcome> {
    h.installer_outcomes.last().map(|(_, o)| *o)
}

/// The frames from the write on.
fn from_the_write(h: &Harness) -> Vec<&str> {
    let bodies = h.bodies();
    let at = bodies.iter().position(|b| b.starts_with("FF P"));
    bodies[at.expect("a write")..].to_vec()
}

/// The controller reports `state` and `vflags`, and keeps them.
fn show(h: &mut Harness, state: u8, boot_locked: bool, vehicle: bool) {
    h.ctl.state = state;
    h.ctl.boot_locked = boot_locked;
    if vehicle {
        // The fake shows the flag of a plugged vehicle, but never under the boot lock.
        h.ctl.ev_flag = true;
        h.ctl.awake_state = 0x02;
    }
}

fn not_sent(reason: InstallerNotSent) -> Option<InstallerOutcome> {
    Some(NotSent(reason))
}

const RESYNC: [&str; 6] = ["GV", "GY", "SV 229999", "GE", "GC", "GS"];

// ---- 2.3: one path, one write, on a new reading -------------------------------------------

#[test]
fn scenario_accepted() {
    for (command, body) in [(ON, "FF P 1"), (OFF, "FF P 0")] {
        let mut h = idle(command == OFF);
        let from = h.sent.len();
        assert_eq!(submit(&mut h, command), Ok(()));
        let mut expected = vec!["GS", body];
        expected.extend(RESYNC);
        assert_eq!(h.bodies_from(from)[..8], expected[..]);
        assert_eq!(h.installer_outcomes, [(h.now, Applied)]);
        assert_eq!(h.link.snapshot().cable_detection(), Some(command == ON));
        h.advance(30_000);
        assert_eq!(writes(&h), 1, "never again");
        assert_eq!(h.installer_outcomes.len(), 1);
    }
}

#[test]
fn scenario_already_set() {
    for (command, detection) in [(ON, true), (OFF, false)] {
        let mut h = idle(detection);
        let from = h.sent.len();
        assert_eq!(submit(&mut h, command), Ok(()));
        assert_eq!(outcome(&h), Some(AlreadySet));
        assert_eq!(h.bodies_from(from), ["GE"]);
    }
}

/// The `$GE` of a feature request shows the value asked for before the turn of the command.
#[test]
fn a_value_found_set_while_waiting_is_not_written() {
    let mut h = idle(false);
    assert!(h
        .link
        .request_feature(h.now, Feature::ButtonEnable, true)
        .is_ok());
    accept(&mut h, ON);
    h.ctl.ge_flags |= DETECTION;
    h.pump();
    assert_eq!(outcome(&h), Some(AlreadySet));
    assert_eq!(writes(&h), 0);
}

#[test]
fn scenario_grant_expired_while_waiting() {
    let mut h = idle(false);
    h.ctl.mute = true;
    let from = h.sent.len();
    let grant = test_grant(h.now + 500);
    assert_eq!(h.installer(ON, grant), Ok(()));
    assert_eq!(h.bodies_from(from), ["GS"]);
    h.advance(499);
    assert_eq!(outcome(&h), None);
    assert_eq!(h.link.next_deadline_ms(), Some(h.now + 1));
    h.advance(1);
    assert_eq!(outcome(&h), not_sent(GrantExpired));
    h.ctl.mute = false;
    h.advance(30_000);
    assert_eq!(writes(&h), 0);
    // Nor is one that is already over at the submission.
    let grant = test_grant(h.now);
    assert_eq!(h.installer(ON, grant), Err(NotSent(GrantExpired)));
}

/// With `$AB`, by the boot report alone (lock on, then off), and by a lost reboot that the `$GS`
/// shows. The boot report covers "Controller start before the write": 0x00 is also a face of a
/// shorted input, in which `$FF P 0` could go.
#[test]
fn scenario_controller_reboot_while_waiting() {
    for command in [ON, OFF] {
        for case in 0..4 {
            // The boot lock was seen released, unless the build has none.
            let mut h = idle_with(command == OFF, |c| c.boot_lock_enabled = case != 2);
            accept(&mut h, command);
            match case {
                0 => {
                    let boot = h.ctl.reboot(h.now, 0x01);
                    h.receive(&boot);
                }
                1 | 2 => {
                    exchange(&mut h, "GS");
                    let report = h.ctl.begin_boot(h.now);
                    assert!(report.starts_with(b"$AT 00 "));
                    h.receive(&report);
                }
                _ => {
                    let _lost = h.ctl.reboot(h.now, 0x01);
                }
            }
            h.pump();
            let context = format!("{command:?}, case {case}");
            assert_eq!(outcome(&h), not_sent(StateUnknown), "{context}");
            if h.ctl.in_post() {
                let rest = h.ctl.finish_boot(h.now, false);
                h.inject(&rest);
            }
            h.advance(30_000);
            assert_eq!(h.link.health(), Health::Up);
            assert_eq!(writes(&h), 0, "{context}");
        }
    }
}

/// The boot report and `$AB` are lost: the first news of the start is `$AT 0F` with the boot lock,
/// seen released before. Without that start, 0x0F is a state in which `$FF P 0` may go.
#[test]
fn a_boot_lock_shown_again_by_an_event_drops_the_command() {
    // It starts at the current of the target: no `$SC` is due, which would hide the drop.
    let mut h = idle_with(true, |c| c.eeprom_max_a = 16);
    accept(&mut h, OFF);
    exchange(&mut h, "GS");
    let _lost = h.ctl.reboot(h.now, 0x0F);
    let at = h.ctl.at_line();
    assert!(at.starts_with(b"$AT 0f ") && h.ctl.boot_locked);
    h.inject(&at);
    assert_eq!(outcome(&h), not_sent(StateUnknown));
    assert_eq!(writes(&h), 0);
}

#[test]
fn scenario_button_request_in_progress() {
    let mut h = idle(false);
    let from = h.sent.len();
    let id = h
        .link
        .request_feature(h.now, Feature::ButtonEnable, false)
        .unwrap();
    exchange(&mut h, "GE");
    accept(&mut h, ON);
    h.pump();
    assert_eq!(
        h.bodies_from(from)[..6],
        ["GE", "FF B 0", "GE", "GS", "FF P 1", "GV"]
    );
    assert!(h.has_event(LinkEvent::FeatureDone {
        id,
        outcome: FeatureOutcome::Applied
    }));
    assert_eq!(outcome(&h), Some(Applied));
}

#[test]
fn scenario_safety_command_in_between() {
    let mut h = idle(false);
    let from = h.sent.len();
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    let lower = TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    };
    h.core = Some(lower);
    h.set_target_only(lower);
    h.pump();
    assert_eq!(h.bodies_from(from)[..4], ["GS", "SC 10 V", "GS", "FF P 1"]);
    assert_eq!(outcome(&h), Some(Applied));
}

/// As `scenario_safety_command_in_between`, but the vehicle came between the two readings.
#[test]
fn the_reading_before_another_frame_does_not_count() {
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    let lower = TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    };
    h.core = Some(lower);
    h.set_target_only(lower);
    exchange(&mut h, "SC 10 V");
    h.ctl.state = 0x02;
    h.pump();
    assert_eq!(outcome(&h), not_sent(VehicleConnected));
    assert_eq!(writes(&h), 0);
}

/// The runtime takes the next frame late: the controller may have changed since.
#[test]
fn a_stalled_turn_after_the_reading_asks_for_another() {
    let mut h = idle(false);
    let from = h.sent.len();
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    h.now += 51;
    h.pump();
    assert_eq!(h.bodies_from(from)[..3], ["GS", "GS", "FF P 1"]);
}

/// Taken alone by the state (B), then by the flag 0x0100 in A and asleep; the last one is gone again
/// before the write.
#[test]
fn scenario_plugged_in_after_the_reading() {
    for events in [
        &["AT 02 02 16 0100"][..],
        &["AT 01 01 16 0100"],
        &["AT FE 02 16 0100"],
        &["AT 02 02 16 0100", "AT 01 01 16 0000"],
    ] {
        let mut h = idle(false);
        accept(&mut h, ON);
        exchange(&mut h, "GS");
        for at in events {
            h.receive(&line(at));
        }
        h.pump();
        assert_eq!(outcome(&h), not_sent(VehicleConnected), "{events:?}");
        h.advance(10_000);
        assert_eq!(writes(&h), 0, "{events:?}");
    }
}

#[test]
fn an_event_that_changes_nothing_does_not_hold_the_write() {
    let mut h = idle(false);
    let from = h.sent.len();
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    h.receive(&line("AT 01 01 16 0000"));
    h.pump();
    assert_eq!(h.bodies_from(from)[..2], ["GS", "FF P 1"]);
}

/// The state read for the command decides, not the one that Nova had when it was submitted.
#[test]
fn a_vehicle_seen_only_by_the_new_reading_is_refused() {
    for (state, sleeping) in [(0x02, false), (0x03, false), (0x01, true), (0xFE, true)] {
        let mut h = idle(false);
        show(&mut h, state, false, sleeping);
        assert_eq!(submit(&mut h, ON), Ok(()));
        assert_eq!(outcome(&h), not_sent(VehicleConnected), "{state:#04x}");
        assert_eq!(writes(&h), 0);
    }
}

/// And it lets go one that was there before.
#[test]
fn a_vehicle_gone_by_the_new_reading_is_no_obstacle() {
    let mut h = idle_with(false, |c| {
        c.state = 0x02;
        c.awake_state = 0x02;
        c.ev_flag = false;
    });
    show(&mut h, 0x01, false, false);
    assert_eq!(submit(&mut h, ON), Ok(()));
    assert_eq!(outcome(&h), Some(Applied));
}

/// Controller-settings delta, "Only an older reading": the last one shows no vehicle, and the `$GS`
/// is lost, refused, damaged or not readable.
#[test]
fn scenario_only_an_older_reading() {
    for reply in [
        Override::Mute,
        Override::ReplyLost,
        Override::BareNak,
        Override::Nk(""),
        Override::Corrupt,
        Override::Ok("garbage"),
    ] {
        let mut h = idle(false);
        h.ctl.override_next("GS", reply.clone());
        accept(&mut h, ON);
        exchange(&mut h, "GS");
        h.advance(2000);
        assert_eq!(outcome(&h), not_sent(StateUnknown), "{reply:?}");
        h.advance(30_000);
        assert_eq!(writes(&h), 0, "{reply:?}");
    }
}

/// A `$GS` in flight at the submission left before it: its answer is an older reading.
#[test]
fn a_reading_asked_before_the_submission_does_not_count() {
    for failed in [false, true] {
        let mut h = idle(false);
        let from = h.sent.len();
        h.link.request_status_now(h.now);
        let chunks = h.send_one().expect("a GS");
        accept(&mut h, ON);
        if failed {
            h.receive(&line("NK"));
            assert_eq!(outcome(&h), None);
            // The spacing of a failed `$GS` holds for the command too.
            h.advance(999);
            let bodies = h.bodies_from(from);
            assert_eq!(bodies.iter().filter(|b| **b == "GS").count(), 1);
            assert_eq!(writes(&h), 0);
            h.advance(1);
        } else {
            h.receive(&chunks.concat());
            h.pump();
        }
        let bodies = h.bodies_from(from);
        let write = bodies.iter().position(|b| *b == "FF P 1").unwrap();
        let readings = bodies[..write].iter().filter(|b| **b == "GS").count();
        assert_eq!((readings, bodies[write - 1]), (2, "GS"), "{bodies:?}");
        assert_eq!(outcome(&h), Some(Applied));
    }
}

#[test]
fn scenario_boot_lock_shown() {
    let locked = |detection| {
        // Restarted in Off: `$FS` was run, the lock was never released.
        let mut ctl = FakeController::idle_v9();
        ctl.boot_locked = true;
        ctl.ge_flags = if detection { DETECTION } else { 0 };
        let mut h = Harness::started(ctl, Some(TargetKind::Pause));
        h.advance(3500);
        assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, true));
        h
    };
    let mut h = locked(false);
    assert_eq!(submit(&mut h, ON), Ok(()));
    assert_eq!(outcome(&h), not_sent(StateUnknown));
    h.advance(10_000);
    assert_eq!(writes(&h), 0);
    let mut h = locked(true);
    assert_eq!(submit(&mut h, OFF), Ok(()));
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(writes(&h), 1);
}

/// The lock hides the pilot in A too.
#[test]
fn the_boot_lock_in_state_a_is_refused() {
    for command in [ON, OFF] {
        let mut h = idle_with(command == OFF, |c| c.boot_locked = true);
        h.core = Some(TargetKind::Run {
            current_a: 16,
            start: Start::Hold,
        });
        show(&mut h, 0x01, true, false);
        assert_eq!(submit(&mut h, command), Ok(()));
        assert_eq!(outcome(&h), not_sent(StateUnknown), "{command:?}");
        assert_eq!(writes(&h), 0);
    }
}

#[test]
fn scenario_charger_paused_by_nova() {
    let mut h = idle(false);
    h.core = Some(TargetKind::Pause);
    h.advance(3500);
    assert_eq!(h.ctl.state, 0xFE);
    assert_eq!(submit(&mut h, ON), Ok(()));
    assert_eq!(outcome(&h), Some(Applied));
}

#[test]
fn scenario_command_not_carried() {
    let mut h = idle(false);
    let from = h.sent.len();
    assert_eq!(submit(&mut h, HeartbeatAck), Err(NotSent(NotCarried)));
    assert!(h.bodies_from(from).is_empty());
    h.advance(10_000);
    assert!(!h.bodies().iter().any(|b| b.starts_with("SY 165")));
}

/// "Version 8 controller that reads the cable", "without it", and an unreadable version.
#[test]
fn scenario_version_8_controllers() {
    for (version, shown) in [
        ("8.2.3.T2", Some(true)),
        ("8.2.3.EU", Some(false)),
        ("garbage", None),
    ] {
        let mut h = idle_with(false, |c| c.version = version);
        assert_eq!(h.link.snapshot().cable_detection(), shown, "{version}");
        for command in [ON, OFF] {
            assert_eq!(
                submit(&mut h, command),
                Err(NotSent(NotOffered)),
                "{version}"
            );
        }
        assert_eq!(writes(&h), 0);
    }
}

#[test]
fn scenario_cable_detection_on_newer_controllers() {
    for version in ["9.4.3.core.lcd", "10.0.0"] {
        let mut h = idle_with(false, |c| c.version = version);
        assert_eq!(h.link.snapshot().cable_detection(), Some(false));
        assert_eq!(submit(&mut h, ON), Ok(()), "{version}");
        assert_eq!(outcome(&h), Some(Applied), "{version}");
        assert_eq!(h.link.snapshot().cable_detection(), Some(true));
    }
}

#[test]
fn nothing_is_accepted_while_not_synced() {
    let mut h = Harness::new(LinkConfig::default(), FakeController::idle_v9());
    assert_eq!(h.link.snapshot().cable_detection(), None, "not read yet");
    assert_eq!(submit(&mut h, ON), Err(NotSent(LinkNotReady)));
    h.start();
    h.ctl.mute = true;
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Down);
    assert_eq!(submit(&mut h, ON), Err(NotSent(LinkNotReady)));
    assert_eq!(writes(&h), 0);
}

#[test]
fn a_waiting_command_ends_with_the_link() {
    let mut h = idle(false);
    accept(&mut h, ON);
    h.ctl.mute = true;
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Down);
    h.ctl.mute = false;
    h.advance(20_000);
    assert_eq!(h.link.health(), Health::Up);
    assert_eq!(h.installer_outcomes.len(), 1);
    assert_eq!(outcome(&h), not_sent(StateUnknown));
    assert_eq!(writes(&h), 0);
}

#[test]
fn scenario_second_request() {
    let mut h = idle(false);
    accept(&mut h, ON);
    assert_eq!(submit(&mut h, OFF), Err(NotSent(Busy)));
    assert_eq!(outcome(&h), Some(Applied));

    // Until the value is read back too.
    let mut h = idle(false);
    accept(&mut h, ON);
    for body in ["GS", "FF P 1", "GV", "GY"] {
        exchange(&mut h, body);
        let grant = test_grant(h.now + 10_000);
        let second = h
            .link
            .submit_installer(h.now, OFF, grant, h.now + 3000)
            .unwrap_err();
        assert_eq!(second, NotSent(Busy), "after {body}");
    }
    h.pump();
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(writes(&h), 1);
}

/// "Link busy": nothing answers in the window, or the deadline given is over.
#[test]
fn scenario_link_busy() {
    let mut h = idle(false);
    // A `$GG` holds the line for its 2000 ms, the button request for the rest.
    h.ctl.override_next("GG", Override::Mute);
    h.ctl.override_next("GE", Override::Mute);
    h.advance_until(2000, |h| !h.ctl.has_override("GG"));
    let _ = h.link.request_feature(h.now, Feature::ButtonEnable, false);
    let submitted_ms = h.now;
    accept(&mut h, ON);
    h.advance(2999);
    assert_eq!(outcome(&h), None);
    assert_eq!(h.link.next_deadline_ms(), Some(h.now + 1));
    h.advance(1);
    assert_eq!(
        h.installer_outcomes,
        [(submitted_ms + 3000, NotSent(Expired))]
    );
    h.advance(10_000);
    assert_eq!(writes(&h), 0);

    // The request is older than its submission.
    let grant = test_grant(h.now + 10_000);
    let late = h.link.submit_installer(h.now, ON, grant, h.now);
    assert_eq!(late, Err(NotSent(Expired)));
}

/// A later deadline does not widen the window.
#[test]
fn the_window_is_3000_ms_at_most() {
    let mut h = idle(false);
    h.ctl.mute = true;
    // In flight, so that no `$GS` of the command fails first.
    h.advance_until(2000, |h| h.link.in_flight_sent_at_ms() == Some(h.now));
    let grant = test_grant(u64::MAX);
    assert_eq!(h.link.submit_installer(h.now, ON, grant, u64::MAX), Ok(()));
    let end = h.now + 3000;
    let ended = loop {
        h.now += 10;
        h.link.handle_tick(h.now);
        if let Some(outcome) = h.link.take_installer_outcome() {
            break outcome;
        }
        // A frame of the link is taken, never a write.
        if let Some(frame) = h.link.poll_transmit(h.now) {
            assert!(!frame.as_bytes().starts_with(b"$FF"));
            // Its answer never comes, and it must not fail before the window ends.
            h.link.handle_bytes(h.now, b"");
        }
        assert!(h.now < end + 1000, "never given up");
    };
    assert!(h.now <= end, "{ended:?} at {}", h.now);
}

/// "During a firmware update", and during a factory reset: at the submission, and once accepted.
#[test]
fn scenario_during_a_firmware_update() {
    for held in [
        ConsoleLimits {
            update_hold: true,
            ..ConsoleLimits::default()
        },
        ConsoleLimits {
            reset_latch: true,
            ..ConsoleLimits::default()
        },
    ] {
        for read_first in [false, true] {
            let mut h = idle(false);
            accept(&mut h, ON);
            if read_first {
                exchange(&mut h, "GS");
            }
            h.set_console_limits(ConsoleLimits {
                permitted_ma: 32_000,
                ..held
            });
            h.pump();
            assert_eq!(outcome(&h), not_sent(Busy), "{held:?}");
            assert_eq!(submit(&mut h, ON), Err(NotSent(Busy)));
            assert_eq!(writes(&h), 0);
        }
    }
}

// ---- 2.4: the end of the write and its resync ---------------------------------------------

/// The write is applied and its reply lost; it is lost; it is refused; it is not understood; it is
/// answered and not followed. One write each time, then `$GV`, and the value read back decides.
#[test]
fn scenario_reply_lost_and_other_ends_of_the_write() {
    for (reply, expected, detection, answered) in [
        (Override::ReplyLost, Applied, true, false),
        (Override::Corrupt, Applied, true, false),
        (Override::Mute, Unknown, false, false),
        (Override::BareNak, Unknown, false, true),
        (Override::Nk(""), Refused, false, true),
        (Override::Ok(""), Refused, false, true),
    ] {
        let mut h = idle(false);
        h.ctl.override_next("FF", reply.clone());
        assert_eq!(submit(&mut h, ON), Ok(()));
        let sent_ms = h.sent.iter().find(|s| s.body == "FF P 1").unwrap().at_ms;
        if !answered {
            assert_eq!(outcome(&h), None);
            h.advance(2000);
        }
        let after = from_the_write(&h);
        assert_eq!(after[1..7], RESYNC, "{reply:?}");
        let gv = h.sent.iter().rev().find(|s| s.body == "GV").unwrap();
        assert_eq!(gv.at_ms, sent_ms + if answered { 0 } else { 2000 });
        assert_eq!(h.installer_outcomes, [(gv.at_ms, expected)], "{reply:?}");
        assert_eq!(h.link.snapshot().cable_detection(), Some(detection));
        h.advance(30_000);
        assert_eq!(writes(&h), 1, "{reply:?}");
        assert!(!h.has_event(LinkEvent::Down));
        assert!(!h
            .events
            .iter()
            .any(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. })));
        let resyncs = h.events.iter();
        let resyncs = resyncs.filter(|e| e.event == LinkEvent::InstallerResync);
        assert_eq!(resyncs.count(), 1);
    }
}

/// A late answer to a write that timed out is stale.
#[test]
fn a_late_answer_to_the_write_changes_nothing() {
    let mut h = idle(false);
    h.ctl.override_next("FF", Override::Mute);
    h.ctl.override_next("GV", Override::Mute);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    exchange(&mut h, "FF P 1");
    let seq = h.sent.last().unwrap().seq;
    h.advance(2000);
    h.inject(&line(&format!("NK :{seq:02X}")));
    h.advance(2000);
    assert_eq!(outcome(&h), Some(Unknown));
}

#[test]
fn a_link_lost_after_the_write_is_unknown() {
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    h.ctl.override_next("FF", Override::ReplyLost);
    exchange(&mut h, "FF P 1");
    h.ctl.mute = true;
    h.advance(10_000);
    assert_eq!(h.link.health(), Health::Down);
    assert_eq!(outcome(&h), Some(Unknown));
    h.ctl.mute = false;
    h.advance(10_000);
    assert_eq!(h.installer_outcomes.len(), 1);
    // The next sync tells what was written.
    assert_eq!(h.link.snapshot().cable_detection(), Some(true));
    assert_eq!(writes(&h), 1);
}

/// "Vehicle plugged in between": the polls that were due wait for the resync.
#[test]
fn no_poll_goes_between_the_write_and_the_resync() {
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    h.ctl.override_next("FF", Override::Mute);
    exchange(&mut h, "FF P 1");
    h.link.request_status_now(h.now);
    h.link.request_status_soon(h.now);
    h.advance(3000);
    assert_eq!(from_the_write(&h)[1..7], RESYNC);
}

/// "Controller restart during the write", its `$AB` lost: before the frame is read, so that nothing
/// is written, and after.
#[test]
fn scenario_controller_restart_during_the_write() {
    for (applied, expected) in [(false, Unknown), (true, Applied)] {
        let mut h = idle(false);
        accept(&mut h, ON);
        exchange(&mut h, "GS");
        h.ctl.override_next(
            "FF",
            if applied {
                Override::ReplyLost
            } else {
                Override::Mute
            },
        );
        exchange(&mut h, "FF P 1");
        let _lost = h.ctl.reboot(h.now, 0x01);
        assert!(h.ctl.boot_locked);
        h.advance(3000);
        let rebooted = LinkEvent::ControllerRebooted { lost_notice: true };
        assert!(h.has_event(rebooted));
        let after = from_the_write(&h);
        assert_eq!(after[1..7], RESYNC);
        // The re-send of a lost reboot, then the resync that follows it.
        assert_eq!(
            after[7..14],
            ["SC 6 V", "GV", "GY", "SV 229999", "GE", "GC", "GS"]
        );
        assert_eq!(h.installer_outcomes.len(), 1);
        assert_eq!(outcome(&h), Some(expected));
        h.advance(5000);
        assert!(
            !h.ctl.boot_locked,
            "released again: {:?}",
            from_the_write(&h)
        );
    }
}

/// The same with its `$AB`: the frame in flight is over, the value decides.
#[test]
fn a_notified_restart_during_the_write() {
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    h.ctl.override_next("FF", Override::ReplyLost);
    exchange(&mut h, "FF P 1");
    let boot = h.ctl.reboot(h.now, 0x01);
    h.inject(&boot);
    assert_eq!(outcome(&h), Some(Applied));
    assert!(!h.has_event(LinkEvent::InstallerResync), "a reboot resyncs");
    assert_eq!(writes(&h), 1);
}

/// The boot report of a restart during the write, whose `$AB` is lost and whose lock was never seen
/// released, still counts after the resync started.
#[test]
fn a_boot_report_during_the_write_is_a_reboot() {
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    h.ctl.override_next("FF", Override::Mute);
    exchange(&mut h, "FF P 1");
    let report = h.ctl.begin_boot(h.now);
    h.receive(&report);
    h.ctl.boot_locked = false;
    h.advance(2000);
    let rest = h.ctl.finish_boot(h.now, false);
    h.ctl.boot_locked = false;
    h.inject(&without_boot_notice(&rest));
    h.advance(10_000);
    assert!(h.has_event(LinkEvent::ControllerRebooted { lost_notice: true }));
}

/// "Restart not seen": the build has its boot lock off.
#[test]
fn scenario_restart_that_is_not_seen() {
    let ten = TargetKind::Run {
        current_a: 10,
        start: Start::Unlock,
    };
    let mut h = idle_with(false, |c| {
        c.boot_lock_enabled = false;
        // The voltage would tell once synced.
        c.default_voltage_mv = 230_000;
    });
    h.core = Some(ten);
    h.advance(2000);
    assert_eq!(h.ctl.capacity_a, 10);
    h.before_frame = Some(("FF", FrameHook::SilentReboot));
    assert_eq!(submit(&mut h, ON), Ok(()));
    assert_eq!(from_the_write(&h)[7], "SC 10 V");
    assert_eq!(h.ctl.capacity_a, 10);
    assert!(!h
        .events
        .iter()
        .any(|e| matches!(e.event, LinkEvent::ControllerRebooted { .. })));

    // The same under a pause: the controller is awake, `$FS` goes again.
    h.core = Some(TargetKind::Pause);
    h.advance(2000);
    assert_eq!(h.ctl.state, 0xFE);
    h.before_frame = Some(("FF", FrameHook::SilentReboot));
    let from = h.sent.len();
    assert_eq!(submit(&mut h, OFF), Ok(()));
    assert_eq!(outcome(&h), Some(Applied));
    assert!(h.bodies_from(from).contains(&"FS"));
    assert_eq!(h.ctl.state, 0xFE);
}

/// The current applied before is sent again even when nothing says that it changed.
#[test]
fn the_target_is_applied_again_after_the_resync() {
    let mut h = idle(false);
    assert_eq!(submit(&mut h, ON), Ok(()));
    assert!(from_the_write(&h)[7..].contains(&"SC 16 V"));
}

#[test]
fn the_heartbeat_stays_until_its_answer() {
    let mut h = idle(false);
    assert!(h.link.snapshot().heartbeat_available);
    accept(&mut h, ON);
    for body in ["GS", "FF P 1", "GV"] {
        exchange(&mut h, body);
        assert!(h.link.snapshot().heartbeat_available, "after {body}");
    }
    h.pump();
    assert!(h.link.snapshot().heartbeat_available);
    assert!(!h.has_event(LinkEvent::HeartbeatUnavailable));

    // Not configured any more: it is not, until `$SY` is answered.
    let mut h = idle(false);
    accept(&mut h, ON);
    for body in ["GS", "FF P 1", "GV"] {
        exchange(&mut h, body);
    }
    h.ctl.hb_interval_s = 0;
    exchange(&mut h, "GY");
    assert!(!h.link.snapshot().heartbeat_available);
    exchange(&mut h, "SY 30 6");
    assert!(h.link.snapshot().heartbeat_available);

    // Refused for good.
    let mut h = idle(false);
    accept(&mut h, ON);
    for body in ["GS", "FF P 1", "GV"] {
        exchange(&mut h, body);
    }
    h.ctl.heartbeat_supported = false;
    h.advance(3000);
    assert!(!h.link.snapshot().heartbeat_available);
    assert!(h.has_event(LinkEvent::HeartbeatUnavailable));

    // One that was never verified is not made available by the write.
    let mut h = idle_with(false, |c| c.heartbeat_supported = false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    exchange(&mut h, "FF P 1");
    assert!(!h.link.snapshot().heartbeat_available);
}

#[test]
fn requests_in_progress_end_as_on_a_link_down() {
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    let console = h
        .console_only(crate::ConsoleCommand::parse(b"$G3").unwrap())
        .unwrap();
    assert_eq!(h.link.request_energy_read(h.now), Ok(()));
    exchange(&mut h, "FF P 1");
    assert_eq!(
        h.link.take_energy_read(),
        Some(Err(EnergyReadError::Failed))
    );
    h.pump();
    let ended = h.console_outcome(console).expect("an outcome");
    assert_eq!(ended.result, ConsoleResult::LinkLost);
    assert!(h.console_bodies().is_empty());

    // A feature request that comes while the write is in flight.
    let mut h = idle(false);
    accept(&mut h, ON);
    exchange(&mut h, "GS");
    let chunks = h.send_one().expect("the write");
    let id = h
        .link
        .request_feature(h.now, Feature::ButtonEnable, false)
        .unwrap();
    h.receive(&chunks.concat());
    let refused = h.link.request_feature(h.now, Feature::ButtonEnable, false);
    assert_eq!(refused, Err(Rejected::NotSynced));
    h.pump();
    assert!(h.has_event(LinkEvent::FeatureDone {
        id,
        outcome: FeatureOutcome::Failed
    }));
}

/// An outcome that nobody took does not answer the next command.
#[test]
fn an_outcome_left_is_not_the_next_one() {
    let mut h = idle(false);
    h.link
        .submit_installer(h.now, ON, test_grant(h.now + 10_000), h.now + 3000)
        .unwrap();
    // Without the harness, which takes every outcome.
    h.link.handle_tick(h.now + 3000);
    h.now += 3000;
    accept(&mut h, ON);
    assert_eq!(h.link.take_installer_outcome(), None);
    h.pump();
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(h.link.take_installer_outcome(), None, "once");

    // Nor is it that of a command refused at once.
    accept(&mut h, OFF);
    h.link.handle_tick(h.now + 3000);
    h.now += 3000;
    let grant = test_grant(h.now + 10_000);
    assert_eq!(
        h.installer_only(HeartbeatAck, grant),
        Err(NotSent(NotCarried))
    );
    assert_eq!(h.link.take_installer_outcome(), None);
}

// ---- 2.5: the fault that the setting causes ------------------------------------------------

/// Submits `command` to a controller that shows this in the answer to the `$GS`, and says how it
/// ended.
fn in_state(command: InstallerCommand, state: u8, vflags: u16) -> InstallerOutcome {
    let mut h = idle(command == OFF);
    accept(&mut h, command);
    let _answer = h.send_one().expect("a GS");
    let seq = h.sent.last().unwrap().seq;
    assert_eq!(h.sent.last().unwrap().body, "GS");
    // A lock shown again after it was seen released is a reboot: this controller never had it off.
    h.link.boot.lock_released_seen = false;
    h.receive(&line(&format!(
        "OK {state:02x} 0 01 {vflags:04x} :{seq:02X}"
    )));
    h.pump();
    let written = u32::try_from(writes(&h)).unwrap();
    let ended = outcome(&h).expect("an outcome");
    let expected = u32::from(!matches!(ended, NotSent(_)));
    assert_eq!(written, expected, "{command:?} in {state:#04x}: {ended:?}");
    ended
}

const LOCK: u16 = 0x4000;
const VEHICLE: u16 = 0x0100;

#[test]
fn scenario_cable_input_shorted_at_start_0x0f() {
    for lock in [0, LOCK] {
        assert_eq!(in_state(OFF, 0x0F, lock), Applied);
        assert_eq!(in_state(OFF, 0x0F, lock | VEHICLE), NotSent(StateUnknown));
        assert_eq!(in_state(ON, 0x0F, lock), NotSent(StateUnknown));
        assert_eq!(in_state(ON, 0x0F, lock | VEHICLE), NotSent(StateUnknown));
    }
}

#[test]
fn scenario_cable_input_shorted_at_start_0x00() {
    for lock in [0, LOCK] {
        assert_eq!(in_state(OFF, 0x00, lock), Applied);
        assert_eq!(in_state(OFF, 0x00, lock | VEHICLE), NotSent(StateUnknown));
        assert_eq!(in_state(ON, 0x00, lock), NotSent(StateUnknown));
        assert_eq!(in_state(ON, 0x00, lock | VEHICLE), NotSent(StateUnknown));
    }
}

#[test]
fn scenario_cable_input_shorted_at_start_0xfe_with_the_lock() {
    assert_eq!(in_state(OFF, 0xFE, LOCK), Applied);
    assert_eq!(in_state(OFF, 0xFE, LOCK | VEHICLE), NotSent(StateUnknown));
    assert_eq!(in_state(ON, 0xFE, LOCK), NotSent(StateUnknown));
    assert_eq!(in_state(ON, 0xFE, LOCK | VEHICLE), NotSent(StateUnknown));
}

/// "Cable without a rating" (0x10) and "Another fault", 0xFF, and states that do not exist.
#[test]
fn scenario_every_other_state_is_refused() {
    for state in (0x04..=0xFD).chain([0xFF]).filter(|s| *s != 0x0F) {
        for vflags in [0, LOCK, VEHICLE, LOCK | VEHICLE] {
            for command in [ON, OFF] {
                assert_eq!(
                    in_state(command, state, vflags),
                    NotSent(StateUnknown),
                    "{state:#04x} {vflags:#06x}"
                );
            }
        }
    }
}

/// A shorted input seen through the frames of Nova itself (F7): 0x0F at start, 0xFE after `$FS`.
#[test]
fn scenario_the_same_paused_by_nova() {
    let mut ctl = FakeController::idle_v9();
    ctl.boot_locked = true;
    ctl.ge_flags = DETECTION;
    ctl.state = 0x0F;
    let mut h = Harness::started(ctl, Some(TargetKind::Pause));
    h.advance(3500);
    // The fake leaves a fault only by itself; the real one goes to 0xFE by a `$FS` in the loop.
    h.ctl.state = 0xFE;
    let at = h.ctl.at_line();
    h.inject(&at);
    assert_eq!(submit(&mut h, OFF), Ok(()));
    assert_eq!(outcome(&h), Some(Applied));
    assert_eq!(writes(&h), 1);
    assert_eq!(h.link.snapshot().cable_detection(), Some(false));
}

// ---- 2.6: random operations ----------------------------------------------------------------

/// The cases of `scenario_random_operation_sequences`, of which this is the version with installer
/// commands.
const RANDOM_CASES: u32 = 10_000;

fn try_installer(h: &mut Harness, command: InstallerCommand, grant_ms: u64) {
    let grant = test_grant(h.now + grant_ms);
    // A refusal is one of the outcomes.
    let _ = h.installer(command, grant);
}

/// The factory reset latch and the firmware update hold, from now on.
fn hold(h: &mut Harness, reset_latch: bool, update_hold: bool) {
    h.set_console_limits(ConsoleLimits {
        reset_latch,
        update_hold,
        ..h.console_limits
    });
    h.pump();
}

/// The installer maximum of Nova, which bounds the maximums, and a current that it permits.
fn commission(h: &mut Harness, max_a: u32) {
    h.set_console_limits(ConsoleLimits {
        installer_max_ma: max_a * 1000,
        permitted_ma: h.console_limits.permitted_ma.max(16_000),
        ..h.console_limits
    });
    h.pump();
}

/// Of a unit that is commissioned.
fn try_maximum(h: &mut Harness, command: InstallerCommand) {
    if h.console_limits.installer_max_ma == 0 {
        commission(h, 32);
    }
    try_installer(h, command, 10_000);
}

fn turned_off(check: SafetyCheck) -> InstallerCommand {
    InstallerCommand::SetSafetyCheck(check, false)
}

/// The commands of change `m3-controller-installer-tools`, on the states that decide, with what
/// follows them: a start of the controller, a cut, a change at its menu.
fn tools_step() -> impl Strategy<Value = Step> {
    let command = prop::sample::select(vec![
        (|h| try_maximum(h, InstallerCommand::SetCurrentPersistent(24))) as fn(&mut Harness),
        |h| try_maximum(h, InstallerCommand::SetCurrentPersistent(10)),
        |h| {
            // Read at level 2 only.
            h.ctl.ge_flags |= 0x0001;
            h.ctl.awake_state = 0x01;
            let boot = h.ctl.boot(h.now, false);
            h.inject(&boot);
            h.advance(3_000);
            try_maximum(h, InstallerCommand::SetHardwareMax(40));
        },
        |h| {
            try_installer(
                h,
                InstallerCommand::SetServiceLevel(ServiceLevel::L1),
                10_000,
            )
        },
        |h| {
            try_installer(
                h,
                InstallerCommand::SetServiceLevel(ServiceLevel::L2),
                10_000,
            )
        },
        |h| {
            let (scale, offset_ma) = (100, -5);
            let command = InstallerCommand::SetCalibration { scale, offset_ma };
            try_installer(h, command, 10_000);
        },
        |h| {
            let command = InstallerCommand::SetDisplayType(DisplayType::Monochrome);
            try_installer(h, command, 10_000);
        },
        |h| {
            h.ctl.fault_counts = [1, 0, 2];
            try_installer(h, InstallerCommand::ResetFaultCounters, 10_000);
        },
        |h| try_installer(h, turned_off(SafetyCheck::Ground), 10_000),
        |h| try_installer(h, turned_off(SafetyCheck::StuckRelay), 10_000),
        |h| try_installer(h, turned_off(SafetyCheck::Diode), 10_000),
        |h| try_installer(h, turned_off(SafetyCheck::BootLock), 10_000),
        |h| {
            let command = InstallerCommand::SetSafetyCheck(SafetyCheck::BootLock, true);
            try_installer(h, command, 10_000);
        },
    ]);
    // Alone, for enough of them to go: each one starts the 60 s.
    let restart = prop::sample::select(vec![
        (|h| try_installer(h, InstallerCommand::RestartController, 10_000)) as fn(&mut Harness),
        |h| {
            let grant = test_grant(h.now + 10_000);
            let _ = h.installer_only(InstallerCommand::RestartController, grant);
            h.step();
            h.drain_events();
        },
        |h| {
            h.advance(60_000);
            try_installer(h, InstallerCommand::RestartController, 10_000);
        },
    ]);
    let around = prop::sample::select(vec![
        (|h| commission(h, 32)) as fn(&mut Harness),
        |h| commission(h, 32),
        |h| commission(h, 20),
        // A pause without a vehicle: where the level can go.
        |h| {
            h.core = Some(TargetKind::Pause);
            show(h, 0x01, false, false);
            h.advance(2_000);
        },
        |h| h.ctl.ge_flags ^= 0x0021,
        |h| h.ctl.ge_flags ^= 0x0010,
        |h| h.ctl.calibration = [100, -5],
        |h| h.ctl.fault_counts = [0; 3],
        |h| h.ctl.too_hot = !h.ctl.too_hot,
        |h| h.ctl.extra_vflags ^= 0x0002,
        |h| h.ctl.extra_vflags ^= 0x0080,
        |h| h.ctl.extra_vflags ^= 0x0040,
        |h| h.ctl.extra_vflags ^= 0x1000,
        |h| h.ctl.extra_vflags = 0,
        |h| show(h, 0x08, false, false),
        |h| show(h, 0x02, false, false),
        |h| h.ctl.override_next("SC", Override::ReplyLost),
        |h| h.ctl.override_next("SC", Override::Nk("")),
        |h| h.ctl.override_next("SL", Override::ReplyLost),
        |h| h.ctl.override_next("GA", Override::Mute),
        |h| h.before_frame = Some(("SC", FrameHook::SilentReboot)),
        |h| h.before_frame = Some(("SL", FrameHook::NotifiedReboot)),
        |h| h.before_frame = Some(("SA", FrameHook::ServiceLevel)),
        // The start that a restart waits for.
        |h| {
            let boot = h.ctl.boot(h.now, false);
            h.inject(&boot);
        },
    ]);
    prop_oneof![3 => command, 2 => restart, 4 => around].prop_map(Step::Other)
}

/// The operations of the other random test, with commands, short grants, and the states that decide.
fn installer_step() -> impl Strategy<Value = Step> {
    let other = prop::sample::select(vec![
        (|h| try_installer(h, ON, 10_000)) as fn(&mut Harness),
        |h| try_installer(h, OFF, 10_000),
        |h| try_installer(h, ON, 700),
        // Accepted, then whatever the next operation brings before a frame is taken.
        |h| {
            let grant = test_grant(h.now + 10_000);
            let _ = h.installer_only(ON, grant);
        },
        |h| {
            let grant = test_grant(h.now + 10_000);
            let _ = h.installer_only(OFF, grant);
            h.step();
            h.drain_events();
        },
        // The vehicle leaves; it comes back.
        |h| show(h, 0x01, h.ctl.boot_locked, false),
        |h| show(h, 0x02, h.ctl.boot_locked, true),
        |h| h.ctl.awake_state = 0x01,
        |h| h.ctl.ev_flag = !h.ctl.ev_flag,
        // The three faces of a shorted input.
        |h| show(h, 0x0F, true, false),
        |h| show(h, 0x00, h.ctl.boot_locked, false),
        |h| show(h, 0xFE, true, false),
        // Lost in the write: the controller restarts, or does not answer.
        |h| h.before_frame = Some(("FF", FrameHook::SilentReboot)),
        |h| h.ctl.override_next("FF", Override::ReplyLost),
        |h| {
            let _ = h.link.request_energy_read(h.now);
        },
        |h| hold(h, true, false),
        |h| hold(h, false, true),
        // Twice, for enough commands to go.
        |h| hold(h, false, false),
        |h| hold(h, false, false),
    ]);
    prop_oneof![
        3 => step(),
        1 => other.prop_map(Step::Other),
        2 => tools_step(),
    ]
}

/// Spec "Random operation sequences": every frame was judged by the harness, installer frames by
/// `check_installer_frame`. Here: the link recovers, no command stays in the slot, and enough of
/// them were written for the test to mean something.
#[test]
fn scenario_random_operation_sequences_with_installer_commands() {
    // By the name of the frame, without the value.
    let written = RefCell::new(BTreeMap::<String, usize>::new());
    let refused = Cell::new(0);
    let sequences = Cell::new(0);
    proptest!(ProptestConfig::with_cases(RANDOM_CASES), |(
        steps in prop::collection::vec(installer_step(), 1..60),
        boot_lock in any::<bool>(),
        hb_configured in any::<bool>(),
        version in prop_oneof![2 => Just("9.0.0.core"), 2 => Just("9.4.3.core.lcd"), 1 => versions()],
    )| {
        let mut h = run_sequence(steps, boot_lock, hb_configured, version);
        let health = h.link.health();
        prop_assert!(
            health == Health::Up || (health == Health::Unsupported && h.ctl.refused_reads > 0),
            "{:?}, {} refused reads", health, h.ctl.refused_reads
        );
        prop_assert!(h.link.installer.pending_none(), "a command never ended");
        sequences.set(sequences.get() + 1);
        for body in h.bodies().into_iter().filter(|b| is_installer_body(b)) {
            let kind = match body.strip_prefix("SC ") {
                Some(value) if value.ends_with('M') => "SC n M",
                Some(_) => "SC n",
                None => &body[..body.rfind(' ').unwrap_or(body.len())],
            };
            *written.borrow_mut().entry(kind.into()).or_default() += 1;
        }
        let ends = h.installer_outcomes.drain(..);
        refused.set(refused.get() + ends.filter(|(_, o)| matches!(o, NotSent(_))).count());
    });
    let (written, refused) = (written.into_inner(), refused.get());
    let cases = sequences.get();
    eprintln!("{cases} cases: {written:?}, {refused} given up");
    let kinds = [
        "SC n", "SC n M", "SL", "SA 100", "S0", "FC", "FR", "FF P", "FF G", "FF R", "FF D", "FF L",
    ];
    for kind in kinds {
        let n = written.get(kind).copied().unwrap_or(0);
        assert!(n >= cases / 200, "{n} {kind}: {written:?}");
    }
    assert!(refused >= sequences.get() / 4, "{refused} given up");
}
