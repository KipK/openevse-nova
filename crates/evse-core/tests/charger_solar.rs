//! Solar charging on the whole charger, against the fake controller (change `m2-solar-divert`,
//! tasks 3.3 and 3.4). The harness refuses any `$FE` or `$SB` while the solar cap is under
//! 6000 mA, and any `$SC` above it.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::by_nova;
use charger_support::house::{option_on, House, Sun};
use evse_core::charger::{ChargeStatus, Command, Mode, PauseCause, Rejected};
use evse_core::constraints::{CapSource, CapState, Gate, Gates};
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::{Reason, Settings, State};
use link_support::Override;
use rapi::link::ConsoleResult;

fn no_hold() -> Settings {
    Settings {
        hold_s: 0,
        ..option_on()
    }
}

const NIGHT: Sun = Sun::Spare(-300);

// ---- a start in progress ---------------------------------------------------------------------

#[test]
fn scenario_cloud_longer_than_the_hold() {
    let mut house = House::new(option_on(), Mode::Solar, Sun::Spare(3_700));
    house.start();
    house.until_charging();
    house.run(60_000);
    assert_eq!(house.h.ctl.capacity_a, 16);
    let (from, at) = (house.h.sent.len(), house.h.now);
    house.sun(NIGHT);
    assert_eq!(house.h.ctl.capacity_a, 6);
    house.run(310_000);
    let fs = house.h.index_of(from, "FS").expect("never pauses");
    let after = house.h.sent[fs].at_ms - at;
    assert!((300_000..=302_000).contains(&after), "{after} ms");
}

/// The end of a doubt is a turn of its own, whatever the turns around it.
#[test]
fn a_doubt_ends_to_the_millisecond() {
    for offset_ms in [1, 250, 337, 613, 999] {
        let mut house = House::charging(option_on());
        house.car_max_ma = 0;
        house.run(20_000 + offset_ms);
        house.sun(Sun::Spare(500));
        // The turn that reads it.
        let doubt = house.h.now;
        house.run(123);
        // Moves the turns that come each second.
        house.command(Command::SetPermanentLimit { limit_ma: 20_000 });
        house.run(doubt + 14_999 - house.h.now);
        assert_eq!((house.cap(), house.state()), (6_000, State::Following));
        assert_eq!(house.h.ch.next_deadline_ms(), Some(doubt + 15_000));
        house.run(1);
        assert_eq!(house.state(), State::Holding);
        let until_ms = house.h.ch.solar_status().hold_until_ms;
        assert_eq!(until_ms, Some(doubt + 300_000));
    }
}

#[test]
fn scenario_load_shedding_pause_during_a_hold() {
    let mut house = House::new(option_on(), Mode::Solar, Sun::Spare(2_100));
    *house.shedding() = Shedding {
        enabled: true,
        power_limit_w: 9_000,
        rise_filter_s: 0,
        ..Shedding::DISABLED
    };
    house.start();
    house.until_charging();
    house.run(60_000);
    house.sun(NIGHT);
    house.run(60_000);
    assert_eq!(house.state(), State::Holding);
    let from = house.h.sent.len();
    house.sun(Sun::Spare(-9_000));
    assert_eq!(house.h.ctl.state, 0xFE);
    house.run(20_000);
    house.sun(NIGHT);
    house.run(600_000);
    assert!(house.h.shedding_cap_ma().unwrap() >= 6_000);
    assert_eq!((house.cap(), house.wakes(from)), (0, 0));
}

#[test]
fn scenario_surplus_lost_before_the_start() {
    let mut house = House::at_night(option_on());
    let from = house.h.sent.len();
    house.sun(Sun::Spare(2_100));
    while house.cap() == 0 {
        house.run(1_000);
    }
    house.run(20_000);
    house.sun(Sun::Spare(1_000));
    assert_eq!(house.cap(), 0);
    let back = house.h.now;
    house.sun(Sun::Spare(2_100));
    house.run(80_000);
    assert_eq!(house.wakes(from), 0);
    house.run(40_000);
    assert_eq!(house.h.count(from, "FE"), 1);
    let fe = house.h.index_of(from, "FE").unwrap();
    assert!(house.h.sent[fe].at_ms >= back + 90_000);
}

/// The dwell has passed, a `$SC` has left and gets no answer, so `$FE` waits for it.
fn start_waits_for_its_current() -> (House, usize) {
    let mut house = House::at_night(option_on());
    house.sun(Sun::Spare(2_100));
    while house.cap() == 0 {
        house.run(1_000);
    }
    let from = house.h.sent.len();
    house.run(29_000);
    house.h.ctl.override_next("SC", Override::Mute);
    house.command(Command::SetPermanentLimit { limit_ma: 7_000 });
    house.run(1_800);
    assert_eq!(house.h.count(from, "SC 7 V"), 1);
    assert_eq!(house.h.ch.state(house.h.now).resume_at_ms, None, "due");
    assert_eq!(house.wakes(from), 0);
    (house, from)
}

#[test]
fn scenario_cloud_while_the_current_is_being_set() {
    for lost in [Sun::Spare(0), Sun::Bad] {
        let (mut house, from) = start_waits_for_its_current();
        house.sun(lost);
        assert_eq!(house.cap(), 0);
        assert_eq!(house.wakes(from), 0);
        let back = house.h.now;
        house.sun(Sun::Spare(2_100));
        house.run(85_000);
        assert_eq!(house.wakes(from), 0);
        house.run(40_000);
        let fe = house.h.index_of(from, "FE").expect("no start");
        assert!(house.h.sent[fe].at_ms >= back + 90_000);
    }
    // Without the loss, the start goes on once the current is set.
    let (mut house, from) = start_waits_for_its_current();
    house.run(5_000);
    assert_eq!(house.h.count(from, "FE"), 1);
}

/// "Reading lost while the current is being set" is the second case above.
#[test]
fn scenario_reading_lost_while_the_current_is_being_set() {
    let (mut house, from) = start_waits_for_its_current();
    house.sun(Sun::Bad);
    assert_eq!(
        house.h.ch.state(house.h.now).caps[6].state,
        CapState::Stale { value_ma: 0 }
    );
    house.sun = Sun::Silent;
    house.run(300_000);
    assert_eq!(house.wakes(from), 0);
}

/// Sun until the `$FE` of the start is taken, with `answer` to it; the index in the log is before.
fn until_enable(settings: Settings, answer: Option<Override>) -> (House, usize) {
    let mut house = House::at_night(settings);
    let from = house.h.sent.len();
    house.sun(Sun::Spare(2_100));
    if let Some(answer) = answer {
        house.h.ctl.override_next("FE", answer);
    }
    while house.h.count(from, "FE") == 0 {
        house.run_with(10, |_| {});
        assert!(house.h.now < 600_000, "no start");
    }
    (house, from)
}

#[test]
fn scenario_cloud_right_after_the_start_command() {
    let (mut house, from) = until_enable(no_hold(), None);
    assert_eq!(house.h.ctl.state, 0x00);
    house.sun(NIGHT);
    assert_eq!((house.cap(), house.state()), (6_000, State::Holding));
    assert_eq!(house.h.count(from, "FS"), 0);
    // 0x03 is read within 250 ms.
    house.run(1_000);
    assert_eq!(house.cap(), 0);
    assert_eq!(house.h.count(from, "FS"), 1);
    assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
}

/// Out of a sleep under the boot lock, a state is read between `$SB` and `$FE`: the start goes on.
#[test]
fn a_start_of_two_commands_is_in_progress_until_the_last_outcome() {
    let mut house = House::charging(no_hold());
    let from = house.h.sent.len();
    house.reboot();
    while house.h.count(from, "FE") == 0 {
        house.run_with(10, |_| {});
        assert!(house.h.now < 600_000, "no start");
    }
    assert_eq!((house.h.count(from, "SB"), house.h.ctl.state), (1, 0x00));
    house.sun(NIGHT);
    assert_eq!((house.cap(), house.state()), (6_000, State::Holding));
    house.run(1_000);
    assert_eq!((house.cap(), house.h.ctl.state), (0, 0xFE));
}

#[test]
fn scenario_delay_timer_at_night() {
    let mut house = House::at_night(option_on());
    let from = house.h.sent.len();
    house
        .h
        .ctl
        .wake_locally(house.h.now, link_support::Cause::Own);
    house.run_with(60_000, |house| assert_eq!(house.cap(), 0));
    assert!(house.h.count(from, "FS") >= 1);
    assert_eq!((house.h.ctl.state, house.wakes(from)), (0xFE, 0));
    assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
}

#[test]
fn scenario_console_wake_at_night() {
    // The console's own guards refuse it during the pause...
    let mut house = House::at_night(option_on());
    let id = house.h.console("$FE").expect("not taken");
    house.run(1_000);
    let outcome = house.h.console_outcome(id).unwrap();
    assert!(matches!(outcome.result, ConsoleResult::Refused(_)));
    // ... so it left in the last sun, during a user pause, and the sun goes before its outcome.
    let mut house = House::charging(option_on());
    house.command(Command::Pause);
    house.run(120_000);
    assert_eq!(house.cap(), 9_000, "proven, not used");
    let id = house.h.console("$FE").expect("not taken");
    assert_eq!(house.h.ctl.state, 0x00);
    let from = house.h.sent.len();
    house.sun(NIGHT);
    let outcome = house.h.console_outcome(id).unwrap();
    assert!(matches!(outcome.result, ConsoleResult::Ok(_)));
    house.run_with(60_000, |house| assert_eq!(house.cap(), 0));
    assert!(house.h.count(from, "FS") >= 1);
    assert_eq!((house.h.ctl.state, house.wakes(from)), (0xFE, 0));
}

#[test]
fn scenario_end_of_a_fault_at_night() {
    let mut house = House::at_night(option_on());
    let at = house.h.ctl.enter_fault(house.h.now, 0x06);
    house.h.inject(&at);
    house.run(5_000);
    assert_eq!(house.h.status(), ChargeStatus::Fault { state: 0x06 });
    let from = house.h.sent.len();
    house.h.ctl.recover_through_zero(house.h.now);
    house.run_with(60_000, |house| assert_eq!(house.cap(), 0));
    assert_eq!((house.h.ctl.state, house.wakes(from)), (0xFE, 0));
    assert_eq!(house.h.count(from, "FS"), 1);
}

/// `$FE` is answered but no pilot is ever read: the controller stays in 0x00.
#[test]
fn scenario_controller_that_stays_in_state_0x00() {
    for settings in [no_hold(), option_on()] {
        let (mut house, from) = until_enable(settings, None);
        let sent = house.h.sent[house.h.index_of(from, "FE").unwrap()].at_ms;
        house.h.ctl.awake_state = 0x00;
        house.run(1_000);
        house.sun(Sun::Spare(0));
        let mut ended = None;
        house.run_with(30_000, |house| {
            if house.cap() == 0 {
                ended.get_or_insert(house.h.now);
            }
        });
        let ended = ended.expect("held for ever") - sent;
        assert_eq!(ended, 15_000);
        assert!(house.h.count(from, "FS") >= 1);
    }
}

/// The first `$FE` gets no reply. Sent again, it does not begin a new start.
#[test]
fn scenario_start_command_sent_again() {
    let (mut house, from) = until_enable(no_hold(), Some(Override::Mute));
    let sent = house.h.sent[house.h.index_of(from, "FE").unwrap()].at_ms;
    // The second one is answered, and no pilot is ever read.
    house.h.ctl.at_events = false;
    house.h.ctl.awake_state = 0x00;
    house.sun(Sun::Spare(0));
    let mut ended = None;
    let mut again = None;
    house.run_with(30_000, |house| {
        if house.h.count(from, "FE") > 1 {
            again.get_or_insert(house.h.now);
        }
        if house.cap() == 0 {
            ended.get_or_insert(house.h.now);
        }
    });
    assert!(again.expect("not sent again") - sent >= 2_000);
    assert_eq!(ended.expect("held for ever") - sent, 15_000);
}

// ---- the mode and the option -----------------------------------------------------------------

#[test]
fn scenario_option_off() {
    let mut house = House::new(Settings::DEFAULT, Mode::Normal, Sun::Spare(3_000));
    house.start();
    house.run(100_000);
    let refused = house.h.command(Command::SetMode(Mode::Solar));
    assert_eq!(refused, Err(Rejected::SolarOff));
    let s = house.h.ch.state(house.h.now);
    assert_eq!((s.settings.mode, s.settings_rev), (Mode::Normal, 0));
    assert_eq!(s.status, ChargeStatus::Charging);
}

/// The two refusals crossed: mode Solar with the option off (INV11).
#[test]
fn scenario_both_at_once() {
    let mut house = House::charging(option_on());
    house.settings().enabled = false;
    house.run(1_000);
    let s = house.h.ch.state(house.h.now);
    assert_eq!((s.permitted_ma, s.binding), (0, CapSource::Solar));
    assert_eq!(house.state(), State::NoData(Reason::OptionOff));
    assert_eq!(s.status, by_nova(PauseCause::Gate));
    // No sun ever counts, so nothing waits for it.
    house.run(300_000);
    let mut closed = Gates::NONE;
    closed.insert(Gate::BelowMinimum);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(closed)));
    assert_eq!(house.cap(), 0);
    house.command(Command::SetMode(Mode::Off));
    let refused = house.h.command(Command::SetMode(Mode::Solar));
    assert_eq!(refused, Err(Rejected::SolarOff));
    house.command(Command::SetMode(Mode::Normal));
    house.run(1_000);
    assert_eq!(house.h.ctl.state, 0x03);
}

#[test]
fn scenario_mode_normal() {
    let permitted = |settings: Settings| {
        let mut house = House::new(settings, Mode::Normal, Sun::Spare(3_000));
        house.start();
        let mut all = Vec::new();
        for sun in [Sun::Spare(-9_000), Sun::Bad, Sun::Spare(500), Sun::Silent] {
            house.sun(sun);
            house.run_with(200_000, |house| {
                let s = house.h.ch.state(house.h.now);
                assert_eq!(house.h.solar_cap_ma(), None);
                assert_eq!(house.state(), State::Off);
                all.push(s.permitted_ma);
            });
        }
        all
    };
    assert_eq!(permitted(option_on()), permitted(Settings::DEFAULT));
}

#[test]
fn scenario_no_sun() {
    let mut house = House::new(option_on(), Mode::Normal, Sun::Spare(-320));
    house.start();
    house.command(Command::SetPermanentLimit { limit_ma: 16_000 });
    house.run(60_000);
    assert_eq!(house.h.ctl.capacity_a, 16);
    house.command(Command::SetMode(Mode::Solar));
    let from = house.h.sent.len();
    let at = house.h.now;
    assert_eq!((house.h.ctl.capacity_a, house.state()), (6, State::Holding));
    house.run(320_000);
    let fs = house.h.index_of(from, "FS").expect("never pauses");
    assert!((300_000..=302_000).contains(&(house.h.sent[fs].at_ms - at)));
}

#[test]
fn scenario_car_plugged_at_night() {
    let mut house = House::at_night(option_on());
    let from = house.h.sent.len();
    // The controller sleeps, so the car finds no pilot; one that wakes for it is paused again.
    house.h.ctl.awake_state = 0x02;
    house
        .h
        .ctl
        .wake_locally(house.h.now, link_support::Cause::Own);
    house.run_with(600_000, |house| {
        assert_eq!(house.cap(), 0);
        assert_ne!(house.h.ctl.state, 0x03);
    });
    assert_eq!((house.wakes(from), house.h.ctl.state), (0, 0xFE));
}

/// The controller is awake without a vehicle: there is no charge to hold.
#[test]
fn scenario_no_vehicle_yet() {
    for sun in [NIGHT, Sun::Spare(1_000), Sun::Bad, Sun::Silent] {
        let mut house = House::new(option_on(), Mode::Normal, sun);
        house.plug(false);
        house.start();
        house.run(120_000);
        assert_eq!(house.h.ctl.state, 0x01);
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Solar));
        house.run_with(30_000, |house| assert_eq!(house.cap(), 0, "{sun:?}"));
        house.plug(true);
        house.run_with(600_000, |house| {
            assert_eq!((house.cap(), house.h.ctl.state), (0, 0xFE), "{sun:?}");
        });
        assert!(house.car.iter().all(|&(_, ma)| ma == 0), "{sun:?}");
        assert_eq!((house.h.count(from, "FS"), house.wakes(from)), (1, 0));
        assert_eq!(house.h.status(), by_nova(PauseCause::Gate));
        // The sun starts it as after any solar pause.
        house.sun(Sun::Spare(2_100));
        house.starts_once(from, 120_000);
    }
}

/// The settings enter mode Solar again: no vehicle, no hold, not even what was left of one. A cloud
/// alone changes nothing to the offer that the sun has made.
#[test]
fn scenario_settings_changed_without_a_vehicle() {
    let mut house = House::new(option_on(), Mode::Solar, Sun::Spare(2_100));
    house.plug(false);
    house.start();
    while house.h.ctl.state != 0x01 || house.cap() == 0 {
        house.run(1_000);
        assert!(house.h.now < 200_000, "no start");
    }
    house.run(60_000);
    house.sun(NIGHT);
    house.run(60_000);
    assert_eq!((house.cap(), house.state()), (6_000, State::Holding));
    let from = house.h.sent.len();
    house.settings().accepted_w = 100;
    house.run(1_000);
    assert_eq!((house.cap(), house.state()), (0, State::Waiting));
    house.run(29_000);
    house.plug(true);
    house.run(300_000);
    assert_eq!((house.h.ctl.state, house.wakes(from)), (0xFE, 0));
    assert!(house.car.iter().all(|&(_, ma)| ma == 0));
}

/// The way of a wake goes through 0x01: the charge that it starts keeps its hold.
#[test]
fn scenario_state_0x01_during_a_wake() {
    let (mut house, from) = until_enable(option_on(), None);
    house.h.ctl.awake_state = 0x01;
    house.sun(NIGHT);
    let cloud = house.h.now;
    house.run(1_000);
    assert_eq!((house.cap(), house.h.ctl.state), (6_000, 0x01));
    house.plug(true);
    house.run(298_000);
    assert_eq!((house.cap(), house.state()), (6_000, State::Holding));
    house.run(cloud + 302_000 - house.h.now);
    assert_eq!((house.cap(), house.h.count(from, "FS")), (0, 1));
}

#[test]
fn scenario_enough_sun() {
    let mut house = House::new(option_on(), Mode::Normal, Sun::Spare(3_880));
    house.start();
    house.command(Command::SetPermanentLimit { limit_ma: 16_000 });
    house.run(60_000);
    house.command(Command::SetMode(Mode::Solar));
    let from = house.h.sent.len();
    house.run_with(600_000, |house| {
        assert_eq!(house.h.ctl.capacity_a, 16);
        assert_eq!(house.state(), State::Following);
    });
    assert_eq!(house.h.count(from, "FS"), 0);
}

#[test]
fn scenario_nova_restarts_during_a_solar_charge() {
    let mut house = House::charging(option_on());
    house.settings().hold_s = 600;
    let from = house.h.sent.len();
    let settings = house.h.ch.settings();
    assert_eq!(settings.mode, Mode::Solar);
    house.h.restart_nova(settings);
    let started = house.h.now;
    house.run(100);
    assert_eq!((house.cap(), house.h.ctl.state), (0, 0xFE));
    while house.wakes(from) == 0 {
        house.run(1_000);
        assert!(house.h.now < started + 200_000);
    }
    let fe = house.h.index_of(from, "FE").unwrap();
    assert!(house.h.sent[fe].at_ms >= started + 90_000);
    let raised = house.h.sent[from..fe]
        .iter()
        .filter(|s| s.body.starts_with("SC"));
    // The solar current is set while it waits, never at the restart.
    assert!(raised.clone().count() > 0);
    assert!(raised
        .clone()
        .all(|s| s.body == "SC 6 V" || s.at_ms >= started + 60_000));
    assert_eq!(house.h.ch.settings().mode, Mode::Solar);
}

#[test]
fn scenario_wake_in_the_morning() {
    let settings = Settings {
        accepted_w: 1_000,
        ..option_on()
    };
    let mut house = House::at_night(settings);
    assert_eq!(house.h.ctl.max_a(), 32);
    let from = house.h.sent.len();
    house.sun(Sun::Spare(1_700));
    house.until_charging();
    house.run(300_000);
    let currents: Vec<_> = house.h.sent[from..]
        .iter()
        .filter(|s| s.body.starts_with("SC"))
        .map(|s| s.body.as_str())
        .collect();
    // For the sun, then right before the start.
    assert_eq!(currents, ["SC 7 V", "SC 7 V"]);
    let (sc, fe) = (
        house.h.index_of(from, "SC 7 V"),
        house.h.index_of(from, "FE"),
    );
    assert!(sc < fe);
    assert_eq!(house.h.count(from, "FE"), 1);
}

/// The controller keeps its 6 A and says so: the start needs a known current that is not above the
/// solar one, not the solar one itself.
#[test]
fn scenario_raise_refused_with_the_current_in_force() {
    let mut house = House::at_night(option_on());
    assert_eq!(house.h.ctl.capacity_a, 6);
    let from = house.h.sent.len();
    for _ in 0..2 {
        house.h.ctl.override_next("SC", Override::Nk("6"));
    }
    house.sun(Sun::Spare(1_700));
    house.until_charging();
    // The raise is asked again right before the wake, and after it.
    let frames = house.h.control_frames_from(from);
    assert_eq!(frames, ["SC 7 V", "SC 7 V", "FE", "SC 7 V"]);
}

#[test]
fn a_reboot_soon_after_the_choice_of_solar_waits_for_a_steady_surplus() {
    let mut house = House::new(option_on(), Mode::Normal, Sun::Spare(3_000));
    house.start();
    house.run(120_000);
    assert_eq!(house.h.ctl.state, 0x03);
    house.command(Command::SetMode(Mode::Solar));
    let chosen = house.h.now;
    house.run(5_000);
    assert!(house.cap() >= 6_000);
    let from = house.h.sent.len();
    let bytes = house.h.ctl.boot(house.h.now, false);
    house.h.inject(&bytes);
    house.run(120_000);
    // The lock is released during the wait: the start is `$FE` alone.
    assert_eq!((house.h.unlocks.len(), house.h.count(from, "SB")), (1, 1));
    let fe = house.h.index_of(from, "FE").expect("no start");
    assert!(house.h.sent[fe].at_ms >= chosen + 60_000);
}

/// A start of mode Normal goes on in mode Solar, but proves no sun: the controller reboots before
/// its outcome is read.
#[test]
fn a_start_of_mode_normal_proves_no_sun() {
    let mut house = House::charging(no_hold());
    house.command(Command::SetMode(Mode::Off));
    house.run(35_000);
    let from = house.h.sent.len();
    house.command(Command::SetMode(Mode::Normal));
    assert_eq!(house.h.count(from, "FE"), 1);
    house.command(Command::SetMode(Mode::Solar));
    let chosen = house.h.now;
    assert_eq!(house.cap(), 9_000);
    let from = house.h.sent.len();
    house.reboot();
    house.starts_once(from, 120_000);
    assert!(house.first_wake(from).unwrap() >= chosen + 60_000);
}

#[test]
fn a_change_of_the_phase_count_enters_again() {
    let mut house = House::charging(option_on());
    house.h.set_installer(32_000, 3);
    // 2,100 W are 3 A on three phases.
    house.run(1_000);
    house.sun(Sun::Spare(2_100));
    assert_eq!((house.cap(), house.state()), (6_000, State::Holding));
}

/// What the API shows during a hold (spec `local-api`, "Holding", "Meter lost during a charge").
#[test]
fn the_state_tells_the_hold_and_its_end() {
    let mut house = House::charging(option_on());
    house.sun(Sun::Spare(-500));
    let at = house.h.now - 1;
    house.run(60_000);
    let s = house.h.ch.state(house.h.now);
    let solar = house.h.ch.solar_status();
    assert_eq!((solar.enabled, solar.state), (true, State::Holding));
    assert_eq!(solar.hold_until_ms, Some(at + 1 + 300_000));
    assert_eq!(solar.grid_power_w, Some(1_880));
    assert_eq!((s.permitted_ma, s.binding), (6_000, CapSource::Solar));
}

// ---- beside load shedding ----------------------------------------------------------------------

fn both_on(power_limit_w: u32, rise_filter_s: u16, sun: Sun) -> House {
    let mut house = House::new(option_on(), Mode::Solar, sun);
    *house.shedding() = Shedding {
        enabled: true,
        power_limit_w,
        rise_filter_s,
        ..Shedding::DISABLED
    };
    house
}

#[test]
fn scenario_both_on() {
    // A day in 4 h: the sun rises and sets behind clouds, the house takes up to 6.8 kW.
    let mut house = both_on(6_000, 0, Sun::Spare(0));
    house.start();
    let (mut by_solar, mut by_shedding) = (0, 0);
    for minute in 0..240i32 {
        let sun_w = 9_000 * minute * (240 - minute) / 14_400;
        let cloud_w = if minute % 17 < 4 { sun_w * 3 / 4 } else { 0 };
        let house_w = 300 + minute * 7_919 % 6_500 * i32::from(minute % 11 < 3);
        house.sun(Sun::Spare(sun_w - cloud_w - house_w));
        house.run_with(59_999, |house| {
            let s = house.h.ch.state(house.h.now);
            let solar_ma = house.cap();
            let shedding_ma = house.h.shedding_cap_ma().unwrap();
            assert!(s.permitted_ma <= solar_ma && s.permitted_ma <= shedding_ma);
            by_solar += u32::from(s.permitted_ma > 0 && s.binding == CapSource::Solar);
            by_shedding += u32::from(shedding_ma < 6_000);
        });
    }
    assert!(
        by_solar > 1_000 && by_shedding > 100,
        "{by_solar} {by_shedding}"
    );
}

#[test]
fn scenario_load_after_a_solar_pause() {
    let mut house = both_on(9_000, 60, Sun::Spare(-4_000));
    house.start();
    house.run(200_000);
    assert_eq!((house.cap(), house.h.ctl.state), (0, 0xFE));
    assert_eq!(house.h.shedding_cap_ma(), Some(21_739));
    house.sun(Sun::Spare(-7_500));
    assert_eq!(house.h.shedding_cap_ma(), Some(6_521));
}

#[test]
fn scenario_meter_lost_with_both_on() {
    let mut house = both_on(9_000, 60, Sun::Spare(2_100));
    house.start();
    house.until_charging();
    house.run(60_000);
    let from = house.h.sent.len();
    house.sun = Sun::Silent;
    let last = house.readings.last().unwrap().0;
    house.run_with(120_000, |house| {
        if house.h.count(from, "FS") == 0 {
            assert!(house.h.now <= last + 91_000);
        }
    });
    let s = house.h.ch.state(house.h.now);
    assert_eq!(s.binding, CapSource::LoadShedding);
    assert_eq!(house.h.ctl.state, 0xFE);
}

#[test]
fn scenario_meter_back_after_a_stop_in_mode_solar() {
    let mut house = both_on(9_000, 300, Sun::Spare(2_300));
    house.start();
    house.until_charging();
    house.run(60_000);
    house.sun = Sun::Silent;
    house.run(120_000);
    assert_eq!(house.h.ctl.state, 0xFE);
    let from = house.h.sent.len();
    house.sun(Sun::Spare(2_300));
    house.run(10_000);
    let live = house.h.now;
    assert!(house.h.shedding_cap_ma().unwrap() > 10_000);
    house.run(110_000);
    let fe = house
        .h
        .index_of(from, "FE")
        .expect("waits for the rise filter");
    assert!(house.h.sent[fe].at_ms >= live + 88_000);
    assert_eq!(house.h.ctl.capacity_a, 10);
}
