//! Pauses and resumes while the sun is missing (change `m2-solar-divert`, design D6b, task 3.5).
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{controller, option_on, House, Sun};
use charger_support::{by_nova, config, EXTERNAL};
use evse_core::charger::{
    ButtonAction, ChargeStatus, Command, EventKind, Mode, PauseCause, Rejected, MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::State;
use link_support::{Cause, Override};
use rapi::link::Health;

const NIGHT: Sun = Sun::Spare(-300);
const DAY: Sun = Sun::Spare(2_100);
const HOUR_MS: u64 = 3_600_000;
/// Two readings, 60 s of sun and the dwell.
const MORNING_MS: u64 = 110_000;
const BY_SUN: ChargeStatus = by_nova(PauseCause::Gate);
const BY_USER: ChargeStatus = by_nova(PauseCause::UserPause);

/// The sun comes back, and one `$FE` follows.
fn morning_starts(house: &mut House) {
    let from = house.h.sent.len();
    house.sun(DAY);
    let at = house.h.now;
    house.starts_once(from, MORNING_MS);
    assert!(house.first_wake(from).unwrap() >= at + 60_000);
}

/// The sun comes back for ten minutes, and nothing starts.
fn morning_starts_nothing(house: &mut House) {
    house.sun(DAY);
    house.stays_asleep(600_000);
    assert!(house.cap() >= 6_000, "the sun is there");
}

/// A user pause in the evening sun, then the night.
fn paused_at_dusk() -> House {
    let mut house = House::charging(option_on());
    house.command(Command::Pause);
    house.sun(NIGHT);
    house.stays_asleep(HOUR_MS);
    assert_eq!(house.h.status(), BY_USER);
    house
}

/// Mode Solar at night over a controller that something else stopped.
fn stopped_at_night() -> House {
    let mut ctl = controller();
    let _before_nova = ctl.sleep_by_itself(0, Cause::Own);
    let mut house = House::with(config(), option_on(), Mode::Solar, NIGHT, ctl);
    house.start();
    house.stays_asleep(120_000);
    assert_eq!(house.h.status(), EXTERNAL);
    house
}

/// Awake, then asleep again before Nova's next `$FS`.
fn wakes_and_stops_by_itself(house: &mut House) {
    let awake = house.h.ctl.wake_by_itself(house.h.now);
    let asleep = house.h.ctl.sleep_by_itself(house.h.now, Cause::Own);
    house.h.ch.handle_bytes(house.h.now, &awake);
    house.h.inject(&asleep);
    house.run(1_000);
}

fn press(house: &mut House) -> ButtonAction {
    let from = house.h.events.len();
    house.press();
    let mut actions = house.h.events[from..].iter().filter_map(|e| match e.kind {
        EventKind::Button { action, .. } => Some(action),
        _ => None,
    });
    actions.next().expect("no button event")
}

// ---- A solar pause follows Nova's pause and resume rules ----------------------------------------

#[test]
fn scenario_night() {
    let mut house = House::charging(option_on());
    house.sun(NIGHT);
    house.run(301_000);
    assert_eq!(house.h.status(), BY_SUN);
    house.period_ms = 60_000;
    house.stays_asleep(14 * HOUR_MS);
    house.period_ms = 10_000;
    house.run(60_000);
    morning_starts(&mut house);
}

#[test]
fn scenario_restart_in_the_night() {
    for crash in [false, true] {
        let mut house = House::charging(option_on());
        house.sun(NIGHT);
        house.run(600_000);
        assert!(house.h.ch.own_pause_to_hand_over());
        if crash {
            assert!(house.h.crash_nova());
        } else {
            let (settings, now) = (house.h.ch.settings(), house.h.now);
            house.h.restart_nova_handover(settings, now);
        }
        house.stays_asleep(HOUR_MS);
        assert_eq!(house.h.status(), BY_SUN);
        morning_starts(&mut house);
    }
}

#[test]
fn scenario_stop_at_the_charger_in_the_night() {
    let mut house = House::at_night(option_on());
    wakes_and_stops_by_itself(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
    morning_starts_nothing(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
}

#[test]
fn scenario_stop_that_nova_cannot_see() {
    let mut house = House::at_night(option_on());
    let at = house.h.ctl.sleep_by_itself(house.h.now, Cause::Own);
    house.h.inject(&at);
    house.run(1_000);
    assert_eq!(house.h.status(), BY_SUN);
    morning_starts(&mut house);
}

#[test]
fn scenario_resume_in_the_evening_sun_in_the_morning() {
    let mut house = paused_at_dusk();
    house.command(Command::Resume);
    house.stays_asleep(HOUR_MS);
    morning_starts(&mut house);
}

/// The whole house loses power: a user pause is lost, mode Off is not (A33).
#[test]
fn scenario_power_cut() {
    for off in [false, true] {
        let mut house = paused_at_dusk();
        if off {
            house.command(Command::SetMode(Mode::Off));
        }
        let settings = house.h.ch.settings();
        let _lost = house.h.ctl.boot(house.h.now, false);
        house.h.restart_nova(settings);
        let (cut, from) = (house.h.now, house.h.sent.len());
        house.stays_asleep(HOUR_MS);
        // The wait for the sun releases the boot lock once; mode Off keeps it.
        let at = |i: &usize| house.h.sent[*i].at_ms;
        let unlocks: Vec<u64> = house.h.unlocks.iter().map(at).collect();
        assert_eq!(unlocks.len(), usize::from(!off));
        assert!(unlocks.iter().all(|at| *at >= cut + MIN_OFF_MS));
        if off {
            house.sun(DAY);
            house.stays_asleep(600_000);
            assert_eq!(house.h.status(), by_nova(PauseCause::ModeOff));
        } else {
            assert_eq!(house.h.status(), BY_SUN);
            morning_starts(&mut house);
            let starts = (house.h.count(from, "SB"), house.h.count(from, "FE"));
            assert_eq!(starts, (1, 1), "the start is `$FE` alone");
        }
    }
}

// ---- A resume in mode Solar waits for the sun ---------------------------------------------------

#[test]
fn scenario_resume_at_night_in_mode_solar() {
    let mut house = paused_at_dusk();
    house.command(Command::Resume);
    assert_eq!(house.h.status(), BY_SUN);
    house.stays_asleep(HOUR_MS);
    assert_eq!((house.h.status(), house.state()), (BY_SUN, State::Waiting));
}

#[test]
fn scenario_short_press_at_night_in_mode_solar() {
    let mut house = House::charging(option_on());
    assert_eq!(press(&mut house), ButtonAction::Paused);
    house.sun(NIGHT);
    house.stays_asleep(HOUR_MS);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    assert_eq!(house.h.status(), BY_SUN);
    house.stays_asleep(HOUR_MS);
    morning_starts(&mut house);
}

/// An external stop, in the sun for long enough that a resume sends `$FE` at once.
fn stopped_by_day() -> House {
    let mut house = House::charging(option_on());
    house.stop_by_itself();
    house.stays_asleep(300_000);
    assert_eq!(house.h.status(), EXTERNAL);
    assert_eq!(house.cap(), 9_000);
    house
}

#[test]
fn scenario_cloud_before_the_resume_is_sent() {
    let mut house = stopped_by_day();
    let from = house.h.sent.len();
    house.h.ctl.override_next("SC", Override::Mute);
    house.command(Command::SetPermanentLimit { limit_ma: 7_000 });
    house.command(Command::Resume);
    assert_eq!((house.h.count(from, "SC 7 V"), house.wakes(from)), (1, 0));
    house.sun(NIGHT);
    assert_eq!(house.cap(), 0);
    house.run(1_000);
    assert_eq!(house.h.status(), BY_SUN);
    house.stays_asleep(HOUR_MS);
    assert_eq!(house.h.status(), BY_SUN);
    morning_starts(&mut house);
}

#[test]
fn scenario_load_shedding_too() {
    let mut house = paused_at_dusk();
    *house.shedding() = Shedding {
        enabled: true,
        power_limit_w: 9_000,
        rise_filter_s: 0,
        ..Shedding::DISABLED
    };
    house.sun(Sun::Spare(-8_080));
    house.run(60_000);
    assert_eq!((house.cap(), house.h.shedding_cap_ma()), (0, Some(4_000)));
    let mut closed = Gates::NONE;
    closed.insert(Gate::BelowMinimum);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(closed)));
    assert_eq!(press(&mut house), ButtonAction::ResumeRefused(closed));
    assert_eq!(house.h.status(), BY_USER);
    morning_starts_nothing(&mut house);
}

#[test]
fn scenario_another_gate_closes_before_the_sun() {
    let mut house = paused_at_dusk();
    house.command(Command::Resume);
    house.stays_asleep(HOUR_MS);
    house.h.ctl.mute = true;
    house.run(60_000);
    assert_eq!(house.h.health(), Health::Down);
    assert!(house
        .h
        .ch
        .state(house.h.now)
        .closed
        .contains(Gate::HeartbeatUnavailable));
    house.h.ctl.mute = false;
    house.stays_asleep(HOUR_MS);
    morning_starts(&mut house);
}

#[test]
fn scenario_stop_after_the_resume() {
    let mut house = paused_at_dusk();
    house.command(Command::Resume);
    house.stays_asleep(HOUR_MS);
    wakes_and_stops_by_itself(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
    morning_starts_nothing(&mut house);
}

#[test]
fn scenario_another_gate_closes_after_fe() {
    let mut house = stopped_by_day();
    let from = house.h.sent.len();
    house.h.ctl.at_events = false;
    house.h.ctl.override_next("FE", Override::Mute);
    house.command(Command::Resume);
    assert_eq!(house.h.count(from, "FE"), 1);
    house.h.ctl.mute = true;
    house.run(20_000);
    assert_eq!(house.h.health(), Health::Down);
    house.h.ctl.mute = false;
    house.stays_asleep(300_000);
    assert_eq!(house.h.status(), EXTERNAL);
}

#[test]
fn scenario_option_off() {
    let mut house = paused_at_dusk();
    house.settings().enabled = false;
    house.run(1_000);
    let mut closed = Gates::NONE;
    closed.insert(Gate::BelowMinimum);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(closed)));
    assert_eq!(press(&mut house), ButtonAction::ResumeRefused(closed));
    assert_eq!(house.h.status(), BY_USER);
}

#[test]
fn scenario_pause_after_the_resume() {
    let mut house = paused_at_dusk();
    house.command(Command::Resume);
    house.run(60_000);
    house.command(Command::Pause);
    house.stays_asleep(HOUR_MS);
    morning_starts_nothing(&mut house);
    assert_eq!(house.h.status(), BY_USER);
}

#[test]
fn scenario_nova_restarts_while_waiting() {
    let mut house = stopped_at_night();
    house.command(Command::Resume);
    house.run(1_000);
    let settings = house.h.ch.settings();
    house.h.restart_nova(settings);
    house.run(60_000);
    assert_eq!(house.h.status(), EXTERNAL);
    morning_starts_nothing(&mut house);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 5_000);
}

// ---- hand-over of a pause that waits for the sun ------------------------------------------------

#[test]
fn a_resumed_user_pause_is_handed_over() {
    let mut house = paused_at_dusk();
    assert!(!house.h.ch.own_pause_to_hand_over());
    house.command(Command::Resume);
    house.stays_asleep(60_000);
    assert!(house.h.ch.own_pause_to_hand_over());
    assert!(house.h.crash_nova());
    house.stays_asleep(HOUR_MS);
    assert_eq!(house.h.status(), BY_SUN);
    morning_starts(&mut house);
}

/// Only after a `$FS` of Nova's that a reading confirmed.
#[test]
fn a_resumed_external_stop_is_handed_over_with_a_confirmed_pause_only() {
    for confirmed in [true, false] {
        let mut ctl = controller();
        let _before_nova = ctl.sleep_by_itself(0, Cause::Own);
        if !confirmed {
            for _ in 0..100 {
                ctl.override_next("FS", Override::Nk(""));
            }
        }
        let mut house = House::with(config(), option_on(), Mode::Solar, NIGHT, ctl);
        house.start();
        house.run(60_000);
        assert_eq!(house.h.status(), EXTERNAL);
        assert!(!house.h.ch.own_pause_to_hand_over());
        house.command(Command::Resume);
        house.run(10_000);
        assert_eq!(house.h.status(), BY_SUN);
        assert!(house.h.count(0, "FS") > 0);
        let state = house.h.ch.state(house.h.now);
        assert_eq!(state.pause_confirmed_at_ms.is_some(), confirmed);
        assert_eq!(house.h.ch.own_pause_to_hand_over(), confirmed);
    }
}

// ---- Off then Solar, Normal and Solar -----------------------------------------------------------

#[test]
fn scenario_solar_after_off_with_enough_sun() {
    let mut house = stopped_at_night();
    house.command(Command::SetMode(Mode::Off));
    house.sun(Sun::Spare(1_850));
    house.stays_asleep(120_000);
    let from = house.h.sent.len();
    let chosen = house.h.now;
    house.command(Command::SetMode(Mode::Solar));
    house.starts_once(from, MORNING_MS);
    let (sc, fe) = (
        house.h.index_of(from, "SC 8 V"),
        house.h.index_of(from, "FE"),
    );
    assert!(
        sc.is_some() && sc < fe,
        "{:?}",
        house.h.control_frames_from(from)
    );
    assert!(house.h.sent[fe.unwrap()].at_ms >= chosen + 90_000);
}

#[test]
fn scenario_solar_after_off_at_night() {
    let mut house = stopped_at_night();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.command(Command::SetMode(Mode::Solar));
    house.run(1_000);
    assert_eq!(house.h.status(), BY_SUN);
    house.stays_asleep(HOUR_MS);
    morning_starts(&mut house);
}

#[test]
fn scenario_solar_after_off_with_another_gate_closed() {
    let mut house = stopped_at_night();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.h.ctl.mute = true;
    house.run(16_000);
    house.command(Command::SetMode(Mode::Solar));
    house.h.ctl.mute = false;
    house.stays_asleep(HOUR_MS);
    morning_starts_nothing(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 5_000);
}

#[test]
fn scenario_normal_to_solar_keeps_an_external_stop() {
    for sun in [NIGHT, DAY] {
        let mut house = House::new(option_on(), Mode::Normal, sun);
        house.start();
        house.run(60_000);
        house.stop_by_itself();
        for mode in [Mode::Solar, Mode::Normal] {
            house.command(Command::SetMode(mode));
            house.stays_asleep(300_000);
            assert_eq!(house.h.status(), EXTERNAL, "{mode:?}");
        }
    }
}

#[test]
fn scenario_solar_ends_a_user_pause() {
    for sun in [NIGHT, DAY] {
        let mut house = House::new(option_on(), Mode::Normal, sun);
        house.start();
        house.run(60_000);
        house.command(Command::Pause);
        house.stays_asleep(60_000);
        assert_eq!(house.h.status(), BY_USER);
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Solar));
        if sun == DAY {
            house.starts_once(from, MORNING_MS);
        } else {
            house.stays_asleep(300_000);
            assert_eq!(house.h.status(), BY_SUN);
            morning_starts(&mut house);
        }
    }
}

/// Neither mode Solar again nor mode Normal ends a pause.
#[test]
fn scenario_solar_again_or_normal_keeps_a_user_pause() {
    let mut house = House::charging(option_on());
    house.command(Command::Pause);
    for mode in [Mode::Solar, Mode::Normal] {
        house.command(Command::SetMode(mode));
        house.stays_asleep(300_000);
        assert_eq!(house.h.status(), BY_USER, "{mode:?}");
    }
}

// ---- A resume that waits for the sun can be undone in place --------------------------------------

#[test]
fn scenarios_second_and_third_press() {
    let mut house = paused_at_dusk();
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.stays_asleep(60_000);
    assert_eq!(press(&mut house), ButtonAction::Paused);
    assert_eq!(house.h.status(), BY_USER);
    house.stays_asleep(HOUR_MS);
    morning_starts_nothing(&mut house);
    assert_eq!(house.h.status(), BY_USER);

    let mut house = paused_at_dusk();
    for expected in [
        ButtonAction::Resumed,
        ButtonAction::Paused,
        ButtonAction::Resumed,
    ] {
        assert_eq!(press(&mut house), expected);
        house.stays_asleep(60_000);
    }
    assert_eq!(house.h.status(), BY_SUN);
    morning_starts(&mut house);
}

#[test]
fn scenario_external_stop_ended_by_mistake() {
    for by_command in [false, true] {
        let mut house = stopped_at_night();
        assert_eq!(press(&mut house), ButtonAction::Resumed);
        assert_eq!(house.h.status(), BY_SUN);
        house.run(60_000);
        if by_command {
            house.command(Command::Pause);
        } else {
            assert_eq!(press(&mut house), ButtonAction::Paused);
        }
        assert_eq!(house.h.status(), BY_USER);
        morning_starts_nothing(&mut house);
        assert_eq!(house.h.status(), BY_USER);
        let from = house.h.sent.len();
        house.command(Command::Resume);
        house.starts_once(from, 5_000);
    }
}

#[test]
fn scenario_second_press_during_the_dwell() {
    let mut house = paused_at_dusk();
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.stays_asleep(HOUR_MS);
    house.sun(DAY);
    while house.cap() == 0 {
        house.run(500);
    }
    house.run(10_000);
    assert_eq!(press(&mut house), ButtonAction::Paused);
    house.stays_asleep(600_000);
    assert_eq!(house.h.status(), BY_USER);
}

#[test]
fn scenario_press_with_nothing_to_undo() {
    for presses in 1..=2 {
        let mut house = House::at_night(option_on());
        for _ in 0..presses {
            assert_eq!(press(&mut house), ButtonAction::Resumed);
            house.stays_asleep(60_000);
        }
        assert_eq!(house.h.status(), BY_SUN);
        morning_starts(&mut house);
    }
}

/// Once the sun has started the charge, there is nothing left to undo.
#[test]
fn a_press_after_the_start_is_a_pause_then_a_resume() {
    let mut house = paused_at_dusk();
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    morning_starts(&mut house);
    house.sun(NIGHT);
    house.run(400_000);
    assert_eq!(house.h.status(), BY_SUN);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    assert_eq!(house.h.status(), BY_SUN);
}

/// A factory reset is running: a press that would resume is held, and the resume that waits is
/// taken back, so nothing starts by itself during the reset.
#[test]
fn a_factory_reset_during_the_wait_takes_the_resume_back() {
    let mut house = paused_at_dusk();
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.run(60_000);
    let events = house.h.events.len();
    house.h.hold_local_resume(true);
    house.run(1_000);
    assert!(house.h.events[events..].iter().any(|e| matches!(
        e.kind,
        EventKind::Button {
            action: ButtonAction::ResumeCancelled,
            ..
        }
    )));
    assert_eq!(house.h.status(), BY_USER);
    assert_eq!(press(&mut house), ButtonAction::ResumeHeld);
    morning_starts_nothing(&mut house);
    house.h.hold_local_resume(false);
    let from = house.h.sent.len();
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.starts_once(from, 5_000);
}
