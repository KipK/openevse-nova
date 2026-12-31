//! The overrun signal on the whole charger (change `m5-overrun-signal`, task 2.5), against the fake
//! controller: the frames, the resume rules, and everything else that can hold a charge or start
//! one. The caps turn by turn are in `shedding_overrun.rs`. L1.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use charger_support::house::{House, Sun};
use charger_support::week::{
    at, car, next_slot_starts, night, plug, presence, DAY, HEAVY, HOUR_MS, NIGHT, WAITS,
};
use charger_support::{config, normal, ChargerHarness, Grid, Sent, BY_USER};
use evse_core::charger::{
    ChargeStatus, Command, Mode, Rejected, TapEffect, DEFAULT_RESUME_DWELL_MS,
};
use evse_core::constraints::{CapSource, Gate, Gates};
use evse_core::measurement::{Quantity, RawReading};
use evse_core::shedding::{Fallback, Settings};
use link_support::{FakeController, FrontButton};

const RESUME: Command = Command::Resume;
const DELAY_MS: u64 = 15_000;
const FILTER_MS: u64 = 60_000;
const DWELL_MS: u64 = DEFAULT_RESUME_DWELL_MS as u64;
/// The refresh delay, and the reading before the silence.
const STALE_MS: u64 = 101_000;
const BOOST: Command = Command::Boost {
    duration_s: Some(7_200),
};
const A: u8 = 3;

fn shedding(power_limit_w: u32) -> Settings {
    Settings {
        enabled: true,
        power_limit_w,
        fallback: Fallback::Min,
        rise_filter_s: 60,
        ..Settings::DISABLED
    }
}

/// Load shedding with room for 32 A on three phases by [`DAY`] and [`NIGHT`], and a signal source.
fn watched(mut house: House) -> House {
    let grid = house.h.grid.as_mut().unwrap();
    grid.settings = shedding(40_000);
    grid.configured |= 1 << Quantity::GridOverrun.index();
    house.run(20_000);
    house
}

fn in_mode(mode: Mode, sun: Sun, unix_s: u64) -> House {
    watched(House::with_schedule(
        car(),
        mode,
        night(),
        sun,
        Some(unix_s),
    ))
}

/// Mode Normal at noon, 32 A for a minute.
fn charging() -> House {
    let mut house = in_mode(Mode::Normal, DAY, at(0, 12, 0));
    house.run(60_000);
    assert_eq!((house.is_charging(), house.h.ctl.capacity_a), (true, 32));
    house
}

fn tell(h: &mut ChargerHarness, on: bool) {
    let reading = RawReading::live(Ok(if on { 1_000 } else { 0 }), h.now);
    h.grid.as_mut().unwrap().readings[Quantity::GridOverrun.index()] = Some(reading);
}

/// A message of the source, and the turn that takes it: its time.
fn signal(house: &mut House, on: bool) -> u64 {
    let now = house.h.now;
    tell(&mut house.h, on);
    house.run(1);
    now
}

/// The signal comes on and the meter dies, until the signal holds the cap at 0.
fn hold(house: &mut House) {
    signal(house, true);
    house.sun(Sun::Silent);
    house.run(STALE_MS);
    assert_eq!(house.h.shedding_cap_ma(), Some(0));
    assert!(house.closed().contains(&Gate::BelowMinimum));
    assert_eq!(house.h.ctl.state, 0xFE);
}

fn paused(mut house: House) -> House {
    hold(&mut house);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    house
}

/// The meter is back, then the signal goes off: its time.
fn release(house: &mut House, sun: Sun) -> u64 {
    house.sun(sun);
    house.run(20_000);
    signal(house, false)
}

/// The only wake since `from` comes at the end of the wait and of the dwell, at 6 A for the rest of
/// the second filter time.
fn resumes(house: &mut House, from: usize, off: u64) {
    house.starts_once(from, 100_000);
    let woken = house.first_wake(from).unwrap();
    let due = off + FILTER_MS + DWELL_MS;
    assert!((due..=due + 1_000).contains(&woken), "{}", woken - off);
    let raised = |s: &&Sent| s.body.starts_with("SC") && s.body != "SC 6 V";
    let raised = house.h.sent[from..].iter().find(raised);
    assert!(raised.is_none_or(|s| s.at_ms >= off + 2 * FILTER_MS));
}

fn below_minimum(others: &[Gate]) -> Rejected {
    let mut gates = Gates::NONE;
    gates.insert(Gate::BelowMinimum);
    others.iter().for_each(|gate| gates.insert(*gate));
    Rejected::GateClosed(gates)
}

fn session(house: &House) -> (u32, i128) {
    let plug_ins = house.h.ch.state(house.h.now).energy.plug_ins;
    (plug_ins, house.session_wh())
}

// ---- The frames ------------------------------------------------------------------------------

/// Every frame of a signal without readings, from the first delay to the full current.
#[test]
fn the_frames_of_a_pause_by_the_signal() {
    let mut house = charging();
    let before = session(&house);
    let from = house.h.sent.len();
    let on = signal(&mut house, true);
    house.sun(Sun::Silent);
    let last_reading = house.h.now - 1;
    house.run(STALE_MS);
    assert_eq!(house.h.control_frames_from(from), ["SC 6 V", "FS"]);
    let sent = |house: &House, body| house.h.sent[house.h.index_of(from, body).unwrap()].at_ms;
    let lowered = sent(&house, "SC 6 V") - on;
    assert!(
        (DELAY_MS..=DELAY_MS + 1_000).contains(&lowered),
        "{lowered}"
    );
    let stopped = sent(&house, "FS") - last_reading;
    assert!((90_000..=91_000).contains(&stopped), "{stopped}");
    let state = house.h.ch.state(house.h.now);
    assert_eq!(
        (state.status, state.binding),
        (WAITS, CapSource::LoadShedding)
    );
    assert!(state.shedding.overrun_signal);

    house.sun(DAY);
    house.stays_asleep(600_000);
    let held = house.h.sent.len();
    let off = signal(&mut house, false);
    resumes(&mut house, held, off);
    house.run(60_000);
    assert_eq!(
        house.h.control_frames_from(held),
        ["SC 6 V", "FE", "SC 32 V"]
    );
    let after = session(&house);
    assert!(after.0 == before.0 && after.1 > before.1, "one session");
}

/// The spec's "Old reading received after the fall to 6 A", to its `$FE`.
#[test]
fn scenario_old_reading_received_after_the_fall_to_6_a() {
    let mut ctl = FakeController::charging_v9();
    ctl.at_events = true;
    let mut h = ChargerHarness::new(config(), normal(32_000), ctl);
    h.grid = Some(Grid::new(shedding(9_000)));
    h.grid.as_mut().unwrap().configured |= 1 << Quantity::GridOverrun.index();
    let read = |h: &mut ChargerHarness, power_w: i32| {
        let reading = RawReading::live(Ok(power_w * 1_000), h.now);
        h.grid.as_mut().unwrap().readings[Quantity::GridPower.index()] = Some(reading);
    };
    let feed = |h: &mut ChargerHarness, power_w: i32, ms: u64| {
        for _ in 0..ms / 5_000 {
            read(h, power_w);
            h.advance(5_000);
        }
    };
    // The car draws what it is told from the turn after.
    let follow = |h: &mut ChargerHarness| {
        h.ctl.gg_ma = Some(i32::from(h.ctl.capacity_a) * 1_000);
    };
    h.start();
    feed(&mut h, 0, 100_000);
    follow(&mut h);
    feed(&mut h, 1_640, 30_000);
    assert_eq!((h.status(), h.ctl.capacity_a), (ChargeStatus::Charging, 32));

    let from = h.sent.len();
    let on = h.now;
    tell(&mut h, true);
    h.advance(DELAY_MS + 1_000);
    follow(&mut h);
    assert_eq!(h.shedding_cap_ma(), Some(6_000));
    h.advance(on + 27_000 - h.now);
    read(&mut h, 10_360);
    // The turn that takes it: the current of the pause counts from the next one.
    h.hand_over_grid();
    h.ch.handle_tick(h.now);
    assert_eq!(h.shedding_cap_ma(), Some(86));
    h.advance(1_000);
    assert_eq!(h.ctl.state, 0xFE);
    h.ctl.gg_ma = Some(0);
    h.advance(on + 30_000 - h.now);
    feed(&mut h, 3_000, 10_000);
    assert_eq!(h.now, on + 40_000);
    assert!(h.shedding_cap_ma().unwrap() <= 86);
    tell(&mut h, false);
    h.advance(1);
    assert_eq!(h.shedding_cap_ma(), Some(6_000));
    while h.shedding_cap_ma() == Some(6_000) {
        read(&mut h, 3_000);
        h.advance(500);
        assert!(h.now < on + 200_000);
    }
    assert!(h.now >= on + 100_000);
    h.advance(20_000);
    let raised = format!("SC {} V", h.ctl.capacity_a);
    let frames = h.control_frames_from(from);
    assert_eq!(frames, ["SC 6 V", "FS", "SC 6 V", "FE", raised.as_str()]);
    // Both the dwell and the minimum off time.
    let sent = |body| h.sent[h.index_of(from, body).unwrap()].at_ms;
    assert!(sent("FE") >= on + 40_000 + DWELL_MS);
}

/// S5: an input that never says on changes no frame, no cap and no status.
#[test]
fn a_signal_that_is_never_on_changes_nothing() {
    let run = |source: Option<bool>| {
        let mut house = charging();
        if source.is_none() {
            let grid = house.h.grid.as_mut().unwrap();
            grid.configured &= !(1 << Quantity::GridOverrun.index());
        }
        let (mut states, from) = (Vec::new(), house.h.sent.len());
        let mut follow = |house: &mut House, ms| {
            for _ in 0..ms / 500 {
                if source == Some(true) {
                    tell(&mut house.h, false);
                }
                house.run(500);
                states.push(house.h.ch.state(house.h.now));
            }
        };
        for sun in [HEAVY, DAY, Sun::Silent, DAY, Sun::Spare(-45_000), DAY] {
            house.sun(sun);
            follow(&mut house, 200_000);
        }
        house.command(Command::Pause);
        follow(&mut house, 100_000);
        house.command(RESUME);
        follow(&mut house, 100_000);
        let frames: Vec<_> = house.h.sent[from..]
            .iter()
            .map(|s| (s.at_ms, s.body.clone()))
            .collect();
        assert!(house.h.count(from, "FE") >= 2, "the run shows something");
        (states, frames)
    };
    let without = run(None);
    assert!(run(Some(false)) == without, "silent");
    assert!(run(Some(true)) == without, "off");
}

// ---- With what else holds a charge -------------------------------------------------------------

#[test]
fn scenario_pause_held_by_something_else() {
    let mut house = paused(charging());
    house.command(Command::Pause);
    release(&mut house, DAY);
    house.stays_asleep(HOUR_MS);
    assert_eq!((house.h.status(), house.closed()), (BY_USER, vec![]));
    let from = house.h.sent.len();
    house.command(RESUME);
    house.starts_once(from, 1_000);
}

/// The signal does not end a user pause, nor the other way round.
#[test]
fn a_user_pause_during_the_signal_leaves_the_signal_its_cap() {
    let mut house = charging();
    signal(&mut house, true);
    house.command(Command::Pause);
    house.run(DELAY_MS + 2_000);
    assert_eq!(house.h.shedding_cap_ma(), Some(6_000));
    house.run(60_000);
    let from = house.h.sent.len();
    house.command(RESUME);
    house.starts_once(from, 1_000);
    assert_eq!(house.h.ctl.capacity_a, 6);
}

#[test]
fn a_boost_waits_for_the_end_of_the_signal() {
    let mut house = in_mode(Mode::Scheduled, NIGHT, at(0, 19, 0));
    let from = house.h.sent.len();
    house.command(BOOST);
    house.starts_once(from, 1_000);
    hold(&mut house);
    assert_eq!(house.h.command(BOOST), Err(below_minimum(&[])));
    house.stays_asleep(300_000);
    let from = house.h.sent.len();
    let off = release(&mut house, NIGHT);
    resumes(&mut house, from, off);
    assert!(house.h.ch.boost().is_some());
}

#[test]
fn a_slot_that_starts_during_the_pause_starts_nothing() {
    let mut house = in_mode(Mode::Scheduled, NIGHT, at(0, 21, 50));
    hold(&mut house);
    assert_eq!(house.closed(), [Gate::BelowMinimum, Gate::Schedule]);
    house.stays_asleep(600_000);
    assert_eq!(house.closed(), [Gate::BelowMinimum]);
    let from = house.h.sent.len();
    let off = release(&mut house, NIGHT);
    resumes(&mut house, from, off);
}

#[test]
fn a_slot_that_ends_during_the_pause_keeps_the_charge_off() {
    let mut house = paused(in_mode(Mode::Scheduled, NIGHT, at(1, 5, 50)));
    house.until(at(1, 6, 1));
    release(&mut house, NIGHT);
    house.stays_asleep(HOUR_MS);
    assert_eq!(house.closed(), [Gate::Schedule]);
}

#[test]
fn a_signal_long_before_the_slot_leaves_it_alone() {
    let mut house = in_mode(Mode::Scheduled, NIGHT, at(0, 19, 0));
    hold(&mut house);
    release(&mut house, NIGHT);
    next_slot_starts(&mut house);
    assert_eq!(house.h.ctl.capacity_a, 32);
}

/// The sun gives 32 A: the signal still takes them away, and the sun starts nothing in its pause.
#[test]
fn the_sun_gives_nothing_against_the_signal() {
    let mut house = in_mode(Mode::Solar, DAY, at(0, 12, 0));
    house.run(200_000);
    assert_eq!((house.is_charging(), house.h.ctl.capacity_a), (true, 32));
    let from = house.h.sent.len();
    signal(&mut house, true);
    house.run(120_000);
    let given = house.cap();
    assert!(given >= 32_000);
    assert_eq!(house.h.ctl.capacity_a, 6);
    house.sun(Sun::Silent);
    house.run(STALE_MS);
    house.sun(DAY);
    house.stays_asleep(300_000);
    assert_eq!(house.cap(), given);
    assert_eq!(house.h.control_frames_from(from), ["SC 6 V", "FS"]);
    let from = house.h.sent.len();
    let off = signal(&mut house, false);
    resumes(&mut house, from, off);
}

/// The user starts it while the signal is on: the charge starts at 6 A, and stays there.
#[test]
fn a_charge_started_while_the_signal_is_on() {
    let mut house = charging();
    house.command(Command::Pause);
    house.run(70_000);
    signal(&mut house, true);
    house.run(60_000);
    let from = house.h.sent.len();
    house.command(RESUME);
    house.starts_once(from, 1_000);
    house.run(600_000);
    assert_eq!(house.h.ctl.capacity_a, 6);
    assert_eq!(house.wakes(from), 1);
    let off = signal(&mut house, false);
    house.until_it(120_000, |house| house.h.ctl.capacity_a > 6);
    assert!(house.h.now >= off + FILTER_MS);
}

// ---- With a start by hand and a badge -----------------------------------------------------------

/// The controller of [`car`] without a car.
fn alone() -> FakeController {
    let mut ctl = car();
    ctl.state = 0x01;
    ctl.awake_state = 0x01;
    ctl
}

fn missing(badge: bool) -> Gate {
    if badge {
        Gate::Rfid
    } else {
        Gate::ManualStart
    }
}

/// No car, and the next one needs a badge, or a start by hand.
fn empty(ctl: FakeController, badge: bool) -> House {
    let house = House::with_schedule(ctl, Mode::Normal, night(), DAY, Some(at(0, 12, 0)));
    let mut house = watched(house);
    if badge {
        house.h.set_access(true, false);
    } else {
        house.h.set_manual_start(true);
    }
    house.run(40_000);
    assert_eq!(presence(&house), Some(false));
    house
}

/// The signal pauses a car that also waits for its start.
fn needing(badge: bool) -> House {
    let mut house = empty(alone(), badge);
    plug(&mut house, true);
    house.run(70_000);
    assert_eq!(house.closed(), [missing(badge)]);
    hold(&mut house);
    assert_eq!(house.closed(), [Gate::BelowMinimum, missing(badge)]);
    house
}

/// A start of the kind asked for.
fn start(house: &mut House, badge: bool) {
    if badge {
        assert_eq!(house.h.tap(A), TapEffect::Started);
    } else {
        house.command(RESUME);
    }
}

/// Accepted, it gives no current, and outlives the signal.
#[test]
fn a_start_or_a_badge_during_the_pause() {
    for badge in [false, true] {
        let mut house = needing(badge);
        let caps = |house: &House| house.h.ch.state(house.h.now).caps;
        let before = caps(&house);
        start(&mut house, badge);
        assert_eq!(house.closed(), [Gate::BelowMinimum], "{badge}");
        assert_eq!(caps(&house), before, "{badge}");
        house.stays_asleep(300_000);
        let from = house.h.sent.len();
        let off = release(&mut house, DAY);
        resumes(&mut house, from, off);
    }
}

/// Without a car it ends after 60 s, during the pause too.
#[test]
fn a_start_or_a_badge_without_a_car_during_the_pause() {
    for badge in [false, true] {
        let mut ctl = alone();
        // Nova then never releases the boot lock in a pause: the absence of a car gets old.
        ctl.button = FrontButton::Kept;
        let mut house = empty(ctl, badge);
        hold(&mut house);
        house.reboot();
        house.run(5_000);
        start(&mut house, badge);
        house.run(59_000);
        assert_eq!(house.closed(), [Gate::BelowMinimum], "{badge}");
        house.run(1_001);
        assert_eq!(house.closed(), [Gate::BelowMinimum, missing(badge)]);
        plug(&mut house, true);
        release(&mut house, DAY);
        house.stays_asleep(300_000);
        assert_eq!(house.closed(), [missing(badge)]);
    }
}

/// No start is missing, or a badge is, which it does not replace.
#[test]
fn a_resume_refused_during_the_pause() {
    let mut without_option = paused(charging());
    let mut given = needing(false);
    start(&mut given, false);
    let mut badge = needing(true);
    let cases = [
        (&mut without_option, below_minimum(&[])),
        (&mut given, below_minimum(&[])),
        (&mut badge, below_minimum(&[Gate::Rfid])),
    ];
    for (house, refused) in cases {
        let before = house.h.ch.state(house.h.now);
        assert_eq!(house.h.command(RESUME), Err(refused));
        assert_eq!(house.h.ch.state(house.h.now), before);
        house.stays_asleep(120_000);
    }
}
