//! Boost on the charger (change `m2-schedule-boost`, tasks 3.5 and 3.5b): the scenarios of `boost`,
//! of "Boost" in `session-limits`, and those of `charge-schedule` and `solar-divert` that a Boost
//! begins or ends. The Boost that must run is followed by `charger_support::decision`. What is written
//! to flash is tested in `config` (`schedule_writes`). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{option_on, House, Sun};
use charger_support::week::*;
use charger_support::{by_nova, config, ChargerHarness, BY_USER};
use evse_core::charger::{
    BoostView, ButtonAction, Command, LimitValue, Mode, PauseCause, Rejected, UserSettings,
    BOOST_MAX_S, BOOST_MIN_S, MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use evse_core::measurement::Quantity;
use evse_core::shedding::Settings as Shedding;
use evse_core::solar::Reference;
use link_support::{Cause, Override};

const HOUR_S: u32 = 3_600;

fn boost(duration_s: u32) -> Command {
    Command::Boost {
        duration_s: Some(duration_s),
    }
}

const UNTIL_UNPLUG: Command = Command::Boost { duration_s: None };

/// Mode Solar, Nova's pause for minutes, no sun.
fn solar_at_night() -> House {
    let mut house = House::with_schedule(car(), Mode::Solar, night(), NIGHT, Some(at(0, 19, 0)));
    house.until(at(0, 19, 10));
    assert_eq!(house.h.status(), WAITS);
    house
}

/// A Boost that starts the charge at once.
fn boosted(mut house: House, cmd: Command) -> House {
    let from = house.h.sent.len();
    house.command(cmd);
    house.starts_once(from, 1_000);
    house
}

fn runs(house: &House) -> bool {
    house.h.ch.boost().is_some()
}

fn below_minimum() -> Gates {
    let mut gates = Gates::NONE;
    gates.insert(Gate::BelowMinimum);
    gates
}

// ---- Boost charges now for a time or until unplug ------------------------------------------------

#[test]
fn scenario_boost_at_night_in_mode_solar() {
    let mut house = solar_at_night();
    house.command(Command::SetPermanentLimit { limit_ma: 16_000 });
    let started = house.h.now;
    let house = boosted(house, boost(2 * HOUR_S));
    assert_eq!(house.h.ctl.capacity_a, 16);
    assert_eq!(house.h.ch.settings().mode, Mode::Solar);
    let until_ms = Some(started + 2 * HOUR_MS);
    assert_eq!(house.h.ch.boost(), Some(BoostView { until_ms }));
    assert_eq!(house.h.solar_cap_ma(), None);
}

#[test]
fn scenario_boost_before_a_slot() {
    let mut house = boosted(waiting(), boost(HOUR_S));
    house.until(at(0, 19, 59) + 55);
    assert!(house.is_charging());
    house.until(at(0, 20, 0) + 5);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    next_slot_starts(&mut house);
}

#[test]
fn scenario_until_unplug() {
    let mut house = boosted(solar_at_night(), UNTIL_UNPLUG);
    assert_eq!(house.h.ch.boost(), Some(BoostView { until_ms: None }));
    house.until(at(1, 8, 0));
    assert!(house.is_charging() && runs(&house));
    house.plug(false);
    house.run(5_000);
    assert!(!runs(&house));
    house.plug(true);
    house.run(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
}

/// Started without a car, it waits for the next one and ends with it.
#[test]
fn a_boost_without_a_car_is_for_the_next_one() {
    let mut house = solar_at_night();
    house.plug(false);
    house.run(60_000);
    house.command(UNTIL_UNPLUG);
    house.run(10 * 60_000);
    assert!(runs(&house));
    house.plug(true);
    house.run(60_000);
    assert!(house.is_charging() && runs(&house));
    house.plug(false);
    house.run(5_000);
    assert!(!runs(&house));
}

#[test]
fn scenario_no_clock() {
    let mut house = House::with_schedule(car(), Mode::Scheduled, night(), NIGHT, None);
    house.run(60_000);
    assert_eq!(house.closed(), [Gate::Schedule]);
    let mut house = boosted(house, boost(BOOST_MIN_S));
    house.run(u64::from(BOOST_MIN_S) * 1_000 - 65_000);
    assert!(house.is_charging());
    house.run(10_000);
    assert_eq!(house.h.status(), WAITS);
}

#[test]
fn scenario_duration_out_of_range() {
    let mut house = boosted(waiting(), boost(HOUR_S));
    let before = house.h.ch.boost();
    let from = house.h.sent.len();
    for duration_s in [0, 300, BOOST_MIN_S - 1, BOOST_MAX_S + 1, 100_000, u32::MAX] {
        let refused = house.h.command(boost(duration_s));
        let (min_s, max_s) = (900, 86_400);
        assert_eq!(refused, Err(Rejected::DurationOutOfRange { min_s, max_s }));
        assert_eq!(house.h.ch.boost(), before);
    }
    assert!(house.h.control_frames_from(from).is_empty());
    for duration_s in [BOOST_MIN_S, BOOST_MAX_S] {
        house.command(boost(duration_s));
    }
}

// ---- Boost never passes a current limit or a protection ------------------------------------------

#[test]
fn scenario_user_limit() {
    let mut house = boosted(waiting(), boost(HOUR_S));
    house.command(Command::SetPermanentLimit { limit_ma: 10_000 });
    house.run(5_000);
    assert_eq!(house.h.ch.state(house.h.now).permitted_ma, 10_000);
    assert_eq!(house.h.ctl.capacity_a, 10);
}

#[test]
fn scenario_load_shedding_during_a_boost() {
    let mut house = waiting();
    shed(&mut house);
    let started = house.h.now;
    let mut house = boosted(house, boost(2 * HOUR_S));
    house.sun(HEAVY);
    house.run(600_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    let until_ms = Some(started + 2 * HOUR_MS);
    assert_eq!(house.h.ch.boost(), Some(BoostView { until_ms }));
    let from = house.h.sent.len();
    house.sun(NIGHT);
    house.starts_once(from, 60_000);
    house.run(started + 2 * HOUR_MS - house.h.now - 5_000);
    assert!(house.is_charging());
    house.run(10_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
}

// ---- Starting a Boost is a resume ----------------------------------------------------------------

#[test]
fn scenario_after_a_user_pause() {
    let mut house = solar_at_night();
    house.command(Command::Pause);
    house.run(HOUR_MS);
    assert_eq!(house.h.status(), BY_USER);
    boosted(house, boost(HOUR_S));
}

/// It ends an unexplained stop too, like a resume.
#[test]
fn a_boost_ends_an_unexplained_stop() {
    boosted(stopped(), boost(HOUR_S));
}

#[test]
fn scenario_just_after_the_end_of_a_slot() {
    let mut house = House::scheduled(night(), NIGHT, at(1, 5, 50));
    house.until(at(1, 6, 0) + 10);
    assert_eq!(house.h.status(), WAITS);
    let from = house.h.sent.len();
    house.command(boost(HOUR_S));
    let resume_at_ms = house.h.ch.state(house.h.now).resume_at_ms.expect("a time");
    assert_eq!(house.h.status(), by_nova(PauseCause::MinOffTime));
    assert!((15_000..=MIN_OFF_MS).contains(&(resume_at_ms - house.h.now)));
    house.starts_once(from, 30_000);
    assert_eq!(house.first_wake(from), Some(resume_at_ms));
}

/// Mode Solar, a session limit of 1000 Wh just reached during a Boost of 4 h.
fn limit_reached() -> House {
    let mut house = boosted(solar_at_night(), boost(4 * HOUR_S));
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(1_000)));
    house.until_it(HOUR_MS, |house| house.closed() == [Gate::SessionLimit]);
    house.run(60_000);
    assert!(runs(&house));
    house
}

/// Spec `session-limits`, "Boost", too.
#[test]
fn scenario_session_limit_reached() {
    let mut house = limit_reached();
    house.command(Command::StopBoost);
    house.run(60_000);
    let house = boosted(house, boost(HOUR_S));
    assert_eq!(house.h.ch.session_limit(), None);
}

#[test]
fn scenario_sent_again_after_the_session_limit() {
    let house = limit_reached();
    let again = house.h.now;
    let house = boosted(house, boost(4 * HOUR_S));
    assert_eq!(house.h.ch.session_limit(), None);
    let until_ms = Some(again + 4 * HOUR_MS);
    assert_eq!(house.h.ch.boost(), Some(BoostView { until_ms }));
}

#[test]
fn scenario_sent_again_before_the_session_limit() {
    let mut house = boosted(solar_at_night(), boost(4 * HOUR_S));
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(10_000)));
    house.until_it(HOUR_MS, |house| {
        house.h.ch.session_limit().is_some_and(|l| l.used >= 9_900)
    });
    let from = house.h.sent.len();
    house.command(boost(4 * HOUR_S));
    house.until_it(60_000, |house| house.closed() == [Gate::SessionLimit]);
    house.run(5_000);
    assert_eq!(house.h.status(), WAITS);
    assert_eq!((house.h.count(from, "FS"), house.wakes(from)), (1, 0));
}

#[test]
fn scenario_sent_again_behind_load_shedding() {
    let mut house = limit_reached();
    shed(&mut house);
    house.sun(HEAVY);
    house.run(60_000);
    let before = (house.h.ch.boost(), house.h.ch.session_limit());
    let refused = house.h.command(boost(4 * HOUR_S));
    assert_eq!(refused, Err(Rejected::GateClosed(below_minimum())));
    assert_eq!((house.h.ch.boost(), house.h.ch.session_limit()), before);
    assert!(before.0.is_some() && before.1.is_some_and(|l| l.limit.reached));
}

/// The gate closes in the very turn of the command: refused all the same, and nothing has changed.
#[test]
fn a_gate_that_closes_in_the_turn_of_the_boost_refuses_it() {
    let mut house = waiting();
    house.command(Command::Pause);
    house.run(60_000);
    shed(&mut house);
    house.sun = HEAVY;
    house.run(1);
    house.reading();
    // Handed over, not evaluated yet.
    house.h.hand_over_grid();
    let refused = house.h.command(boost(HOUR_S));
    assert_eq!(refused, Err(Rejected::GateClosed(below_minimum())));
    assert!(!runs(&house));
    assert_eq!(house.h.status(), BY_USER);
}

#[test]
fn scenario_heartbeat_unavailable() {
    let mut house = waiting();
    house.h.ctl.mute = true;
    house.run(30_000);
    let refused = house.h.command(boost(HOUR_S));
    let Err(Rejected::GateClosed(closed)) = refused else {
        panic!("{refused:?}");
    };
    assert!(closed.contains(Gate::HeartbeatUnavailable));
    // The Boost passes over that gate: it is no reason.
    assert!(!closed.contains(Gate::Schedule));
    assert!(!runs(&house));
}

#[test]
fn scenario_mode_normal() {
    let mut house = House::with_schedule(car(), Mode::Normal, night(), NIGHT, Some(at(0, 19, 0)));
    house.run(60_000);
    for cmd in [UNTIL_UNPLUG, boost(HOUR_S)] {
        assert_eq!(house.h.command(cmd), Err(Rejected::BoostNotNeeded));
    }
    house.command(Command::SetMode(Mode::Off));
    assert_eq!(house.h.command(UNTIL_UNPLUG), Err(Rejected::ModeOff));
    assert!(!runs(&house));
}

/// A deferred start on a controller that shows 0xFF is refused, as a resume is.
#[test]
fn a_boost_on_a_disabled_controller_is_refused() {
    let mut ctl = car();
    ctl.state = 0xFF;
    let mut house = House::with_schedule(ctl, Mode::Solar, night(), NIGHT, None);
    house.run(5_000);
    let refused = house.h.command(UNTIL_UNPLUG);
    assert_eq!(refused, Err(Rejected::ControllerDisabled));
}

// ---- What ends a Boost ---------------------------------------------------------------------------

#[test]
fn scenario_unplugged() {
    let mut house = boosted(waiting(), boost(4 * HOUR_S));
    house.run(HOUR_MS);
    house.plug(false);
    house.run(5_000);
    assert!(!runs(&house));
    house.plug(true);
    house.run(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
}

#[test]
fn scenario_pause_by_the_button() {
    let mut house = boosted(waiting(), boost(4 * HOUR_S));
    assert_eq!(press(&mut house), ButtonAction::Paused);
    assert!(!runs(&house));
    house.run(60_000);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.run(1_000);
    assert!(!runs(&house));
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    next_slot_starts(&mut house);
}

#[test]
fn scenario_session_limit_during_a_boost() {
    let mut house = limit_reached();
    assert_eq!(house.h.status(), WAITS);
    house.command(Command::Pause);
    assert!(!runs(&house));
}

#[test]
fn scenario_power_cut() {
    let mut house = boosted(solar_at_night(), boost(4 * HOUR_S));
    house.power_cut_until(at(0, 20, 0), 0);
    assert!(!runs(&house));
    house.stays_asleep(HOUR_MS);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
}

#[test]
fn scenario_same_mode_again() {
    let mut house = boosted(solar_at_night(), boost(4 * HOUR_S));
    house.command(Command::SetMode(Mode::Solar));
    house.run(60_000);
    assert!(house.is_charging() && runs(&house));
    // Another mode ends it, even one that keeps the charge.
    house.command(Command::SetMode(Mode::Normal));
    assert!(!runs(&house));
    house.command(Command::SetMode(Mode::Solar));
    assert!(!runs(&house));
}

/// A controller reboot, a fault and a cut line pause the charge, not the Boost.
#[test]
fn what_does_not_end_a_boost() {
    let mut house = boosted(waiting(), boost(2 * HOUR_S));
    house.reboot();
    house.until_it(START_MS, House::is_charging);
    let now = house.h.now;
    let fault = house.h.ctl.enter_fault(now, 0x06);
    house.h.inject(&fault);
    house.run(5_000);
    assert!(runs(&house) && !house.is_charging());
    house.h.ctl.recover_through_zero(house.h.now);
    house.until_it(START_MS, House::is_charging);
    house.link_flap();
    house.until_it(START_MS, House::is_charging);
    assert!(runs(&house));
}

// ---- The end of a Boost gives the charge back to the mode ----------------------------------------

#[test]
fn scenario_ends_inside_a_slot() {
    let mut house = House::scheduled(night(), NIGHT, at(0, 20, 50));
    house.until(at(0, 21, 0));
    let mut house = boosted(house, boost(2 * HOUR_S));
    let from = house.h.sent.len();
    house.until(at(0, 23, 10));
    assert!(house.is_charging() && !runs(&house));
    assert_eq!(house.h.count(from, "FS") + house.wakes(from), 0);
}

#[test]
fn scenario_ends_without_sun() {
    let mut house = boosted(solar_at_night(), boost(4 * HOUR_S));
    let from = house.h.sent.len();
    house.command(Command::StopBoost);
    assert_eq!(house.cap(), 0, "in the same turn");
    house.run(1_000);
    assert_eq!(house.h.count(from, "FS"), 1);
    house.stays_asleep(HOUR_MS);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, 110_000);
}

/// Spec `solar-divert`.
#[test]
fn scenario_boost_ends_in_full_sun() {
    let mut house = boosted(solar_at_night(), boost(4 * HOUR_S));
    // 9 A.
    house.sun(Sun::Spare(6_300));
    house.run(60_000);
    let from = house.h.sent.len();
    house.command(Command::StopBoost);
    assert_eq!(house.cap(), 9_000);
    house.run(60_000);
    assert_eq!((house.is_charging(), house.h.ctl.capacity_a), (true, 9));
    assert_eq!(house.h.count(from, "FS") + house.wakes(from), 0);
}

/// Mode Solar, a car that draws up to `car_max_ma`, and a Boost since `ms`, which started the charge
/// or raised the one of the sun. The meter reads every `period_ms`.
fn boost_over(
    phases: u8,
    reference: Reference,
    car_max_ma: u32,
    sun: Sun,
    period_ms: u64,
    ms: u64,
) -> House {
    let start = Some(at(0, 19, 0));
    let mut house = House::with_schedule_on(phases, car(), Mode::Solar, night(), sun, start);
    house.settings().reference = reference;
    house.h.grid.as_mut().unwrap().configured |= 1 << Quantity::SolarPower.index();
    house.car_max_ma = car_max_ma;
    house.until(at(0, 19, 10));
    house.period_ms = period_ms;
    house.sun(sun);
    house.command(boost(HOUR_S));
    house.run(ms);
    assert!(house.is_charging());
    house
}

fn stops_in_the_same_turn(house: &mut House) {
    let from = house.h.sent.len();
    house.command(Command::StopBoost);
    assert_eq!(house.cap(), 0, "in the same turn");
    house.run(1_000);
    assert_eq!(house.h.count(from, "FS"), 1);
}

fn goes_on(house: &mut House) {
    let from = house.h.sent.len();
    house.command(Command::StopBoost);
    house.run(60_000);
    assert!(house.is_charging() && house.cap() >= 6_000);
    assert_eq!(house.h.count(from, "FS") + house.wakes(from), 0);
}

const REFERENCES: [Reference; 2] = [Reference::Grid, Reference::SolarPower];

/// The newest reading is from before the car drew: its current is no sun.
#[test]
fn a_boost_stopped_before_the_meter_saw_the_car_leaves_no_hold() {
    for phases in [1, 3] {
        for reference in REFERENCES {
            // 3 A are left at most on one phase, 1 A on three.
            for sun in [NIGHT, Sun::Spare(700)] {
                let mut house = boost_over(phases, reference, 32_000, sun, 60_000, 10_000);
                stops_in_the_same_turn(&mut house);
            }
        }
    }
}

#[test]
fn a_boost_that_ends_in_the_sun_hands_the_charge_over() {
    for phases in [1, 3] {
        for reference in REFERENCES {
            goes_on(&mut boost_over(
                phases, reference, 32_000, DAY, 10_000, 60_000,
            ));
        }
    }
}

/// A car that takes 3 A of the 6 A or more that it may.
#[test]
fn a_boost_that_ends_on_a_car_that_draws_little() {
    // 4 A of sun, read before the car drew: 7 A with the current since.
    let mut house = boost_over(3, Reference::Grid, 3_000, Sun::Spare(2_800), 60_000, 10_000);
    stops_in_the_same_turn(&mut house);
    // The meter has seen the car: it buys nothing, so 6 A are right, as in mode Solar.
    goes_on(&mut boost_over(
        3,
        Reference::Grid,
        3_000,
        Sun::Spare(2_800),
        10_000,
        60_000,
    ));
    let mut house = boost_over(3, Reference::Grid, 3_000, Sun::Spare(700), 10_000, 60_000);
    stops_in_the_same_turn(&mut house);
    goes_on(&mut boost_over(
        3,
        Reference::Grid,
        3_000,
        SOME,
        10_000,
        60_000,
    ));
}

/// Without the car's current only the export proves the sun. The price of a stop in the same turn: one
/// pause that the sun did not need, until it has been steady again.
#[test]
fn a_boost_that_ends_in_the_sun_without_the_current_of_the_car() {
    let lost = |sun| {
        let mut house = boost_over(3, Reference::Grid, 32_000, sun, 10_000, 60_000);
        house.gg_lost = true;
        house.run(20_000);
        house
    };
    // 32 A drawn, 4 A exported.
    let mut house = lost(DAY);
    stops_in_the_same_turn(&mut house);
    let from = house.h.sent.len();
    house.starts_once(from, 150_000);
    // 10 A more than the car draws.
    goes_on(&mut lost(Sun::Spare(30_000)));
}

/// The hold is for a charge that the sun gave: a Boost never leaves one behind it.
#[test]
fn a_mode_chosen_during_a_boost_keeps_the_rule_of_a_mode_change() {
    let mut house = boosted(waiting(), boost(4 * HOUR_S));
    house.command(Command::SetMode(Mode::Solar));
    house.run(200_000);
    // As from mode Normal to Solar: 6 A for the hold, then a pause.
    assert_eq!((house.is_charging(), house.cap()), (true, 6_000));
    house.run(150_000);
    assert_eq!(house.h.status(), WAITS);
}

// ---- charge-schedule: a start in progress, and one without an answer -----------------------------

#[test]
fn scenario_boost_stopped_at_once() {
    let mut house = House::with_schedule(
        stopped_car(),
        Mode::Solar,
        night(),
        NIGHT,
        Some(at(0, 19, 0)),
    );
    house.until(at(0, 19, 10));
    assert_eq!(house.h.status(), BY_USER);
    // The next state reading is a second away at least.
    house.h.ctl.at_events = false;
    house.h.ctl.override_next("GS", Override::Mute);
    let from = house.h.sent.len();
    house.command(boost(HOUR_S));
    assert_eq!(house.h.count(from, "FE"), 1);
    let reads = house.h.active_read_ms.len();
    house.run(1_000);
    assert_eq!(house.h.active_read_ms.len(), reads, "read already");
    house.command(Command::StopBoost);
    assert_eq!(house.h.count(from, "FS"), 0);
    house.run(15_000);
    assert!(house.h.active_read_ms.len() > reads);
    assert_eq!(house.h.count(from, "FS"), 1);
    assert_eq!(house.h.status(), WAITS);
}

/// Spec solar-divert, too: a wake at the charger, read while the `$FE` waits for its reply, ends no
/// start; the next reading does. Found by `any_sequence`.
#[test]
fn scenario_reply_that_never_comes() {
    let mut house = waiting();
    house.h.ctl.override_next("FE", Override::Mute);
    house.h.ctl.override_next("GS", Override::Mute);
    let (start, from) = (house.h.now, house.h.sent.len());
    let reads = house.h.active_read_ms.len();
    house.command(boost(HOUR_S));
    house.command(Command::StopBoost);
    house.h.ctl.wake_locally(house.h.now, Cause::Own);
    house.run(1_000);
    assert_eq!(house.h.count(from, "FE"), 1);
    assert_eq!(house.h.active_read_ms.len(), reads + 1);
    house.run(2_000);
    assert_eq!((house.closed(), house.h.count(from, "FS")), (vec![], 0));
    house.until_it(15_000, |house| house.h.count(from, "FS") > 0);
    assert!(house.h.active_read_ms.len() > reads + 1);
    assert!(house.h.now - start <= 15_500);
    house.run(1_000);
    assert_eq!(house.h.status(), WAITS);
}

/// After that wake the car stops the charge by itself: no start is in progress any more, and a second
/// Boost ends the new stop. Stopped before its `$FE`, it leaves Nova's wait. Found by `any_sequence`.
#[test]
fn a_stop_after_a_wake_read_before_the_reply_ends_the_start() {
    let mut house = solar_at_night();
    house.h.ctl.override_next("FE", Override::Mute);
    house.command(boost(HOUR_S));
    house.h.ctl.wake_locally(house.h.now, Cause::Own);
    house.run(1_000);
    house.stop_by_itself();
    house.run(MIN_OFF_MS);
    let from = house.h.sent.len();
    house.command(boost(HOUR_S));
    house.run(500);
    house.command(Command::StopBoost);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    assert_eq!(house.wakes(from), 0, "before the resume dwell");
    // Nova's pause: its boot lock is released.
    house.reboot();
    house.run(10_000);
    assert!(!house.h.ctl.boot_locked);
    house.stays_asleep(60_000);
}

#[test]
fn scenario_off_during_the_start() {
    for lost in [false, true] {
        let mut house = waiting();
        if lost {
            house.h.ctl.override_next("FE", Override::Mute);
        }
        house.command(boost(HOUR_S));
        let from = house.h.sent.len();
        house.command(Command::SetMode(Mode::Off));
        house.run(5_000);
        let frames = house.h.control_frames_from(from);
        // A `$FE` that never came leaves the controller asleep: there is nothing to stop.
        assert_eq!(frames.first(), (!lost).then_some(&"FS"), "{frames:?}");
        assert_eq!(house.h.ctl.state, 0xFE);
        assert!(!runs(&house));
    }
}

/// A Boost that ends an unexplained stop, its `$FE` without an answer, then stopped 1 s later.
fn stopped_without_an_answer() -> House {
    let mut house = stopped();
    let start = house.h.now;
    house.start_unanswered(boost(HOUR_S));
    house.run(1_000);
    house.command(Command::StopBoost);
    assert_eq!(house.closed(), [], "the start is in progress");
    house.until_it(15_000, |house| house.closed() == [Gate::Schedule]);
    let took = house.h.now - start;
    assert!((14_000..=15_500).contains(&took), "{took}");
    assert_eq!(house.h.status(), WAITS);
    house.h.ctl.clear_overrides();
    house
}

#[test]
fn scenario_boost_stopped_no_answer() {
    let mut house = stopped_without_an_answer();
    next_slot_starts(&mut house);
}

#[test]
fn scenario_pause_after_the_boost() {
    let mut house = stopped_without_an_answer();
    house.command(Command::Pause);
    let from = house.h.sent.len();
    house.until(at(0, 22, 30));
    assert_eq!((house.h.status(), house.wakes(from)), (BY_USER, 0));
    house.command(Command::Resume);
    house.run(1_000);
    assert_eq!(house.h.count(from, "FE"), 1);
}

/// The Boost is over, so the resume is one made while Nova waits, by a command or a press.
#[test]
fn scenario_resume_after_the_boost_was_stopped() {
    for by_press in [false, true] {
        let mut house = stopped();
        let start = house.h.now;
        house.start_unanswered(boost(HOUR_S));
        house.run(1_000);
        house.command(Command::StopBoost);
        house.run(1_000);
        if by_press {
            assert_eq!(press(&mut house), ButtonAction::Resumed);
        } else {
            house.command(Command::Resume);
        }
        assert_eq!(house.closed(), [], "the start is in progress");
        house.until_it(15_000, |house| house.closed() == [Gate::Schedule]);
        assert!(house.h.now - start <= 15_500);
        assert_eq!(house.h.status(), WAITS);
        house.h.ctl.clear_overrides();
        next_slot_starts(&mut house);
    }
}

/// A slot whose `$FE` gets no answer leaves Nova's own pause, and the next one starts the charge.
#[test]
fn a_resume_that_outlived_a_start_waits_through_a_slot_without_an_answer() {
    let mut house = House::with_schedule(
        stopped_car(),
        Mode::Scheduled,
        schedule(&[slot((22, 0), (22, 2))]),
        NIGHT,
        Some(at(0, 21, 40)),
    );
    house.until(at(0, 21, 50));
    house.start_unanswered(boost(HOUR_S));
    house.run(1_000);
    house.command(Command::StopBoost);
    house.command(Command::Resume);
    house.until_it(16_000, |house| house.closed() == [Gate::Schedule]);
    assert_eq!(house.h.status(), WAITS);
    house.h.ctl.clear_overrides();
    house.until(at(0, 21, 59));
    let from = house.h.sent.len();
    house.h.ctl.override_next("FE", Override::Mute);
    house.until_it(90_000, |house| house.h.count(from, "FE") == 1);
    house.refuse_currents();
    house.until(at(0, 22, 3));
    assert_eq!(house.h.count(from, "FE"), 1);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    house.h.ctl.clear_overrides();
    house.skip_until(at(1, 21, 58));
    let from = house.h.sent.len();
    house.until(at(1, 22, 0));
    house.starts_once(from, 30_000);
}

/// The start was asked for: once the Boost is over, it is the sun's to give.
#[test]
fn a_boost_during_a_start_by_the_sun_leaves_the_sun_to_decide() {
    let mut house =
        House::with_schedule(stopped_car(), Mode::Solar, night(), DAY, Some(at(0, 12, 0)));
    house.until(at(0, 12, 10));
    house.start_unanswered(Command::Resume);
    house.run(1_000);
    house.command(boost(HOUR_S));
    house.command(Command::StopBoost);
    house.run(16_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    house.h.ctl.clear_overrides();
    let from = house.h.sent.len();
    house.starts_once(from, 120_000);
}

#[test]
fn scenario_wake_proved_later() {
    let mut house = stopped_without_an_answer();
    house.run(60_000);
    let from = house.h.sent.len();
    let awake = house.h.ctl.wake_by_itself(house.h.now);
    house.h.inject(&awake);
    house.run(1_000);
    assert_eq!(house.h.count(from, "FS"), 1);
    assert_eq!(house.h.status(), WAITS);
    next_slot_starts(&mut house);
}

#[test]
fn scenario_boost_stopped_before_the_start_command() {
    let mut house = House::with_schedule(
        stopped_car(),
        Mode::Scheduled,
        night(),
        NIGHT,
        Some(at(0, 19, 0)),
    );
    assert_eq!(house.h.status(), BY_USER);
    assert!(house.h.now < MIN_OFF_MS);
    let from = house.h.sent.len();
    house.command(boost(HOUR_S));
    house.run(2_000);
    house.command(Command::StopBoost);
    house.run(1_000);
    assert_eq!(house.h.status(), WAITS);
    assert_eq!(house.h.count(from, "FE"), 0);
    next_slot_starts(&mut house);
}

/// The sun decides at once: the law holds 6 A until the start is read, then the resume waits.
#[test]
fn scenario_mode_solar_chosen_no_answer() {
    let mut house = stopped();
    house.start_unanswered(boost(HOUR_S));
    house.command(Command::SetMode(Mode::Solar));
    assert!(house.cap() >= 6_000, "in the same turn");
    house.run(20_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    house.h.ctl.clear_overrides();
    house.stays_asleep(60_000);
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, 110_000);
}

// ---- Boost writes nothing ------------------------------------------------------------------------

/// The writes are counted in `config`; here the starts, and the settings revision.
#[test]
fn scenario_boost_flood() {
    let mut house = solar_at_night();
    let rev = house.h.ch.state(house.h.now).settings_rev;
    let from = house.h.sent.len();
    for i in 0..600 {
        house.command(if i % 2 == 0 {
            UNTIL_UNPLUG
        } else {
            Command::StopBoost
        });
        house.run(1_000);
    }
    let sent = &house.h.sent[from..];
    let times = |body: &str| -> Vec<u64> {
        sent.iter()
            .filter(|s| s.body == body)
            .map(|s| s.at_ms)
            .collect()
    };
    let (starts, stops) = (times("FE"), times("FS"));
    assert!((10..=20).contains(&starts.len()), "{}", starts.len());
    for start in starts {
        let last_stop = stops.iter().filter(|at| **at < start).max();
        assert!(last_stop.is_none_or(|at| start - at >= MIN_OFF_MS));
    }
    assert_eq!(house.h.ch.state(house.h.now).settings_rev, rev);
}

/// Mode Solar with the option off by the installer: a Boost still charges, and the end of it waits.
#[test]
fn a_boost_in_mode_solar_needs_no_solar_option() {
    let mut off = option_on();
    off.enabled = false;
    let user = UserSettings {
        mode: Mode::Solar,
        ..charger_support::normal(32_000)
    };
    let mut h = ChargerHarness::new(config(), user, car());
    let mut grid = charger_support::Grid::new(Shedding::DISABLED);
    grid.solar = off;
    h.grid = Some(grid);
    h.start();
    h.advance(60_000);
    assert_eq!(h.status(), WAITS);
    h.command(UNTIL_UNPLUG).unwrap();
    h.advance(5_000);
    assert_eq!(h.ctl.state, 0x03);
    h.command(Command::StopBoost).unwrap();
    h.advance(5_000);
    assert_eq!(h.status(), WAITS);
}
