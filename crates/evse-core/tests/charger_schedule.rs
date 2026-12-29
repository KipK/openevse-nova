//! Mode Scheduled on the charger (change `m2-schedule-boost`, tasks 3.1 to 3.4): the scenarios of
//! `charge-schedule`, of "A charge handed over by the clock needs sun at once" and "The sun rules hold
//! wherever the sun decides" (`solar-divert`), and those of `charge-control` and `charge-constraints`
//! about the schedule. `charger_support::decision` judges who decides at every turn. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::flash::METER_AGE_MS;
use charger_support::house::{House, Sun};
use charger_support::week::*;
use charger_support::{config, EXTERNAL};
use evse_core::charger::{
    ButtonAction, ChargerConfig, Command, LimitValue, Mode, Rejected, ScheduleStatus, BOOST_MIN_S,
    MIN_OFF_MS,
};
use evse_core::constraints::{Gate, Gates};
use evse_core::schedule::{in_force, Schedule};
use link_support::{Cause, FakeController, FrontButton, Override};

/// In the slot of [`night`], charging for minutes.
fn charging_at_night() -> House {
    let mut house = House::scheduled(night(), NIGHT, at(0, 23, 0));
    house.until(at(0, 23, 10));
    assert!(house.is_charging());
    house
}

fn status(house: &House) -> ScheduleStatus {
    house.h.ch.schedule_status()
}

fn gates(closed: &[Gate]) -> Gates {
    let mut gates = Gates::NONE;
    for gate in closed {
        gates.insert(*gate);
    }
    gates
}

// ---- Slots are weekly and in local time ----------------------------------------------------------

#[test]
fn scenario_slots_that_touch() {
    let slots = schedule(&[slot((22, 0), (0, 0)), slot((0, 0), (6, 0))]);
    let mut house = House::scheduled(slots, NIGHT, at(0, 23, 50));
    house.until(at(0, 23, 55));
    let from = house.h.sent.len();
    house.until(at(1, 0, 5));
    assert!(house.is_charging());
    assert_eq!(house.h.count(from, "FS"), 0);
}

// ---- Nova is in a slot or not at every instant ---------------------------------------------------

#[test]
fn scenario_slot_changed_during_a_charge() {
    let mut house = charging_at_night();
    house.until(at(1, 3, 0));
    let from = house.h.sent.len();
    house.h.set_schedule(schedule(&[slot((22, 0), (2, 0))]));
    assert_eq!(house.h.control_frames_from(from).last(), Some(&"FS"));
    assert_eq!(house.closed(), [Gate::Schedule]);
}

#[test]
fn scenario_slots_changed_twice_in_a_minute() {
    let evening = slot((20, 0), (21, 0));
    let mut house = House::scheduled(schedule(&[evening]), NIGHT, at(0, 14, 0));
    house.until(at(0, 14, 20) + 10);
    assert_eq!(house.closed(), [Gate::Schedule]);
    let during = slot((14, 0), (15, 0));
    house.h.set_schedule(schedule(&[evening, during]));
    house.run(1);
    assert_eq!(house.closed(), []);
    house.until(at(0, 14, 20) + 50);
    house.h.set_schedule(schedule(&[evening]));
    // The dwell has just passed: the start, if any, finishes first.
    house.until_it(2_000, |house| house.closed() == [Gate::Schedule]);
}

#[test]
fn scenario_clock_corrected_backwards_over_an_edge() {
    for after_s in [5, 45] {
        let mut house = waiting();
        house.until(at(0, 22, 0) + after_s);
        let from = house.h.sent.len();
        let charged = house.is_charging();
        assert_eq!(charged, after_s == 45);
        house.h.set_wall_clock(at(0, 21, 59) + 50);
        house.run(1_000);
        assert_eq!(house.closed(), [Gate::Schedule]);
        house.starts_once(from, 60_000);
        assert_eq!(house.h.count(from, "FS"), usize::from(charged));
    }
}

/// The edge is decided within 2 s, whatever the second of the first turn.
#[test]
fn the_edges_are_decided_within_two_seconds() {
    let mut house = waiting();
    house.until(at(0, 21, 59) + 58);
    let to_open = house.until_it(4_000, |house| house.closed().is_empty());
    assert!((1_900..=4_000).contains(&to_open), "{to_open}");
    house.until(at(1, 5, 59) + 58);
    let from = house.h.sent.len();
    let to_stop = house.until_it(6_000, |house| house.h.count(from, "FS") > 0);
    assert!((1_900..=6_000).contains(&to_stop), "{to_stop}");
}

/// Nothing wakes the charger but its own deadlines and the controller.
#[test]
fn the_charger_asks_for_its_turn_at_an_edge() {
    let mut house = waiting();
    house.until(at(0, 21, 59) + 58);
    house.h.advance(4_000);
    assert_eq!(house.closed(), []);
    house.until(at(1, 5, 59) + 58);
    let from = house.h.sent.len();
    house.h.advance(4_000);
    assert_eq!(house.h.count(from, "FS"), 1);
}

// ---- A start in progress finishes first ----------------------------------------------------------

/// The controller answers nothing more, or everything but the start.
#[test]
fn scenario_start_without_an_answer() {
    for silent in [true, false] {
        let mut house = charging_at_night();
        house.command(Command::Pause);
        house.until(at(1, 5, 59) + 59);
        let start = house.h.now;
        house.start_unanswered(Command::Resume);
        house.h.ctl.mute = silent;
        house.run(1_500);
        assert_eq!(house.closed(), [], "the slot is over, the start is not");
        house.until_it(15_000, |house| house.closed().contains(&Gate::Schedule));
        let took = house.h.now - start;
        assert!(took <= 15_500, "{took}");
        // The heartbeat gate cancels the start before that.
        assert!(silent || took >= 14_000, "{took}");
    }
}

/// An end of a slot, whatever the answer to the start: it is read, then `$FS`.
#[test]
fn a_start_that_works_is_read_before_the_slot_ends_it() {
    let mut house = charging_at_night();
    house.command(Command::Pause);
    house.until(at(1, 5, 59) + 59);
    // The answer comes, the state does not.
    house.h.ctl.at_events = false;
    for _ in 0..3 {
        house.h.ctl.override_next("GS", Override::Mute);
    }
    let from = house.h.sent.len();
    house.command(Command::Resume);
    assert_eq!(house.h.count(from, "FE"), 1);
    house.until_it(15_000, |house| house.h.count(from, "FS") > 0);
    let read = house.h.active_read_ms.last().copied().unwrap();
    let paused = house.h.sent[house.h.index_of(from, "FS").unwrap()].at_ms;
    assert!(read >= house.h.sent[from].at_ms && read <= paused);
    house.run(5_000);
    assert_eq!(house.h.status(), WAITS);
}

// ---- A start without an answer gives an external stop back ---------------------------------------

/// An external stop in a slot, a second before it ends.
fn stopped_at_the_end_of_a_slot() -> House {
    let mut house = House::with_schedule(
        stopped_car(),
        Mode::Scheduled,
        schedule(&[slot((8, 0), (19, 0)), slot((22, 0), (6, 0))]),
        NIGHT,
        Some(at(0, 18, 50)),
    );
    house.until(at(0, 18, 59) + 59);
    assert_eq!(house.h.status(), EXTERNAL);
    house
}

#[test]
fn scenario_slot_ends_no_answer() {
    let mut house = stopped_at_the_end_of_a_slot();
    house.start_unanswered(Command::Resume);
    house.until_it(16_000, |house| house.closed() == [Gate::Schedule]);
    assert_eq!(house.h.status(), EXTERNAL);
    house.h.ctl.clear_overrides();
    next_slot_starts_nothing(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
}

/// A line that loses most frames: the start is answered or the link goes down before the 15 s, so only
/// an answer that no known controller gives (`House::start_unanswered`) reaches them. Whatever is lost,
/// the stop is back or the pause is Nova's, as the start was answered.
#[test]
fn a_noisy_line_leaves_no_start_without_an_answer_for_15_s() {
    for seed in 1u32..=300 {
        let mut house = stopped_at_the_end_of_a_slot();
        let mut random = seed;
        house.h.noise = core::iter::repeat_with(|| {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            random >> 24 < 154
        })
        .take(60)
        .collect();
        let from = house.h.sent.len();
        house.command(Command::Resume);
        let mut down = false;
        house.run_with(20_000, |house| {
            down |= house.closed().contains(&Gate::HeartbeatUnavailable);
        });
        house.h.noise.clear();
        assert!(house.h.decision.seen.stop_back == 0 || down, "seed {seed}");
        house.run(60_000);
        let answered = house
            .h
            .active_read_ms
            .iter()
            .any(|at| *at >= house.h.sent[from].at_ms);
        // A start that the noise held back until the slot was over is no start.
        let sent = house.h.count(from, "FE") > 0;
        let held = if answered || !sent { WAITS } else { EXTERNAL };
        assert_eq!(house.h.status(), held, "seed {seed}");
    }
}

/// The answer is lost once: the link sends the start again, and its outcome is read.
#[test]
fn a_single_lost_answer_is_not_the_end_of_a_start() {
    let mut house = stopped_at_the_end_of_a_slot();
    let from = house.h.sent.len();
    house.h.ctl.override_next("FE", Override::Mute);
    house.command(Command::Resume);
    house.run(15_000);
    assert_eq!(
        (house.h.count(from, "FE"), house.h.count(from, "FS")),
        (2, 1)
    );
    assert_eq!(house.h.status(), WAITS);
    next_slot_starts(&mut house);
}

/// No answer at all takes the link down, and that gate alone cancels the resume (A17).
#[test]
fn a_start_never_answered_takes_the_link_down_and_the_stop_is_back() {
    let mut house = stopped_at_the_end_of_a_slot();
    for _ in 0..10 {
        house.h.ctl.override_next("FE", Override::Mute);
    }
    house.command(Command::Resume);
    house.until_it(15_000, |house| {
        house.closed().contains(&Gate::HeartbeatUnavailable)
    });
    house.h.ctl.clear_overrides();
    house.run(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (EXTERNAL, vec![Gate::Schedule])
    );
    next_slot_starts_nothing(&mut house);
}

/// The same in mode Solar, at night then in the morning.
#[test]
fn a_start_never_answered_in_mode_solar_gives_the_stop_back() {
    let mut house =
        House::with_schedule(stopped_car(), Mode::Solar, night(), DAY, Some(at(0, 12, 0)));
    house.until(at(0, 12, 10));
    assert_eq!(house.h.status(), EXTERNAL);
    for _ in 0..10 {
        house.h.ctl.override_next("FE", Override::Mute);
    }
    house.command(Command::Resume);
    house.until_it(15_000, |house| {
        house.closed().contains(&Gate::HeartbeatUnavailable)
    });
    house.h.ctl.clear_overrides();
    house.stays_asleep(600_000);
    assert_eq!(house.h.status(), EXTERNAL);
}

#[test]
fn scenario_mode_scheduled_chosen_no_answer() {
    let mut house = House::with_schedule(
        stopped_car(),
        Mode::Normal,
        night(),
        NIGHT,
        Some(at(0, 19, 0)),
    );
    house.until(at(0, 19, 10));
    let start = house.h.now;
    house.start_unanswered(Command::Resume);
    house.command(Command::SetMode(Mode::Scheduled));
    house.run(1_000);
    assert_eq!(house.closed(), []);
    house.until_it(15_000, |house| house.closed() == [Gate::Schedule]);
    assert!(house.h.now - start <= 15_500);
    assert_eq!(house.h.status(), EXTERNAL);
    house.h.ctl.clear_overrides();
    next_slot_starts_nothing(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
}

/// A charge that the sun starts at noon, on an external stop that a resume ends, and the user who
/// takes the sun away before the start is read: another mode, or the sun option.
fn sun_taken_away_during_a_start(option: bool, answered: bool) -> House {
    let (mode, schedule) = match option {
        true => (Mode::Scheduled, or_sun(night())),
        false => (Mode::Solar, night()),
    };
    let mut house = House::with_schedule(stopped_car(), mode, schedule, DAY, Some(at(0, 12, 0)));
    house.until(at(0, 12, 10));
    assert_eq!(house.h.status(), EXTERNAL);
    if answered {
        // The answer comes, the state does not.
        house.h.ctl.at_events = false;
        house.h.ctl.override_next("GS", Override::Mute);
        let from = house.h.sent.len();
        house.command(Command::Resume);
        assert_eq!(house.h.count(from, "FE"), 1);
    } else {
        house.start_unanswered(Command::Resume);
    }
    if option {
        house.h.set_schedule(night());
    } else {
        house.command(Command::SetMode(Mode::Scheduled));
    }
    assert_eq!(house.closed(), [], "the start is not over");
    assert!(house.cap() >= 6_000, "the sun decides until then");
    house
}

fn read_then_paused_by_nova(option: bool) {
    let mut house = sun_taken_away_during_a_start(option, true);
    let (from, reads) = (house.h.sent.len(), house.h.active_read_ms.len());
    house.until_it(15_000, |house| house.h.count(from, "FS") > 0);
    assert!(house.h.active_read_ms.len() > reads);
    house.run(5_000);
    assert_eq!(house.h.status(), WAITS);
    next_slot_starts(&mut house);
}

#[test]
fn scenario_mode_scheduled_chosen_during_a_start_by_the_sun() {
    read_then_paused_by_nova(false);
}

#[test]
fn scenario_sun_option_turned_off_during_a_start() {
    read_then_paused_by_nova(true);
}

#[test]
fn scenario_start_by_the_sun_no_answer() {
    for option in [false, true] {
        let mut house = sun_taken_away_during_a_start(option, false);
        let took = house.until_it(15_500, |house| house.closed() == [Gate::Schedule]);
        assert!(took >= 14_000, "{took}");
        assert_eq!(house.h.status(), EXTERNAL);
        house.h.ctl.clear_overrides();
        next_slot_starts_nothing(&mut house);
        assert_eq!(house.h.status(), EXTERNAL);
    }
}

/// The installer turns solar charging off: no solar cap is left to hold a start at.
#[test]
fn solar_charging_disabled_during_a_start_does_not_wait() {
    let mut house = House::with_schedule(
        stopped_car(),
        Mode::Scheduled,
        or_sun(night()),
        DAY,
        Some(at(0, 12, 0)),
    );
    house.until(at(0, 12, 10));
    house.start_unanswered(Command::Resume);
    house.settings().enabled = false;
    house.run(1_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (EXTERNAL, vec![Gate::Schedule])
    );
}

/// The same, with the `$FE` answered and the state not read yet: the reading after the `$FS` decides.
/// It shows a controller that was never seen awake, so an external stop, whatever paused it before.
#[test]
fn solar_charging_disabled_after_the_answer_of_a_start() {
    for ctl in [stopped_car(), car()] {
        let start = Some(at(0, 12, 0));
        let mut house = House::with_schedule(ctl, Mode::Scheduled, or_sun(night()), DAY, start);
        if house.h.status() != EXTERNAL {
            house.command(Command::Pause);
        }
        house.until(at(0, 12, 10));
        house.h.ctl.at_events = false;
        house.h.ctl.override_next("GS", Override::Mute);
        let from = house.h.sent.len();
        house.command(Command::Resume);
        assert_eq!(house.h.count(from, "FE"), 1);
        house.settings().enabled = false;
        house.run(1);
        assert_eq!(house.closed(), [Gate::Schedule]);
        house.run(10_000);
        assert_eq!(house.h.control_frames_from(from).last(), Some(&"FS"));
        assert_eq!((house.h.ctl.state, house.h.status()), (0xFE, EXTERNAL));
        next_slot_starts_nothing(&mut house);
    }
}

/// As before this change: the resume stands, and waits for the sun.
#[test]
fn scenario_cloud_in_mode_solar() {
    let mut house =
        House::with_schedule(stopped_car(), Mode::Solar, night(), DAY, Some(at(0, 12, 0)));
    house.until(at(0, 12, 10));
    house.start_unanswered(Command::Resume);
    house.sun(NIGHT);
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

// ---- Mode Scheduled needs the schedule -----------------------------------------------------------

/// The refusal at the command is in `charger_commands`, the one of the schedule in core 0. The charger
/// reads the schedule before the commands: turned off first, it refuses the mode.
#[test]
fn scenario_both_accepted_at_once() {
    let off = Schedule {
        enabled: false,
        ..or_sun(night())
    };
    for mode in [Mode::Normal, Mode::Solar, Mode::Off] {
        for restored in [false, true] {
            let mut house = House::with_schedule(
                car(),
                Mode::Normal,
                or_sun(night()),
                DAY,
                Some(at(0, 23, 0)),
            );
            house.run(60_000);
            if restored {
                house.h.schedule = off;
                let settings = house.settings_with(Mode::Scheduled);
                house.h.restart_nova(settings);
                house.h.set_wall_clock(at(0, 23, 2));
            } else {
                house.command(Command::SetMode(Mode::Scheduled));
                house.h.set_schedule(off);
            }
            house.run(5_000);
            assert_eq!(house.closed(), [Gate::Schedule]);
            assert_eq!(status(&house), ScheduleStatus::default());
            house.stays_asleep(600_000);
            house.command(Command::SetMode(mode));
            assert!(!house.closed().contains(&Gate::Schedule));
        }
    }
}

// ---- Mode Scheduled charges in the slots ---------------------------------------------------------

#[test]
fn scenario_plugged_in_the_evening() {
    let mut ctl = car();
    ctl.state = 0x01;
    ctl.awake_state = 0x01;
    let mut house = House::with_schedule(ctl, Mode::Scheduled, night(), NIGHT, Some(at(0, 18, 50)));
    house.until(at(0, 19, 0));
    house.plug(true);
    house.run(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    next_slot_starts(&mut house);
}

#[test]
fn scenario_end_of_the_slot() {
    let mut house = charging_at_night();
    house.until(at(1, 5, 59) + 59);
    let from = house.h.sent.len();
    house.until(at(1, 6, 0) + 4);
    assert_eq!(house.h.count(from, "FS"), 1);
    house.until(at(1, 22, 0));
    assert_eq!(house.wakes(from), 0);
    house.starts_once(from, 60_000);
}

#[test]
fn scenario_user_pause_before_the_slot() {
    let mut house = waiting();
    house.until(at(0, 21, 0));
    house.command(Command::Pause);
    next_slot_starts_nothing(&mut house);
    assert_eq!((house.h.status(), house.closed()), (BY_USER, vec![]));
    let from = house.h.sent.len();
    house.command(Command::Resume);
    house.starts_once(from, 5_000);
}

#[test]
fn scenario_load_shedding_in_a_slot() {
    let mut house = charging_at_night();
    shed(&mut house);
    house.sun(HEAVY);
    house.run(60_000);
    assert_eq!(house.h.shedding_cap_ma(), Some(0));
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    let from = house.h.sent.len();
    house.sun(NIGHT);
    house.starts_once(from, 60_000);
}

// ---- The sun may decide outside the slots --------------------------------------------------------

#[test]
fn scenario_sun_by_day_slot_by_night() {
    let mut house = House::scheduled(or_sun(night()), SOME, at(0, 13, 50));
    house.until(at(0, 14, 0));
    assert!(house.is_charging());
    assert_eq!((house.cap(), house.h.ctl.capacity_a), (8_000, 8));
    house.sun(NIGHT);
    house.until(at(0, 14, 10));
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::BelowMinimum])
    );
    next_slot_starts(&mut house);
    // Spec charge-constraints, "Start of a slot".
    assert_eq!((house.h.solar_cap_ma(), house.h.ctl.capacity_a), (None, 32));
}

/// Spec charge-constraints, "Start of a slot": with a charge that runs on the sun.
#[test]
fn a_slot_that_starts_takes_the_solar_cap_away_at_once() {
    let mut house = House::scheduled(or_sun(afternoon()), SOME, at(0, 11, 50));
    house.until(at(0, 11, 59) + 59);
    assert_eq!(house.cap(), 8_000);
    let from = house.h.sent.len();
    house.until_it(2_500, |house| house.h.solar_cap_ma().is_none());
    house.run(2_000);
    assert_eq!(house.h.ctl.capacity_a, 32);
    assert_eq!(house.h.count(from, "FS") + house.wakes(from), 0);
}

/// 16 A, 11 kW: the goal is reached some 16 minutes after noon.
fn goal_in_a_slot(sun: Sun) -> House {
    let goal = or_sun(up_to(afternoon(), 3_000));
    let mut house = House::scheduled(goal, NIGHT, at(0, 12, 0));
    house.command(Command::SetPermanentLimit { limit_ma: 16_000 });
    house.until(at(0, 12, 10));
    assert_eq!((house.is_charging(), house.h.ctl.capacity_a), (true, 16));
    house.sun(sun);
    house.until_it(600_000, |house| house.session_wh() >= 2_998);
    house
}

#[test]
fn scenario_goal_reached_in_a_slot_with_sun() {
    let mut house = goal_in_a_slot(SOME);
    let from = house.h.sent.len();
    house.until_it(5_000, |house| status(house).goal_reached);
    assert_eq!((house.closed(), house.cap()), (vec![], 8_000));
    house.run(120_000);
    assert_eq!((house.is_charging(), house.h.ctl.capacity_a), (true, 8));
    assert_eq!(house.h.count(from, "FS"), 0);

    house.sun(NIGHT);
    house.run(200_000);
    assert_eq!(
        (house.is_charging(), house.cap()),
        (true, 6_000),
        "the hold"
    );
    house.run(150_000);
    assert_eq!(house.h.status(), WAITS);
    house.stays_asleep(5 * HOUR_MS);
}

#[test]
fn scenario_goal_reached_in_a_slot_without_sun() {
    let mut house = goal_in_a_slot(NIGHT);
    let from = house.h.sent.len();
    house.until_it(5_000, |house| status(house).goal_reached);
    assert_eq!(house.cap(), 0, "in the same turn");
    house.run(1_000);
    assert_eq!(house.h.count(from, "FS"), 1);
    house.stays_asleep(5 * HOUR_MS);
}

#[test]
fn scenario_solar_charging_turned_off() {
    let mut house = House::scheduled(or_sun(night()), DAY, at(0, 14, 0));
    house.until(at(0, 14, 10));
    assert!(house.is_charging());
    house.settings().enabled = false;
    house.run(5_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    next_slot_starts(&mut house);
}

// ---- solar-divert: a charge handed over by the clock needs sun at once ---------------------------

#[test]
fn scenario_slot_ends_at_night() {
    let mut house = House::scheduled(or_sun(night()), NIGHT, at(1, 5, 50));
    house.until(at(1, 5, 59) + 59);
    assert!(house.is_charging());
    let from = house.h.sent.len();
    house.until(at(1, 6, 0) + 4);
    assert_eq!((house.h.count(from, "FS"), house.cap()), (1, 0));
}

#[test]
fn scenario_no_recent_reading() {
    for silence in [Sun::Silent, Sun::Bad] {
        let mut house = House::scheduled(or_sun(afternoon()), DAY, at(0, 15, 0));
        house.until(at(0, 15, 50));
        house.sun(silence);
        house.until(at(0, 15, 59) + 59);
        assert!(house.is_charging());
        house.until(at(0, 16, 0) + 4);
        assert_eq!(house.cap(), 0);
        assert_eq!(house.h.status(), WAITS);
    }
}

/// In full sun the end of a slot stops nothing, and raises nothing.
#[test]
fn a_slot_that_ends_in_the_sun_hands_the_charge_over() {
    let mut house = House::scheduled(or_sun(afternoon()), DAY, at(0, 15, 0));
    house.command(Command::SetPermanentLimit { limit_ma: 10_000 });
    house.until(at(0, 15, 59) + 59);
    let from = house.h.sent.len();
    house.until(at(0, 16, 10));
    assert_eq!((house.is_charging(), house.h.ctl.capacity_a), (true, 10));
    assert_eq!(house.h.count(from, "FS") + house.wakes(from), 0);
    assert!(house.cap() >= 10_000);
}

// ---- solar-divert: the sun rules hold wherever the sun decides -----------------------------------

/// 8 A, then a cloud: 6 A for the hold of 5 minutes, then a pause.
fn a_cloud_is_held(house: &mut House) {
    assert_eq!((house.is_charging(), house.cap()), (true, 8_000));
    house.sun(NIGHT);
    house.run(290_000);
    assert_eq!((house.is_charging(), house.cap()), (true, 6_000));
    house.run(30_000);
    assert_eq!((house.h.status(), house.cap()), (WAITS, 0));
}

#[test]
fn scenario_cloud_outside_the_slots() {
    let mut house = House::scheduled(or_sun(night()), SOME, at(0, 13, 50));
    house.until(at(0, 14, 0));
    a_cloud_is_held(&mut house);
}

/// Spec charge-constraints, "Start of a slot with the goal reached", too.
#[test]
fn scenario_goal_reached_by_the_sun_before_the_slot() {
    let goal = or_sun(up_to(afternoon(), 3_000));
    let mut house = House::scheduled(goal, SOME, at(0, 11, 0));
    house.until(at(0, 11, 59));
    assert!(status(&house).goal_reached, "{}", house.session_wh());
    let from = house.h.sent.len();
    house.until(at(0, 13, 0));
    assert_eq!(status(&house).in_slot, Some(true));
    let changes = |body: &&str| matches!(*body, "FS" | "FE" | "SB") || body.starts_with("SC");
    let frames = house.h.control_frames_from(from);
    assert_eq!(
        frames.iter().filter(|b| changes(b)).count(),
        0,
        "{frames:?}"
    );
    a_cloud_is_held(&mut house);
    house.stays_asleep(HOUR_MS);
}

// ---- A goal ends what the slots add --------------------------------------------------------------

#[test]
fn scenario_sunny_day_before_the_slot() {
    let goal = or_sun(up_to(night(), 15_000));
    let mut house = House::scheduled(goal, DAY, at(0, 14, 0));
    house.until_it(2 * HOUR_MS, |house| house.session_wh() >= 9_000);
    house.sun(NIGHT);
    house.until(at(0, 21, 59));
    let before = house.session_wh();
    assert!((9_000..9_600).contains(&before), "{before}");
    next_slot_starts(&mut house);
    house.until_it(HOUR_MS, |house| house.h.status() == WAITS);
    let total = house.session_wh();
    assert!((15_000..=15_030).contains(&total), "{total}");
    house.stays_asleep(10 * HOUR_MS);
}

#[test]
fn scenario_goal_already_reached() {
    let goal = or_sun(up_to(night(), 1_000));
    let mut house = House::scheduled(goal, DAY, at(0, 14, 0));
    house.until(at(0, 14, 30));
    assert!(status(&house).goal_reached && house.is_charging());
    house.sun(NIGHT);
    house.run(400_000);
    next_slot_starts_nothing(&mut house);
    assert_eq!(status(&house).in_slot, Some(true));
    // The sun goes on inside the slot.
    let from = house.h.sent.len();
    house.sun(DAY);
    house.starts_once(from, 110_000);
}

/// The goal reached in the slot of [`night`], asleep for a minute.
fn goal_reached(goal_wh: u32) -> House {
    let mut house = House::scheduled(up_to(night(), goal_wh), NIGHT, at(0, 22, 0));
    house.until_it(3 * HOUR_MS, |house| status(house).goal_reached);
    house.run(60_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    house
}

#[test]
fn scenario_goal_raised() {
    let mut house = goal_reached(1_500);
    let from = house.h.sent.len();
    house.h.set_schedule(up_to(night(), 2_000));
    house.starts_once(from, 60_000);
    house.until_it(HOUR_MS, |house| house.h.status() == WAITS);
    assert!((2_000..=2_030).contains(&house.session_wh()));
}

/// Another car, whose own session gives it the whole goal.
fn charges_to_its_own_goal(house: &mut House, goal_wh: i128) {
    house.until_it(START_MS, House::is_charging);
    assert!(house.session_wh() < 100, "a session of its own");
    house.until_it(HOUR_MS, |house| house.h.status() == WAITS);
    let total = house.session_wh();
    assert!((goal_wh..=goal_wh + 30).contains(&total), "{total}");
}

fn swap(house: &mut House) {
    house.plug(false);
    house.run(150_000);
    house.plug(true);
}

#[test]
fn scenario_next_car() {
    let mut house = goal_reached(1_500);
    swap(&mut house);
    charges_to_its_own_goal(&mut house, 1_500);
}

#[test]
fn scenario_next_car_after_a_power_cut() {
    let mut house = goal_reached(1_500);
    house.power_cut_until(at(1, 7, 0), 0);
    house.run(120_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    assert!(!house.h.ctl.boot_locked, "released during the wait");
    house.until(at(1, 8, 0));
    swap(&mut house);
    house.until(at(1, 21, 59) + 50);
    charges_to_its_own_goal(&mut house, 1_500);
}

/// The goal is reached and stored, a power cut restarts both, and load shedding at 0 mA keeps the boot
/// lock while the car is swapped for another; then the shedding ends, in the slot.
fn swapped_behind_the_lock() -> House {
    let mut house = goal_reached(1_500);
    shed(&mut house);
    house.sun(HEAVY);
    house.power_cut_until(at(0, 23, 0), 0);
    house.run(60_000);
    swap(&mut house);
    house.run(60_000);
    assert!(house.h.ctl.boot_locked && house.closed().contains(&Gate::BelowMinimum));
    house.sun(NIGHT);
    house
}

#[test]
fn scenario_car_swapped_behind_the_boot_lock() {
    let mut house = swapped_behind_the_lock();
    let from = house.h.sent.len();
    house.run(HOUR_MS);
    assert_eq!(house.h.count(from, "FE"), 0);
    assert!(status(&house).goal_reached);
    house.command(Command::Boost { duration_s: None });
    house.starts_once(from, 5_000);
}

#[test]
fn scenario_departure_seen_after_the_lock() {
    let mut house = swapped_behind_the_lock();
    house.run(120_000);
    assert!(!house.h.ctl.boot_locked);
    swap(&mut house);
    charges_to_its_own_goal(&mut house, 1_500);
}

#[test]
fn scenario_power_cut_before_the_count_is_saved() {
    let mut house = goal_reached(15_000);
    // A minute after the goal: the copy is as old as it may be, so some of the count is lost.
    house.power_cut_until(at(0, 23, 30), METER_AGE_MS);
    let stored = house.session_wh();
    assert!((13_000..15_000).contains(&stored), "{stored}");
    house.until_it(START_MS, House::is_charging);
    house.until_it(HOUR_MS, |house| house.h.status() == WAITS);
    let total = house.session_wh();
    assert!((15_000..=15_030).contains(&total), "{total}");
}

#[test]
fn scenario_power_cut_after_the_count_is_saved() {
    let mut house = goal_reached(1_500);
    let from = house.h.sent.len();
    house.power_cut_until(at(0, 23, 0), 0);
    house.run(HOUR_MS);
    assert_eq!(house.h.count(from, "FE"), 0);
    assert_eq!(
        (status(&house).goal_reached, status(&house).in_slot),
        (true, Some(true))
    );
}

#[test]
fn scenario_power_cut_with_a_session_limit_reached_too() {
    let mut house = House::scheduled(up_to(night(), 15_000), NIGHT, at(0, 22, 0));
    house.command(Command::SetSessionLimit(LimitValue::EnergyWh(10_000)));
    house.until_it(HOUR_MS, |house| house.closed() == [Gate::SessionLimit]);
    house.run(60_000);
    let from = house.h.sent.len();
    house.power_cut_until(at(0, 23, 30), METER_AGE_MS);
    house.run(HOUR_MS);
    assert_eq!(house.h.count(from, "FE"), 0);
    assert_eq!(house.closed(), [Gate::SessionLimit]);
}

// ---- Without a known time Nova is outside the slots ----------------------------------------------

#[test]
fn scenario_power_cut_at_night_without_internet() {
    for sun in [false, true] {
        let schedule = if sun { or_sun(night()) } else { night() };
        let mut house = House::scheduled(schedule, NIGHT, at(1, 1, 0));
        house.power_cut(HOUR_MS, 0, 0);
        house.run(HOUR_MS);
        assert_eq!(house.h.status(), WAITS);
        assert_eq!(
            status(&house),
            ScheduleStatus::default(),
            "the time is unknown"
        );
        let from = house.h.sent.len();
        house.h.set_wall_clock(at(1, 3, 0));
        assert_eq!(status(&house).in_slot, Some(true));
        house.starts_once(from, 60_000);
    }
}

/// The sun option and Boost work without the time.
#[test]
fn without_the_time_the_sun_decides_and_the_schedule_alone_waits() {
    for sun in [false, true] {
        let schedule = if sun { or_sun(night()) } else { night() };
        let mut house = House::with_schedule(car(), Mode::Scheduled, schedule, DAY, None);
        house.run(300_000);
        assert_eq!(house.is_charging(), sun);
        assert_eq!(house.closed().is_empty(), sun);
    }
}

#[test]
fn scenario_internet_lost_later() {
    // One sample, then a week.
    let mut house = House::scheduled(schedule(&[slot((22, 0), (22, 30))]), NIGHT, at(0, 21, 50));
    house.period_ms = 600_000;
    for day in [0, 6] {
        house.skip_until(at(day, 21, 55));
        house.until(at(day, 22, 5));
        assert!(house.is_charging(), "day {day}");
        house.until(at(day, 22, 31));
        assert_eq!(house.h.status(), WAITS, "day {day}");
    }
}

// ---- A resume while waiting for the schedule is accepted -----------------------------------------

#[test]
fn scenario_resume_in_the_evening() {
    for by_press in [false, true] {
        let mut house = waiting();
        house.command(Command::Pause);
        house.until(at(0, 20, 0));
        assert_eq!(house.h.status(), BY_USER);
        if by_press {
            assert_eq!(press(&mut house), ButtonAction::Resumed);
        } else {
            house.command(Command::Resume);
        }
        assert_eq!(house.h.status(), WAITS);
        next_slot_starts(&mut house);
    }
}

#[test]
fn scenario_off_then_scheduled_outside_the_slots() {
    let mut house = stopped();
    house.command(Command::SetMode(Mode::Off));
    house.run(60_000);
    house.command(Command::SetMode(Mode::Scheduled));
    house.run(1_000);
    assert_eq!(house.h.status(), WAITS);
    next_slot_starts(&mut house);
}

/// Without a resume, the external stop outlives every slot.
#[test]
fn a_slot_ends_no_external_stop() {
    let mut house = stopped();
    next_slot_starts_nothing(&mut house);
    house.stays_asleep(24 * HOUR_MS);
    assert_eq!(house.h.status(), EXTERNAL);
}

#[test]
fn scenario_another_gate_closed() {
    let mut house = waiting();
    house.command(Command::Pause);
    house.run(60_000);
    house.h.ctl.mute = true;
    house.run(30_000);
    let closed = gates(&[Gate::HeartbeatUnavailable, Gate::Schedule]);
    let refused = house.h.command(Command::Resume);
    let Err(Rejected::GateClosed(why)) = refused else {
        panic!("{refused:?}");
    };
    assert!(closed.iter().all(|gate| why.contains(gate)), "{why:?}");
    house.h.ctl.mute = false;
    house.run(60_000);
    assert_eq!(house.h.status(), BY_USER);
    next_slot_starts_nothing(&mut house);
}

/// Spec charge-schedule, "Load shedding too".
#[test]
fn scenario_load_shedding_too() {
    let mut house = waiting();
    house.command(Command::Pause);
    shed(&mut house);
    // 4 A on three phases are left.
    house.sun(Sun::Spare(-6_240));
    house.run(60_000);
    assert_eq!(house.h.shedding_cap_ma(), Some(4_000));
    let closed = gates(&[Gate::BelowMinimum, Gate::Schedule]);
    let refused = house.h.command(Command::Resume);
    assert_eq!(refused, Err(Rejected::GateClosed(closed)));
    assert_eq!(press(&mut house), ButtonAction::ResumeRefused(closed));
    house.sun(NIGHT);
    next_slot_starts_nothing(&mut house);
    assert_eq!(house.h.status(), BY_USER);
}

// ---- Waiting for the schedule follows the rules of waiting for the sun ---------------------------

#[test]
fn scenario_second_press() {
    let mut house = waiting();
    house.command(Command::Pause);
    house.run(60_000);
    assert_eq!(press(&mut house), ButtonAction::Resumed);
    house.run(60_000);
    assert_eq!(press(&mut house), ButtonAction::Paused);
    assert_eq!(house.h.status(), BY_USER);
    next_slot_starts_nothing(&mut house);
    assert_eq!(house.h.status(), BY_USER);
}

/// Of `charge-control`, "Another gate closes before the sun".
#[test]
fn another_gate_closes_before_the_slot() {
    let mut house = stopped();
    house.command(Command::Resume);
    assert_eq!(house.h.status(), WAITS);
    house.run(60_000);
    house.h.ctl.mute = true;
    house.run(60_000);
    assert!(house.closed().contains(&Gate::HeartbeatUnavailable));
    house.h.ctl.mute = false;
    house.run(60_000);
    assert_eq!(house.h.status(), WAITS);
    next_slot_starts(&mut house);
}

/// Of `charge-control`, "Stop after the resume": awake, then asleep before Nova's next `$FS`.
#[test]
fn a_stop_at_the_charger_after_the_resume_outlives_the_slot() {
    let mut house = waiting();
    house.command(Command::Pause);
    house.command(Command::Resume);
    house.run(60_000);
    let awake = house.h.ctl.wake_by_itself(house.h.now);
    let asleep = house.h.ctl.sleep_by_itself(house.h.now, Cause::Own);
    house.h.ch.handle_bytes(house.h.now, &awake);
    house.h.inject(&asleep);
    house.run(1_000);
    assert_eq!(house.h.status(), EXTERNAL);
    next_slot_starts_nothing(&mut house);
    assert_eq!(house.h.status(), EXTERNAL);
}

/// Of `charge-control`, "Another gate closes after `$FE`": in the slot, long before its end.
#[test]
fn another_gate_closes_after_fe_in_a_slot() {
    let mut house = stopped_at_the_end_of_a_slot();
    house.until(at(0, 22, 30));
    assert_eq!(house.h.status(), EXTERNAL);
    let from = house.h.sent.len();
    house.h.ctl.at_events = false;
    house.h.ctl.override_next("FE", Override::Mute);
    house.command(Command::Resume);
    assert_eq!(house.h.count(from, "FE"), 1);
    house.h.ctl.mute = true;
    house.run(20_000);
    assert!(house.closed().contains(&Gate::HeartbeatUnavailable));
    house.h.ctl.mute = false;
    house.stays_asleep(300_000);
    assert_eq!((house.h.status(), house.closed()), (EXTERNAL, vec![]));
}

#[test]
fn scenario_resume_without_sun_outside_the_slots() {
    for sun_first in [true, false] {
        let mut house = House::scheduled(or_sun(night()), DAY, at(0, 18, 0));
        house.until(at(0, 18, 10));
        assert!(house.is_charging());
        house.command(Command::Pause);
        house.sun(NIGHT);
        house.until(at(0, 19, 0));
        assert_eq!(house.h.status(), BY_USER);
        house.command(Command::Resume);
        house.stays_asleep(HOUR_MS);
        assert_eq!(house.h.status(), WAITS);
        if sun_first {
            let from = house.h.sent.len();
            house.sun(DAY);
            house.starts_once(from, 110_000);
        } else {
            next_slot_starts(&mut house);
        }
    }
}

#[test]
fn scenario_nova_restarts_while_waiting() {
    let mut house = House::scheduled(
        schedule(&[slot((8, 0), (19, 0)), slot((22, 0), (6, 0))]),
        NIGHT,
        at(0, 18, 0),
    );
    house.until(at(0, 19, 5));
    assert_eq!(house.h.status(), WAITS);
    assert!(house.h.crash_nova());
    house.h.set_wall_clock(at(0, 19, 5));
    house.stays_asleep(HOUR_MS);
    assert_eq!(house.h.status(), WAITS);
    next_slot_starts(&mut house);
}

// ---- charge-control ------------------------------------------------------------------------------

#[test]
fn scenario_normal_to_scheduled_keeps_an_external_stop() {
    let mut house = House::with_schedule(car(), Mode::Normal, night(), NIGHT, Some(at(0, 23, 0)));
    house.run(60_000);
    house.stop_by_itself();
    for mode in [Mode::Scheduled, Mode::Normal, Mode::Scheduled] {
        house.command(Command::SetMode(mode));
        house.stays_asleep(300_000);
        assert_eq!(house.h.status(), EXTERNAL, "{mode:?}");
    }
}

#[test]
fn scenario_scheduled_ends_a_user_pause() {
    for before in [Mode::Normal, Mode::Solar] {
        for in_slot in [true, false] {
            let hour = if in_slot { 23 } else { 19 };
            let mut house =
                House::with_schedule(car(), before, night(), NIGHT, Some(at(0, hour, 0)));
            house.run(60_000);
            house.command(Command::Pause);
            house.run(60_000);
            assert_eq!(house.h.status(), BY_USER);
            let from = house.h.sent.len();
            house.command(Command::SetMode(Mode::Scheduled));
            house.run(40_000);
            assert_eq!(house.h.count(from, "FE"), usize::from(in_slot));
            if !in_slot {
                assert_eq!(house.h.status(), WAITS);
                next_slot_starts(&mut house);
            }
        }
    }
}

/// An automation may send the mode again and again: only a change ends the pause.
#[test]
fn scenario_scheduled_again_keeps_a_user_pause() {
    let mut house =
        House::with_schedule(car(), Mode::Scheduled, night(), NIGHT, Some(at(0, 23, 0)));
    house.run(60_000);
    house.command(Command::Pause);
    house.run(60_000);
    house.command(Command::SetMode(Mode::Scheduled));
    house.stays_asleep(300_000);
    assert_eq!(house.h.status(), BY_USER);
}

/// Before the slot, the lock is released: an unplug in the afternoon is seen.
#[test]
fn scenario_power_cut_before_a_slot() {
    power_cut_before_a_slot(car());
}

/// Change `m3-restart-without-button`.
#[test]
fn scenario_power_cut_before_a_slot_without_a_button() {
    let mut ctl = car();
    ctl.button = FrontButton::Absent;
    power_cut_before_a_slot(ctl);
}

/// A press may have made the sleep that Nova sees: the lock is kept.
#[test]
fn scenario_button_present_and_not_owned_during_a_wait() {
    let mut ctl = car();
    ctl.button = FrontButton::Kept;
    let mut house = House::with_schedule(ctl, Mode::Scheduled, night(), NIGHT, Some(at(0, 13, 0)));
    house.run(60_000);
    let from = house.h.sent.len();
    house.power_cut_until(at(0, 14, 0), 0);
    house.until(at(0, 21, 59));
    assert_eq!(house.h.count(from, "SB"), 0);
    assert!(house.h.ctl.boot_locked);
    // The resume, at the start of the slot.
    house.until(at(0, 22, 5));
    assert_eq!(house.h.count(from, "SB"), 1);
    assert!(house.is_charging());
}

fn power_cut_before_a_slot(ctl: FakeController) {
    let mut house = House::with_schedule(ctl, Mode::Scheduled, night(), NIGHT, Some(at(0, 13, 0)));
    house.run(60_000);
    let from = house.h.sent.len();
    house.power_cut_until(at(0, 14, 0), 0);
    house.stays_asleep(120_000);
    let wakes: Vec<_> = house.h.control_frames_from(from);
    let order: Vec<_> = wakes
        .iter()
        .filter(|b| matches!(**b, "FS" | "FE" | "SB"))
        .collect();
    assert_eq!(order, [&"FS", &"SB"]);
    assert_eq!(house.h.unlocks.len(), 1);
    house.until(at(0, 15, 0));
    house.plug(false);
    house.run(15_000);
    assert_eq!(house.h.ch.state(house.h.now).energy.presence, Some(false));
    house.plug(true);
    next_slot_starts(&mut house);
}

/// INV4: `$FE` frames, final answers and starts counted apart, the answer of one lost or not.
#[test]
fn a_slot_starts_one_charge_with_one_answered_wake() {
    for lost in [false, true] {
        let mut house = waiting();
        house.until(at(0, 21, 59));
        let from = house.h.sent.len();
        if lost {
            house.h.ctl.override_next("FE", Override::Mute);
        }
        let reads = house.h.active_read_ms.len();
        house.until(at(0, 22, 10));
        let answered = house
            .h
            .run_frames
            .iter()
            .filter(|f| f.sent_idx >= from && f.answered);
        let frames = house.h.count(from, "FE");
        assert_eq!((frames, answered.count()), (1 + usize::from(lost), 1));
        assert!(house.h.active_read_ms.len() > reads && house.is_charging());
        // None within the minimum off time of the last pause.
        house.command(Command::Pause);
        let paused = house.h.now;
        house.run(MIN_OFF_MS);
        assert_eq!(house.h.count(from, "FE"), frames, "since {paused}");
    }
}

// ---- A slot can start after a random delay (change `m3-schedule-random-start`, task 1.3) ---------

/// [`night`] with a random start window.
fn random(window_min: u8) -> Schedule {
    Schedule {
        random_start_min: window_min,
        ..night()
    }
}

/// A charger whose start of that day, 22:00, is delayed by `delay_min` in a window of 30 min.
fn seed_for(day: u64, delay_min: u64) -> u32 {
    let zone = night().zone.unwrap();
    let slots = night().slots;
    (0..10_000)
        .find(|seed| {
            let on = |unix_s| in_force(unix_s, &zone, &slots, 30, *seed);
            let opens = at(day, 22, 0) + delay_min * 60;
            on(opens) && !on(opens - 1)
        })
        .expect("a seed for this delay")
}

/// Mode Scheduled at 18:50 on Monday, with the delay of 17 min.
fn delayed(schedule: Schedule, sun: Sun) -> House {
    delayed_on(0, schedule, sun)
}

/// The same on another day.
fn delayed_on(day: u64, schedule: Schedule, sun: Sun) -> House {
    let cfg = ChargerConfig {
        installer_phases: 3,
        schedule_seed: seed_for(day, 17),
        ..config()
    };
    let start = Some(at(day, 18, 50));
    House::with_schedule_of(cfg, car(), Mode::Scheduled, schedule, sun, start)
}

/// The same, run to 22:05: in the slot, and held back.
fn in_the_delay() -> House {
    let mut house = delayed(random(30), NIGHT);
    house.until(at(0, 22, 5));
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    assert_eq!(status(&house).in_slot, Some(false));
    house
}

/// No start before 22:17:00, then one before 22:18:00.
fn starts_at_the_end_of_the_delay(house: &mut House) {
    house.until(at(0, 22, 16) + 59);
    let from = house.h.sent.len();
    assert!(!house.is_charging());
    house.run(1_000);
    house.starts_once(from, 60_000);
}

#[test]
fn scenario_delayed_start() {
    let mut house = delayed(random(30), NIGHT);
    let from = house.h.sent.len();
    house.until(at(0, 22, 16) + 59);
    assert_eq!(house.wakes(from), 0);
    starts_at_the_end_of_the_delay(&mut house);
    house.skip_until(at(1, 5, 58));
    let from = house.h.sent.len();
    house.until(at(1, 6, 0) + 4);
    assert_eq!(house.h.count(from, "FS"), 1);
    assert_eq!(house.closed(), [Gate::Schedule]);
}

#[test]
fn scenario_time_shown_before_the_slot() {
    let mut house = delayed(random(30), NIGHT);
    house.until(at(0, 21, 0));
    let shown = status(&house);
    assert_eq!(
        (shown.in_slot, shown.next_minute),
        (Some(false), Some(22 * 60 + 17))
    );
}

/// `local-api` "Waiting for a delayed start" and "During the delay": Tuesday.
#[test]
fn scenario_waiting_for_a_delayed_start_and_during_it() {
    let mut house = delayed_on(1, random(30), NIGHT);
    let shown = |house: &House| {
        let status = status(house);
        (status.in_slot, status.next_minute)
    };
    house.until(at(1, 21, 0));
    assert_eq!(shown(&house), (Some(false), Some(2777)));
    house.until(at(1, 22, 5));
    assert_eq!(shown(&house), (Some(false), Some(2777)));
    house.until(at(1, 22, 17) + 1);
    assert_eq!(shown(&house), (Some(true), Some(3240)));
}

#[test]
fn scenario_boost_during_the_delay() {
    let mut house = in_the_delay();
    let from = house.h.sent.len();
    house.command(Command::Boost { duration_s: None });
    house.starts_once(from, 1_000);
}

#[test]
fn scenario_sun_during_the_delay() {
    let mut house = delayed(or_sun(random(30)), SOME);
    house.until(at(0, 22, 16));
    assert!(house.is_charging());
    assert_eq!(house.h.ctl.capacity_a, 8);
    house.until(at(0, 22, 18));
    assert!(house.is_charging());
    assert_eq!(house.h.ctl.capacity_a, 32);
}

#[test]
fn a_resume_during_the_delay_waits_for_its_end() {
    let mut house = delayed(random(30), NIGHT);
    house.until(at(0, 21, 0));
    house.command(Command::Pause);
    house.until(at(0, 22, 5));
    assert_eq!(house.h.status(), BY_USER);
    house.command(Command::Resume);
    house.run(1_000);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    starts_at_the_end_of_the_delay(&mut house);
}

#[test]
fn a_goal_waits_for_the_end_of_the_delay() {
    let mut house = delayed(up_to(random(30), 2_000), NIGHT);
    house.until(at(0, 22, 5));
    starts_at_the_end_of_the_delay(&mut house);
    house.until(at(0, 22, 30));
    assert!(status(&house).goal_reached);
    assert_eq!(house.closed(), [Gate::Schedule]);
}

#[test]
fn a_clock_correction_and_a_new_plug_in_keep_the_end_of_the_delay() {
    let mut house = in_the_delay();
    let held = |house: &House| {
        assert_eq!(house.closed(), [Gate::Schedule]);
        assert_eq!(status(house).next_minute, Some(22 * 60 + 17));
    };
    for step_s in [120, -120] {
        let now = house.h.unix_now_s().expect("the time");
        house.h.set_wall_clock(now.saturating_add_signed(step_s));
        house.run(1_000);
        held(&house);
    }
    house.plug(false);
    house.run(10_000);
    house.plug(true);
    house.run(10_000);
    held(&house);
    starts_at_the_end_of_the_delay(&mut house);
}

#[test]
fn a_restart_during_the_delay_keeps_its_end() {
    let mut house = in_the_delay();
    house.power_cut_until(at(0, 22, 8), METER_AGE_MS);
    house.run(10_000);
    assert_eq!(status(&house).next_minute, Some(22 * 60 + 17));
    starts_at_the_end_of_the_delay(&mut house);
}

#[test]
fn a_window_added_during_a_charge_pauses_until_the_end_of_its_delay() {
    let mut house = delayed(random(0), NIGHT);
    house.until(at(0, 22, 5));
    assert!(house.is_charging());
    let from = house.h.sent.len();
    house.h.set_schedule(random(30));
    assert_eq!(house.h.control_frames_from(from).last(), Some(&"FS"));
    assert_eq!(house.closed(), [Gate::Schedule]);
    starts_at_the_end_of_the_delay(&mut house);
}

#[test]
fn a_window_set_to_0_during_the_delay_starts_at_once() {
    let mut house = in_the_delay();
    let from = house.h.sent.len();
    house.h.set_schedule(random(0));
    house.run(1);
    assert_eq!(house.closed(), [], "the slot applies at once");
    // Then the resume of any pause by Nova, with its dwell.
    house.starts_once(from, START_MS);
}

#[test]
fn a_boost_that_ends_during_the_delay_leaves_the_charge_waiting() {
    let mut house = delayed(random(30), NIGHT);
    house.until(at(0, 22, 0));
    house.command(Command::Boost {
        duration_s: Some(BOOST_MIN_S),
    });
    house.until(at(0, 22, 0) + u64::from(BOOST_MIN_S) - 5);
    assert!(house.is_charging());
    house.until(at(0, 22, 0) + u64::from(BOOST_MIN_S) + 5);
    assert_eq!(
        (house.h.status(), house.closed()),
        (WAITS, vec![Gate::Schedule])
    );
    starts_at_the_end_of_the_delay(&mut house);
}
