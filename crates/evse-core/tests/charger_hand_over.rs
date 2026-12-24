//! Change `m2-pause-across-restart`, task 1.1: which pause the charger offers for a hand-over
//! to the next Nova start (`Charger::own_pause_to_hand_over`, design D2) and which first
//! reading takes it over. One test per scenario of the `charge-control` delta; those of a load
//! shedding stop are in `charger_shedding.rs`. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, config, normal, ChargerHarness, EXTERNAL};
use evse_core::charger::{ChargeStatus, Command, LinkStatus, Mode, PauseCause, MIN_OFF_MS};
use link_support::{Cause, FakeController, Override};
use rapi::link::Health;

const VFLAG_BOOT_LOCK: u16 = 0x4000;

/// A vehicle connected in state B, `$AT` events on.
fn vehicle_in_b() -> FakeController {
    let mut ctl = FakeController::charging_v9();
    ctl.state = 0x02;
    ctl.awake_state = 0x02;
    ctl.elapsed_s = 0;
    ctl.at_events = true;
    ctl
}

/// Settled past Nova's start window.
fn settled(ctl: FakeController) -> ChargerHarness {
    let mut h = ChargerHarness::started(ctl, 32_000);
    h.advance(60_000);
    h
}

/// A gate (the installer maximum) closes, and a state reading after Nova's `$FS` is in.
fn close_gate(h: &mut ChargerHarness) {
    h.set_installer_max(0);
    h.advance(6_000);
    assert_eq!(h.ctl.state, 0xFE);
}

fn paused_by_a_gate(ctl: FakeController) -> ChargerHarness {
    let mut h = settled(ctl);
    close_gate(&mut h);
    h
}

fn offered(h: &ChargerHarness) -> bool {
    h.ch.own_pause_to_hand_over()
}

fn wakes(h: &ChargerHarness, from: usize) -> usize {
    h.count(from, "FE") + h.count(from, "SB")
}

/// No wake for 5 minutes, then a user's `Resume` ends the stop.
fn stays_stopped_until_a_resume(h: &mut ChargerHarness) {
    let from = h.sent.len();
    h.advance(300_000);
    assert_eq!(h.status(), EXTERNAL);
    assert_eq!(wakes(h, from), 0, "{:?}", h.bodies_from(from));
    h.command(Command::Resume).unwrap();
    h.advance(5_000);
    assert_eq!(h.count(from, "FE"), 1, "{:?}", h.bodies_from(from));
    assert_eq!(h.ctl.state, h.ctl.awake_state);
}

// ---- the rules of D2 -------------------------------------------------------------------------

/// The conditions of D2, each from the public state: link up, "paused by a gate" (rule 1),
/// button owned (2), pause confirmed (3), boot lock released (4).
fn conditions(h: &ChargerHarness) -> [bool; 5] {
    let state = h.ch.state(h.now);
    let vflags = h.ch.link().snapshot().vflags.expect("a reading");
    [
        state.link == LinkStatus::Up,
        state.status == by_nova(PauseCause::Gate),
        state.button_owned,
        state.pause_confirmed_at_ms.is_some(),
        vflags.value & VFLAG_BOOT_LOCK == 0,
    ]
}

/// The link was cut during the pause and resyncs, the last reading still fresh.
fn resyncing() -> ChargerHarness {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.ctl.mute = true;
    h.advance_until(15_000, |h| h.health() == Health::Down);
    h.ctl.mute = false;
    for _ in 0..1000 {
        if h.health() == Health::Syncing {
            return h;
        }
        if !h.step() {
            h.now += 10;
            h.ch.handle_tick(h.now);
        }
    }
    panic!("no resync");
}

/// The control loop did not run for longer than a state reading is valid.
fn stale_reading() -> ChargerHarness {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.jump(16_000);
    h.ch.set_wall_clock(h.now, 0);
    assert_eq!(h.status(), ChargeStatus::Unknown);
    h
}

fn external_stop_then_gate() -> ChargerHarness {
    let mut h = settled(vehicle_in_b());
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    assert_eq!(h.status(), EXTERNAL);
    close_gate(&mut h);
    h
}

fn gate_then(cmd: Command) -> ChargerHarness {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.command(cmd).unwrap();
    h.advance(6_000);
    h
}

/// A resume accepted during the dwell, its `$FE` not taken yet.
fn pending_resume() -> ChargerHarness {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.advance(MIN_OFF_MS);
    h.set_installer_max(32_000);
    assert!(offered(&h), "the dwell is part of the pause");
    h.ch.command(h.now, Command::Resume).unwrap();
    h
}

/// The controller cannot give its button to Nova.
fn button_not_owned() -> ChargerHarness {
    let mut ctl = vehicle_in_b();
    ctl.btn_menu = false;
    paused_by_a_gate(ctl)
}

/// Taken over with every gate open: no `$FS` goes out during the dwell.
fn taken_over_gates_open() -> ChargerHarness {
    let mut h = settled(vehicle_in_b());
    h.hold_for_update(1);
    h.advance(6_000);
    assert!(h.crash_nova());
    h.advance(6_000);
    h
}

/// A gate closed since before Nova could release the boot lock.
fn boot_locked() -> ChargerHarness {
    let mut ctl = vehicle_in_b();
    ctl.state = 0x00;
    ctl.boot_locked = true;
    let mut h = ChargerHarness::new(config(), normal(32_000), ctl);
    h.start();
    h.advance(5_000);
    close_gate(&mut h);
    h
}

#[test]
fn each_condition_alone_refuses_the_offer() {
    let h = paused_by_a_gate(vehicle_in_b());
    assert_eq!(conditions(&h), [true; 5]);
    assert!(offered(&h));

    type Case = (&'static str, fn() -> ChargerHarness, usize);
    let cases: [Case; 9] = [
        ("link resyncing", resyncing, 0),
        ("stale reading", stale_reading, 1),
        ("external stop", external_stop_then_gate, 1),
        ("user pause", || gate_then(Command::Pause), 1),
        ("mode Off", || gate_then(Command::SetMode(Mode::Off)), 1),
        ("pending resume", pending_resume, 1),
        ("button not owned", button_not_owned, 2),
        ("not confirmed", taken_over_gates_open, 3),
        ("boot lock shown", boot_locked, 4),
    ];
    for (name, build, fails) in cases {
        let h = build();
        let mut expected = [true; 5];
        expected[fails] = false;
        assert_eq!(conditions(&h), expected, "{name}");
        assert!(!offered(&h), "{name}");
    }
}

// ---- the offer -------------------------------------------------------------------------------

#[test]
fn scenario_external_stop_latched_before_the_gate_closed() {
    let mut h = settled(vehicle_in_b());
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    let from = h.sent.len();
    h.set_installer_max(0);
    for _ in 0..600 {
        assert!(!offered(&h), "at {}", h.now);
        h.advance(100);
    }
    assert!(h.count(from, "FS") > 0);
    assert!(h.ch.state(h.now).pause_confirmed_at_ms.is_some());
    // Nor once the gate reopens.
    h.set_installer_max(32_000);
    for _ in 0..600 {
        assert!(!offered(&h), "at {}", h.now);
        h.advance(100);
    }
    assert!(!h.crash_nova());
    stays_stopped_until_a_resume(&mut h);
}

#[test]
fn scenario_pause_before_the_boot_lock_is_released() {
    let mut h = settled(vehicle_in_b());
    h.set_installer_max(0);
    let boot = h.ctl.boot(h.now, false);
    h.inject(&boot);
    h.advance(20_000);
    assert_eq!(h.ctl.state, 0xFE);
    assert!(h.ctl.boot_locked);
    let state = h.ch.state(h.now);
    assert_eq!(state.status, by_nova(PauseCause::Gate));
    assert!(state.pause_confirmed_at_ms.is_some());
    assert!(!offered(&h));
    assert!(!h.crash_nova());
    h.set_installer_max(32_000);
    stays_stopped_until_a_resume(&mut h);
}

/// The controller sleeps for a gate, but Nova has not read it yet when the user pauses: nothing is
/// ever offered (seen at L2, nightly 51276919685).
#[test]
fn user_pause_before_the_sleep_is_read() {
    let mut ctl = vehicle_in_b();
    ctl.at_events = false;
    let mut h = settled(ctl);
    h.set_installer_max(0);
    h.advance_until(5_000, |h| h.ctl.state == 0xFE);
    assert_eq!(h.status(), ChargeStatus::Connected);
    h.command(Command::Pause).unwrap();
    for _ in 0..600 {
        assert!(!offered(&h), "at {}", h.now);
        h.advance(100);
    }
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    assert!(!h.crash_nova());
    h.set_installer_max(32_000);
    stays_stopped_until_a_resume(&mut h);
}

#[test]
fn scenario_nova_resumes() {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.advance(MIN_OFF_MS);
    h.set_installer_max(32_000);
    let due = h.ch.state(h.now).resume_at_ms.expect("the dwell runs");
    h.advance(due - 1 - h.now);
    assert!(offered(&h), "until the dwell ends");
    h.now = due;
    // The frames due now, `$FE` among them, taken but not written.
    let mut taken = Vec::new();
    for _ in 0..10 {
        let Some(frame) = h.ch.poll_transmit(h.now) else {
            break;
        };
        assert!(!offered(&h));
        let (body, _) = link_support::parse_frame(frame.as_bytes());
        let answer = h.ctl.on_frame(h.now, frame.as_bytes());
        taken.push(body);
        if taken.last().is_some_and(|b| b == "FE") {
            break;
        }
        h.ch.handle_bytes(h.now, &answer);
    }
    assert_eq!(taken.last().map(String::as_str), Some("FE"), "{taken:?}");
}

#[test]
fn scenario_taken_over_pause_not_yet_confirmed() {
    let mut h = settled(vehicle_in_b());
    h.hold_for_update(1);
    h.advance(6_000);
    assert!(h.crash_nova());
    let from = h.sent.len();
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    // Every gate is open: no `$FS` during the dwell, so nothing confirms the pause.
    while h.count(from, "FE") == 0 {
        assert!(!offered(&h), "at {}", h.now);
        h.advance(100);
    }
    assert_eq!(h.count(from, "FS"), 0);
}

#[test]
fn scenario_second_crash_before_the_taken_over_pause_is_confirmed() {
    let mut h = settled(vehicle_in_b());
    h.hold_for_update(1);
    h.advance(6_000);
    assert!(h.crash_nova());
    h.advance(10_000);
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    assert!(!h.crash_nova());
    stays_stopped_until_a_resume(&mut h);
}

/// A gate closed again in the new run: its own `$FS`, read back, confirms the pause, and a
/// second crash hands it over again.
#[test]
fn taken_over_pause_is_offered_once_this_run_confirmed_it() {
    let mut h = settled(vehicle_in_b());
    h.hold_for_update(1);
    h.advance(6_000);
    assert!(h.crash_nova());
    let from = h.sent.len();
    close_gate(&mut h);
    assert_eq!(h.count(from, "FS"), 1);
    assert!(offered(&h));
    assert!(h.crash_nova());
    assert_ne!(h.status(), EXTERNAL);
}

/// An external stop, a user's resume refused by the controller (`$NK`), then the hold of an
/// upload, whose `$FS` adopts the sleep: the status says "gate" until the next reading latches
/// the external stop again.
fn hold_after_a_refused_resume() -> ChargerHarness {
    let mut h = settled(vehicle_in_b());
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    h.advance(MIN_OFF_MS + 1_000);
    let from = h.sent.len();
    h.ctl.override_next("FE", Override::Nk(""));
    h.command(Command::Resume).unwrap();
    h.hold_for_update(1);
    assert_eq!(h.control_frames_from(from), ["SC 32 V", "FE", "FS"]);
    // Only the confirmation is missing.
    assert_eq!(conditions(&h), [true, true, true, false, true]);
    h
}

#[test]
fn scenario_no_note_for_an_external_stop_after_a_refused_resume() {
    // The restart before the next reading.
    let mut h = hold_after_a_refused_resume();
    assert!(!h.crash_nova());
    stays_stopped_until_a_resume(&mut h);
    // No restart: never offered, up to and past the next reading.
    let mut h = hold_after_a_refused_resume();
    for _ in 0..150 {
        assert!(!offered(&h), "at {}", h.now);
        h.advance(100);
    }
    assert_eq!(h.status(), EXTERNAL);
}

/// An update holds a running charge, then is given up without a switch.
#[test]
fn offer_during_an_update_hold_and_after_its_release() {
    let held = || {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        let mut h = settled(ctl);
        assert_eq!(h.status(), ChargeStatus::Charging);
        assert!(!offered(&h));
        h.hold_for_update(7);
        // `$FS`, `$OK`, `$AT FE`: confirmed.
        assert_eq!(conditions(&h), [true; 5]);
        assert!(offered(&h));
        h
    };
    // The offer lasts through the hold and the dwell after it, and ends with Nova's `$FE`.
    let mut h = held();
    for _ in 0..100 {
        h.advance(1_000);
        assert!(offered(&h), "held, at {}", h.now);
    }
    let from = h.sent.len();
    h.hold_for_update(0);
    let released = h.now;
    while h.count(from, "FE") == 0 {
        assert!(offered(&h), "dwell, at {}", h.now);
        h.advance(100);
    }
    assert!(h.now >= released + 30_000);
    assert!(!offered(&h));
    h.advance(5_000);
    assert_eq!(h.status(), ChargeStatus::Charging);
    assert!(!offered(&h));

    // A crash in the dwell after the release: the next run resumes by itself, once.
    let mut h = held();
    h.advance(40_000);
    h.hold_for_update(0);
    h.advance(10_000);
    assert!(h.crash_nova());
    let (start, from) = (h.nova_start_ms, h.sent.len());
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert!(h.sent[h.index_of(from, "FE").unwrap()].at_ms >= start + MIN_OFF_MS);

    // A user pause during the hold ends the offer, and its release does not bring it back.
    let mut h = held();
    h.command(Command::Pause).unwrap();
    assert!(!offered(&h));
    h.hold_for_update(0);
    for _ in 0..100 {
        assert!(!offered(&h), "user pause, at {}", h.now);
        h.advance(1_000);
    }
}

// ---- the takeover ----------------------------------------------------------------------------

#[test]
fn scenario_controller_rebooted_while_nova_was_down() {
    let mut h = paused_by_a_gate(vehicle_in_b());
    assert!(offered(&h));
    // Everything the controller sends at its boot is lost: Nova is down.
    let _ = h.ctl.boot(h.now, true);
    assert_eq!((h.ctl.state, h.ctl.boot_locked), (0xFE, true));
    assert!(h.crash_nova());
    assert_eq!(h.status(), EXTERNAL);
    h.set_installer_max(32_000);
    stays_stopped_until_a_resume(&mut h);
}

#[test]
fn scenario_user_pause_before_the_first_reading() {
    let mut h = settled(vehicle_in_b());
    h.hold_for_update(1);
    h.advance(6_000);
    h.ctl.mute = true;
    assert!(h.crash_nova());
    assert!(h.ch.link().snapshot().state.is_none(), "no reading yet");
    h.command(Command::Pause).unwrap();
    h.ctl.mute = false;
    let from = h.sent.len();
    h.advance(300_000);
    assert_eq!(h.status(), by_nova(PauseCause::UserPause));
    assert!(!offered(&h));
    assert_eq!(wakes(&h, from), 0, "{:?}", h.bodies_from(from));
    h.command(Command::Resume).unwrap();
    h.advance(5_000);
    assert_eq!(h.count(from, "FE"), 1);
}
