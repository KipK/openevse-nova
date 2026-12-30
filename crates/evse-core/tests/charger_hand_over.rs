//! Change `m2-pause-across-restart`, task 1.1: which pause the charger offers for a hand-over
//! to the next Nova start (`Charger::own_pause_to_hand_over`, design D2) and which first
//! reading takes it over. One test per scenario of the `charge-control` delta; those of a load
//! shedding stop are in `charger_shedding.rs`. Change `m3-restart-without-button`: the same without
//! a front button, which only the offer shows (the state says "not owned"). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::{by_nova, config, normal, ChargerHarness, BY_USER};
use evse_core::charger::{
    ChargeStatus, Command, EventKind, LinkStatus, Mode, PauseCause, Warning, MIN_OFF_MS,
};
use link_support::{Cause, FakeController, FrontButton, Override};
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
    h.wakes_from(from).count()
}

/// No wake for 5 minutes, then a user's `Resume` ends the stop.
fn stays_stopped_until_a_resume(h: &mut ChargerHarness) {
    let from = h.sent.len();
    h.advance(300_000);
    assert_eq!(h.status(), BY_USER);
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

/// [`conditions`] when only the button is missing.
const NOT_OWNED: [bool; 5] = [true, true, false, true, true];

/// The link was cut during the pause and resyncs, the last reading still fresh.
fn resyncing() -> ChargerHarness {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.ctl.mute = true;
    h.advance_until(15_000, |h| h.health() == Health::Down);
    assert!(h.start_resync());
    h
}

/// The control loop did not run for longer than a state reading is valid.
fn stale_reading() -> ChargerHarness {
    let mut h = paused_by_a_gate(vehicle_in_b());
    h.jump(16_000);
    h.ch.set_wall_clock(h.now, 0);
    assert_eq!(h.status(), ChargeStatus::Unknown);
    h
}

fn unexplained_stop_then_gate() -> ChargerHarness {
    let mut h = settled(vehicle_in_b());
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
    assert_eq!(h.status(), BY_USER);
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

fn with_button(button: FrontButton) -> FakeController {
    let mut ctl = vehicle_in_b();
    ctl.button = button;
    ctl
}

/// The controller keeps its button.
fn button_not_owned() -> ChargerHarness {
    paused_by_a_gate(with_button(FrontButton::Kept))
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
        ("unexplained stop", unexplained_stop_then_gate, 1),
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

    // No button at all: not owned, and no press to fear.
    let h = paused_by_a_gate(with_button(FrontButton::Absent));
    assert_eq!(conditions(&h), NOT_OWNED);
    assert!(offered(&h));
}

// ---- the offer -------------------------------------------------------------------------------

#[test]
fn scenario_user_pause_held_before_the_gate_closed() {
    let mut h = settled(vehicle_in_b());
    let from = h.sent.len();
    let at = h.ctl.sleep_by_itself(h.now, Cause::DelayTimer);
    h.inject(&at);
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
    assert_ne!(h.status(), BY_USER);
}

/// An unexplained stop, a user's resume refused by the controller (`$NK`), then the hold of an
/// upload, whose `$FS` reaches the sleeping controller.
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
fn scenario_no_note_after_a_refused_resume() {
    // The restart before the next reading.
    let mut h = hold_after_a_refused_resume();
    assert!(!h.crash_nova());
    stays_stopped_until_a_resume(&mut h);
    // No restart: the resume is final (D2), so the next reading shows the pause of the hold.
    let mut h = hold_after_a_refused_resume();
    let accepted_ms = h.now;
    h.advance_until(6_000, |h| {
        let read_ms = h.ch.link().snapshot().status_sent_at_ms;
        let read = read_ms.is_some_and(|at| at > accepted_ms);
        assert_eq!(offered(h), read, "at {}", h.now);
        read
    });
    assert!(offered(&h));
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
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
    assert_eq!(h.status(), BY_USER);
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

// ---- a controller without a front button (change `m3-restart-without-button`) ------------------

fn takeovers(h: &ChargerHarness) -> usize {
    h.count(0, "FF B 0")
}

fn warned(h: &ChargerHarness) -> bool {
    h.has_event(EventKind::Warning(Warning::ButtonNotOwned))
}

/// The line is cut until the link is down, then until it is up again.
fn flap(h: &mut ChargerHarness) {
    h.ctl.mute = true;
    h.advance_until(20_000, |h| h.health() == Health::Down);
    assert!(!offered(h));
    h.ctl.mute = false;
    h.advance_until(30_000, |h| h.health() == Health::Up);
}

/// The answers to a whole request, three `$FF`, are lost.
fn lose_the_answers(ctl: &mut FakeController, how: &Override) {
    for _ in 0..3 {
        ctl.override_next("FF", how.clone());
    }
}

#[test]
fn scenario_wifi_build_of_9_x() {
    for version in ["9.0.0.legacy", "D9.0.0.legacy", "8.2.3"] {
        let mut ctl = with_button(FrontButton::Absent);
        ctl.version = version;
        let h = paused_by_a_gate(ctl);
        assert!(offered(&h), "{version}");
        assert!(!h.ch.state(h.now).button_owned, "{version}");
        assert!(!warned(&h), "{version}");
        assert_eq!(takeovers(&h), 2, "{version}");
    }
}

/// No answer, one without its sequence id and a damaged one say nothing about the button.
#[test]
fn scenario_reply_lost() {
    for button in [FrontButton::Absent, FrontButton::Kept] {
        for how in [Override::Mute, Override::BareNak, Override::Corrupt] {
            let mut ctl = with_button(button);
            lose_the_answers(&mut ctl, &how);
            let mut h = paused_by_a_gate(ctl);
            assert_eq!(conditions(&h), NOT_OWNED, "{button:?} {how:?}");
            assert!(!offered(&h), "{button:?} {how:?}");
            assert!(warned(&h), "{button:?} {how:?}");
            assert_eq!(takeovers(&h), 3, "{button:?} {how:?}");
            assert!(!h.crash_nova());
            assert_eq!(h.status(), BY_USER);
        }
    }
}

/// Nor does a refused `$GE` of the request, the second after the one of the sync.
#[test]
fn a_refused_reading_does_not_make_the_button_absent() {
    let mut ctl = with_button(FrontButton::Absent);
    ctl.override_next("GE", Override::Ok("32 0000"));
    ctl.override_next("GE", Override::Nk(""));
    let h = paused_by_a_gate(ctl);
    assert_eq!(takeovers(&h), 0);
    assert_eq!(conditions(&h), NOT_OWNED);
    assert!(!offered(&h));
}

#[test]
fn scenario_button_that_stays_with_the_controller() {
    let h = button_not_owned();
    assert!(!offered(&h));
    assert!(warned(&h));
    assert_eq!(takeovers(&h), 3);
}

/// One false refusal, of a damaged `$FF B 0` that passed the XOR, does not hide a button that acts
/// on the controller: two presses while Nova is down, a wake and a stop, stay a stop.
#[test]
fn scenario_one_false_refusal() {
    let mut ctl = with_button(FrontButton::Kept);
    ctl.override_next("FF", Override::Nk(""));
    let mut h = paused_by_a_gate(ctl);
    assert_eq!(conditions(&h), NOT_OWNED);
    assert!(!offered(&h));
    assert!(warned(&h));
    for _ in 0..2 {
        let _ = h.ctl.press_button(h.now, false);
    }
    assert_eq!(h.ctl.state, 0xFE);
    assert!(!h.crash_nova());
    h.set_installer_max(32_000);
    stays_stopped_until_a_resume(&mut h);
}

#[test]
fn scenario_old_or_unknown_version() {
    for version in ["5.1.2", "7.1.3", "D8.5.0", "X9.0.0", "banana"] {
        for button in [FrontButton::Old, FrontButton::Absent] {
            let mut ctl = with_button(button);
            ctl.version = version;
            let mut h = paused_by_a_gate(ctl);
            assert_eq!(conditions(&h), NOT_OWNED, "{version} {button:?}");
            assert!(!offered(&h), "{version} {button:?}");
            assert!(warned(&h), "{version} {button:?}");
            assert_eq!(takeovers(&h), 2, "{version} {button:?}");
            assert!(!h.crash_nova());
            assert_eq!(h.status(), BY_USER);
        }
    }
}

/// The same controller or another one, whose answers are lost: no offer in that sync generation,
/// whatever the one before showed. Only a refusal in the next one brings it back.
#[test]
fn scenario_controller_replaced_or_restarted() {
    for button in FrontButton::ALL {
        let mut ctl = with_button(FrontButton::Absent);
        // Without the boot lock, which alone would refuse the offer.
        ctl.boot_lock_enabled = false;
        let mut h = paused_by_a_gate(ctl);
        assert!(offered(&h));
        lose_the_answers(&mut h.ctl, &Override::Mute);
        h.ctl.button = button;
        if button == FrontButton::Old {
            h.ctl.version = "7.1.3";
        }
        let boot = h.ctl.boot(h.now, false);
        h.inject(&boot);
        let mut only_the_button = 0;
        for _ in 0..200 {
            assert!(!offered(&h), "{button:?} at {}", h.now);
            only_the_button += u32::from(conditions(&h) == NOT_OWNED);
            h.advance(100);
        }
        assert!(only_the_button > 100, "{button:?}: {only_the_button}");
        flap(&mut h);
        h.advance(6_000);
        let harmless = matches!(button, FrontButton::Absent | FrontButton::Obeys);
        assert_eq!(offered(&h), harmless, "{button:?}");
    }
}

#[test]
fn scenario_link_cut_and_back() {
    let mut h = paused_by_a_gate(with_button(FrontButton::Absent));
    flap(&mut h);
    h.advance(6_000);
    assert_eq!(takeovers(&h), 4, "refused again, twice");
    assert!(offered(&h));
    assert!(!warned(&h));
}

#[test]
fn scenario_every_reply_lost_then_a_new_sync() {
    let mut ctl = with_button(FrontButton::Absent);
    lose_the_answers(&mut ctl, &Override::Mute);
    let mut h = paused_by_a_gate(ctl);
    assert_eq!((takeovers(&h), offered(&h)), (3, false));
    flap(&mut h);
    h.advance(6_000);
    assert_eq!((takeovers(&h), offered(&h)), (5, true));
}

/// The first answer of a sync is lost, and an `$AT` confirms the pause meanwhile: no offer until
/// two refusals came, and a restart before it finds an unexplained stop.
#[test]
fn scenario_restart_before_the_button_is_known() {
    let unknown = || {
        let mut h = paused_by_a_gate(with_button(FrontButton::Absent));
        h.ctl.override_next("FF", Override::Mute);
        flap(&mut h);
        h.advance(1_000);
        let at = h.ctl.at_line();
        h.inject(&at);
        assert_eq!(conditions(&h), NOT_OWNED);
        assert!(!offered(&h));
        h
    };
    let mut h = unknown();
    h.advance_until(4_000, offered);
    assert_eq!(
        takeovers(&h),
        5,
        "two refused, then one lost and two refused"
    );

    let mut h = unknown();
    assert!(!h.crash_nova());
    h.set_installer_max(32_000);
    stays_stopped_until_a_resume(&mut h);
}

#[test]
fn scenario_button_present_and_not_owned() {
    let mut h = button_not_owned();
    assert!(!h.crash_nova());
    h.set_installer_max(32_000);
    stays_stopped_until_a_resume(&mut h);
}

/// The user pauses a charge, or a controller that a gate already holds.
#[test]
fn scenario_user_pause_on_a_controller_without_a_button() {
    for gate_first in [false, true] {
        let mut h = settled(with_button(FrontButton::Absent));
        if gate_first {
            close_gate(&mut h);
            assert!(offered(&h));
        }
        h.command(Command::Pause).unwrap();
        assert!(!offered(&h), "gate first: {gate_first}");
        h.advance(40_000);
        assert!(!h.crash_nova());
        h.set_installer_max(32_000);
        stays_stopped_until_a_resume(&mut h);
    }
}

#[test]
fn scenario_update_on_a_controller_without_a_button() {
    let mut h = settled(with_button(FrontButton::Absent));
    h.hold_for_update(1);
    h.advance(6_000);
    assert!(h.crash_nova());
    let (start, from) = (h.nova_start_ms, h.sent.len());
    assert_eq!(h.status(), by_nova(PauseCause::Gate));
    h.advance(120_000);
    assert_eq!(h.count(from, "FE"), 1);
    assert!(h.sent[h.index_of(from, "FE").unwrap()].at_ms >= start + MIN_OFF_MS);
    assert_eq!(h.ctl.state, h.ctl.awake_state);
}

/// Spec `firmware-update`: the same update, the button kept by the controller.
#[test]
fn scenario_button_not_owned_at_the_restart() {
    let mut h = settled(with_button(FrontButton::Kept));
    h.hold_for_update(1);
    h.advance(6_000);
    assert!(!h.crash_nova());
    stays_stopped_until_a_resume(&mut h);
}

/// No button, a user pause, and a new sync in which `$FF B 0` is not refused twice yet, or never is
/// because the answers are lost: a wake by the controller itself still ends no pause.
#[test]
fn a_wake_before_the_button_is_known_absent_again_ends_no_user_pause() {
    for answers_lost in [false, true] {
        let mut h = settled(with_button(FrontButton::Absent));
        h.command(Command::Pause).unwrap();
        h.advance(5_000);
        if answers_lost {
            lose_the_answers(&mut h.ctl, &Override::Mute);
        } else {
            h.ctl.override_next("FF", Override::Mute);
        }
        flap(&mut h);
        h.advance(if answers_lost { 60_000 } else { 100 });
        assert_eq!((h.health(), h.ctl.state), (Health::Up, 0xFE));
        let (from, woken) = (h.sent.len(), h.now);
        let at = h.ctl.wake_by_itself(h.now);
        h.inject(&at);
        // Also the time that a lost `$FF` waits for its answer.
        h.advance(3_000);
        assert_eq!((answers_lost, h.status()), (answers_lost, BY_USER));
        let fs = h.index_of(from, "FS").expect("no $FS");
        assert!(!answers_lost || h.sent[fs].at_ms <= woken + 1_000);
        assert_eq!(h.ctl.state, 0xFE);
    }
}

/// Once kept by the controller, the button shows disabled at a later sync (another controller of the
/// same version): it is Nova's, so a wake ends no pause, whatever was remembered.
#[test]
fn a_wake_with_a_button_found_disabled_later_ends_no_user_pause() {
    let mut h = settled(with_button(FrontButton::Kept));
    assert!(warned(&h));
    h.ctl.ge_flags |= 0x8000;
    flap(&mut h);
    h.advance(1_000);
    assert!(h.ch.state(h.now).button_owned);
    h.command(Command::Pause).unwrap();
    h.advance(6_000);
    let at = h.ctl.wake_by_itself(h.now);
    h.inject(&at);
    h.advance(1_000);
    assert_eq!((h.status(), h.ctl.state), (BY_USER, 0xFE));
}
