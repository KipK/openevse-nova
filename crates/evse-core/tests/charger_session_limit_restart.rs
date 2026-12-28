//! The session limit across restarts (change `m2-session-limits`, design D4 and D5, task 1.8): spec
//! `session-limits`, "The limit survives a restart" and the restart scenarios of "Unplugging ends the
//! limit". The oracles of `charger_support` go on through a restart, with the limit and the meter
//! that it finds stored (`charger_support::flash`). L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::flash::{Stored, LIMIT_AGE_MS, METER_AGE_MS};
use charger_support::house::{controller, option_on, House, Sun};
use charger_support::{by_nova, config, EXTERNAL};
use evse_core::charger::{
    ChargeStatus, ChargerConfig, Command, LimitValue, Mode, PauseCause, SessionLimit,
    SessionLimitView, MIN_OFF_MS,
};
use evse_core::constraints::Gate;
use evse_core::energy::Saved;
use LimitValue::{DurationS, EnergyWh};

const BY_GATE: ChargeStatus = by_nova(PauseCause::Gate);
const HOUR_MS: u64 = 3_600_000;
/// The minimum off time, the readings of a resync and the resume dwell.
const START_MS: u64 = 2 * MIN_OFF_MS + 15_000;

/// 32 A on three phases, 22 kW, the vehicle shown by the EV-connected flag too.
fn house() -> House {
    let mut ctl = controller();
    ctl.ev_flag = true;
    let cfg = ChargerConfig {
        installer_phases: 3,
        ..config()
    };
    let mut house = House::with(cfg, option_on(), Mode::Normal, Sun::Spare(25_000), ctl);
    house.start();
    house.run(60_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    house
}

fn view(house: &House) -> SessionLimitView {
    house.h.ch.session_limit().expect("a session limit")
}

fn reached(house: &House) -> bool {
    house.h.ch.session_limit().is_some_and(|v| v.limit.reached)
}

fn closed(house: &House) -> Vec<Gate> {
    house.h.ch.state(house.h.now).closed.iter().collect()
}

fn rev(house: &House) -> u32 {
    house.h.ch.state(house.h.now).settings_rev
}

fn vehicle(house: &House) -> Option<bool> {
    house.h.ch.state(house.h.now).energy.presence
}

fn run_until(house: &mut House, max_ms: u64, cond: impl Fn(&House) -> bool) {
    let end = house.h.now + max_ms;
    while !cond(house) {
        assert!(house.h.now < end, "not within {max_ms} ms");
        house.run(500);
    }
}

/// Asleep since a limit was reached, a minute ago.
fn stopped_by_the_limit() -> House {
    let mut house = house();
    house.command(Command::SetSessionLimit(EnergyWh(1_000)));
    run_until(&mut house, 240_000, reached);
    house.stays_asleep(60_000);
    assert_eq!(house.h.status(), BY_GATE);
    house
}

/// Nova alone restarts, planned or not: the hand-over note says what the pause was.
fn restart_nova(house: &mut House) {
    house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
    assert!(house.h.crash_nova());
}

/// A house whose Nova starts from `stored`, both powered on now.
fn powered_on(stored: Stored, there: bool) -> House {
    let mut house = house();
    house.h.ctl.awake_state = if there { 0x03 } else { 0x01 };
    let settings = house.h.ch.settings();
    let _lost = house.h.ctl.boot(house.h.now, false);
    house.h.stored = stored;
    house.h.restart_nova(settings);
    house
}

fn saved(session_wh: u64, session_open: bool) -> Saved {
    Saved {
        total_mwh: 50_000_000,
        session_mwh: session_wh * 1_000,
        session_time_s: 1_800,
        session_open,
        importable: false,
        session_started_at_s: 0,
    }
}

fn limit(value: LimitValue, from: u32, reached: bool) -> Option<SessionLimit> {
    Some(SessionLimit {
        value,
        from,
        reached,
    })
}

/// Unplugged already: the pause ends by itself, and the next car charges without a limit.
fn next_car_charges(house: &mut House) {
    assert_eq!(house.h.ch.session_limit(), None);
    run_until(house, START_MS, |house| house.h.ctl.state == 0x01);
    house.run(60_000);
    house.plug(true);
    house.run(1_000);
    assert_eq!(house.h.status(), ChargeStatus::Charging);
    assert_eq!(house.h.ch.session_limit(), None);
}

// ---- The limit survives a restart ----------------------------------------------------------------

#[test]
fn scenario_power_cut_during_the_limit() {
    // The oldest copy was made from a reading that was up to a second old.
    for (meter_age, limit_age) in [(0, 0), (METER_AGE_MS - 1_000, LIMIT_AGE_MS)] {
        let mut house = house();
        house.command(Command::SetSessionLimit(DurationS(7_200)));
        run_until(&mut house, 5_500_000, |house| view(house).used == 5_400);
        house.power_cut(HOUR_MS, meter_age, limit_age);
        let used = view(&house).used;
        assert!((5_100..=5_400).contains(&used), "{used}");
        assert_eq!(rev(&house), 0);
        house.run(MIN_OFF_MS - 1_000);
        assert_eq!(view(&house).used, used, "not charging");
        run_until(&mut house, START_MS, |house| {
            house.h.status() == ChargeStatus::Charging
        });
        let from = house.h.now;
        run_until(&mut house, 2_200_000, reached);
        let more_s = (house.h.now - from) / 1_000;
        assert!(more_s.abs_diff(u64::from(7_200 - used)) <= 3, "{more_s}");
    }
}

/// Nova alone restarts, with its hand-over note or without: no `$FE` and no run target, by the
/// oracles too.
#[test]
fn scenario_restart_after_the_limit_was_reached() {
    for handed_over in [true, false] {
        let mut house = stopped_by_the_limit();
        if handed_over {
            restart_nova(&mut house);
        } else {
            house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
            let settings = house.h.ch.settings();
            house.h.restart_nova(settings);
        }
        house.stays_asleep(HOUR_MS);
        assert_eq!(closed(&house), [Gate::SessionLimit]);
        let status = if handed_over { BY_GATE } else { EXTERNAL };
        assert_eq!(house.h.status(), status);
        assert_eq!(vehicle(&house), Some(true));
    }
}

/// Reached and stored, but the controller charges: its `$FS` was lost, or it woke meanwhile.
#[test]
fn a_restored_reached_limit_stops_a_charge_at_the_first_turn() {
    for mode in [Mode::Normal, Mode::Solar] {
        let mut house = house();
        let from = house.h.sent.len();
        house.h.stored = Stored {
            // A meter behind the start of a limit already reached changes nothing.
            meter: saved(500, true),
            limit: limit(EnergyWh(5_000), 1_000, true),
        };
        let settings = evse_core::charger::UserSettings {
            mode,
            ..house.h.ch.settings()
        };
        house.h.restart_nova(settings);
        assert!(closed(&house).contains(&Gate::SessionLimit));
        house.run(5_000);
        assert_eq!(house.h.ctl.state, 0xFE);
        assert_eq!(house.h.control_frames_from(from).first(), Some(&"FS"));
        house.stays_asleep(300_000);
        assert_eq!((rev(&house), view(&house).limit.from), (0, 1_000));
    }
}

#[test]
fn scenario_saved_meter_behind_the_limit() {
    // Behind, reset by the installer, unreadable.
    for (meter, restored_wh) in [
        (saved(7_000, true), 7_000),
        (saved(0, true), 0),
        (Saved::FRESH, 0),
    ] {
        let stored = Stored {
            meter,
            limit: limit(EnergyWh(10_000), 8_000, false),
        };
        let mut house = powered_on(stored, true);
        house.run(START_MS);
        assert_eq!(house.h.status(), ChargeStatus::Charging, "{meter:?}");
        assert_eq!(view(&house).limit.from, restored_wh);
        assert_eq!(rev(&house), 1, "stored once");
        // 10,000 Wh at 22 kW last 1,630 s.
        let used = view(&house).used;
        assert!(used < 500, "{used}");
        let begun = house.h.now;
        run_until(&mut house, 2_000_000, reached);
        assert!(house.h.now - begun > 1_500_000);

        // The next start finds that limit, with the same meter: nothing changes any more.
        let stored = Stored {
            meter: saved(restored_wh.into(), true),
            limit: limit(EnergyWh(10_000), restored_wh, false),
        };
        let mut house = powered_on(stored, true);
        house.run(START_MS);
        assert_eq!(
            (rev(&house), view(&house).limit),
            (0, stored.limit.unwrap())
        );
    }
}

// ---- Unplugging ends the limit, with a restart ---------------------------------------------------

/// Cut before or after its unplug was saved: the meter is as old as it may be, or not.
#[test]
fn scenario_unplugged_during_a_power_cut() {
    for meter in [saved(1_000, true), saved(1_000, false)] {
        let stored = Stored {
            meter,
            limit: limit(EnergyWh(1_000), 0, true),
        };
        let mut house = powered_on(stored, false);
        // The boot-locked controller says nothing of the car.
        run_until(&mut house, START_MS, |house| !house.h.unlocks.is_empty());
        let gs = |house: &House| house.h.count(house.h.unlocks[0], "GS");
        while house.h.ch.session_limit().is_some() {
            assert!(gs(&house) <= 1, "still there after two readings");
            assert!(reached(&house));
            house.stays_asleep(100);
        }
        // The `$AT` of the release was the first reading.
        assert_eq!(gs(&house), 1);
        next_car_charges(&mut house);
    }
}

#[test]
fn scenario_unplugged_after_a_power_cut() {
    let mut house = stopped_by_the_limit();
    house.power_cut(HOUR_MS, METER_AGE_MS, 0);
    house.stays_asleep(HOUR_MS);
    assert_eq!((vehicle(&house), reached(&house)), (Some(true), true));
    house.plug(false);
    run_until(&mut house, 15_000, |house| vehicle(house) == Some(false));
    next_car_charges(&mut house);
}

#[test]
fn scenario_waiting_for_the_car_across_a_restart() {
    for power_cut in [false, true] {
        let mut house = house();
        house.run(300_000);
        house.plug(false);
        house.run(60_000);
        house.command(Command::SetSessionLimit(EnergyWh(10_000)));
        house.run(60_000);
        if power_cut {
            house.power_cut(HOUR_MS, 0, 0);
        } else {
            house.h.stored = house.h.flash.stored(house.h.now, 0, 0);
            assert!(!house.h.crash_nova());
        }
        house.run(HOUR_MS);
        assert_eq!((vehicle(&house), view(&house).used), (Some(false), 0));
        house.plug(true);
        house.run(1);
        assert_eq!((vehicle(&house), view(&house).used), (Some(true), 0));
        house.run(100_000);
        // 22 kW.
        assert!(
            (550..=620).contains(&view(&house).used),
            "{:?}",
            view(&house)
        );
        assert_eq!(rev(&house), 0);
    }
}

/// The whole table of design D4: the limit after the first presence known since the start.
#[test]
fn who_saw_the_car_leave() {
    let before_a_plug_in = limit(EnergyWh(10_000), 0, false);
    let counting = limit(EnergyWh(10_000), 2_000, false);
    let at_its_end = limit(EnergyWh(10_000), 0, true);
    for stored_limit in [before_a_plug_in, counting, at_its_end] {
        for session_open in [false, true] {
            for there in [false, true] {
                let stored = Stored {
                    meter: saved(6_000, session_open),
                    limit: stored_limit,
                };
                let mut house = powered_on(stored, there);
                run_until(&mut house, START_MS, |house| vehicle(house).is_some());
                assert_eq!(vehicle(&house), Some(there));
                let waits = !session_open && stored_limit == before_a_plug_in;
                let kept = house.h.ch.session_limit();
                assert_eq!(kept.is_some(), there || waits, "{stored:?}, {there}");
                let Some(kept) = kept else { continue };
                assert_eq!(kept.limit.reached, stored_limit == at_its_end);
                if !session_open && !kept.limit.reached {
                    assert_eq!((kept.limit.from, kept.used), (0, 0));
                }
            }
        }
    }
}

// ---- Hand-over ------------------------------------------------------------------------------------

/// After an ordinary `$FS`, and after the release of the boot lock.
#[test]
fn the_pause_of_a_reached_limit_is_handed_over() {
    for reboot in [false, true] {
        let mut house = stopped_by_the_limit();
        if reboot {
            house.reboot();
            house.stays_asleep(20_000);
            assert!(!house.h.ctl.boot_locked);
        }
        assert!(house.h.ch.own_pause_to_hand_over());
        restart_nova(&mut house);
        house.stays_asleep(HOUR_MS);
        assert_eq!(house.h.status(), BY_GATE);
        // It is Nova's pause: the unplug ends it without a resume.
        house.plug(false);
        run_until(&mut house, 15_000, |house| vehicle(house) == Some(false));
        next_car_charges(&mut house);
    }
}
