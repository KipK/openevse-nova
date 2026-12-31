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
use link_support::{FakeController, FrontButton, Override};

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

/// One phase, 9 kW, a car at 32 A. Times count from the signal.
struct Supply {
    h: ChargerHarness,
    on: u64,
    from: usize,
}

impl Supply {
    fn on(rise_filter_s: u16) -> Supply {
        let mut ctl = FakeController::charging_v9();
        ctl.at_events = true;
        let mut h = ChargerHarness::new(config(), normal(32_000), ctl);
        let mut grid = Grid::new(Settings {
            rise_filter_s,
            // A silence is seen before the second delay.
            refresh_delay_s: 10,
            ..shedding(9_000)
        });
        grid.configured |= 1 << Quantity::GridOverrun.index();
        h.grid = Some(grid);
        h.start();
        let (on, from) = (h.now, 0);
        let mut supply = Supply { h, on, from };
        // Then the start of the car has left the windows of the shedder.
        supply.feed(100_000, -5_000);
        supply.feed(200_000, 500);
        assert_eq!(supply.h.status(), ChargeStatus::Charging);
        assert_eq!(supply.h.ctl.capacity_a, 32);
        supply.from = supply.h.sent.len();
        supply.on = supply.h.now;
        tell(&mut supply.h, true);
        supply
    }

    fn at(&self) -> u64 {
        self.h.now - self.on
    }

    /// The car draws what it was told at the end of the turn before.
    fn advance(&mut self, ms: u64) {
        let end = self.h.now + ms;
        while self.h.now < end {
            let relay = self.h.ctl.state == 0x03;
            let car_a = if relay { self.h.ctl.capacity_a } else { 0 };
            self.h.ctl.gg_ma = Some(i32::from(car_a) * 1_000);
            self.h.advance((end - self.h.now).min(250));
        }
    }

    fn read(&mut self, power_w: i32) {
        let reading = RawReading::live(Ok(power_w * 1_000), self.h.now);
        self.h.grid.as_mut().unwrap().readings[Quantity::GridPower.index()] = Some(reading);
    }

    /// To `ms` with a reading every 2 s, of a house that takes `house_w`.
    fn feed(&mut self, ms: u64, house_w: i32) {
        while self.at() < ms {
            self.read(house_w + self.h.ctl.gg_ma.unwrap_or(0) * 230 / 1_000);
            self.advance((ms - self.at()).min(2_000));
        }
    }

    fn frames(&self) -> Vec<&str> {
        self.h.control_frames_from(self.from)
    }

    fn sent(&self, body: &str) -> Option<u64> {
        let i = self.h.index_of(self.from, body)?;
        Some(self.h.sent[i].at_ms - self.on)
    }

    /// The charge starts again at 6 A, then goes up.
    fn restarts_at_6_a(mut self, house_w: i32, what: &str) -> Supply {
        while self.sent("FE").is_none() {
            assert!(self.at() < 400_000, "{what}: {:?}", self.frames());
            self.feed(self.at() + 2_000, house_w);
        }
        self.feed(self.at() + 150_000, house_w);
        let frames = self.frames();
        let (fe, len) = (
            frames.iter().position(|f| *f == "FE").unwrap(),
            frames.len(),
        );
        assert_eq!(frames[fe - 1], "SC 6 V", "{what}: {frames:?}");
        assert!(
            len > fe + 1 && self.h.ctl.capacity_a > 6,
            "{what}: {frames:?}"
        );
        assert_eq!(self.h.count(self.from, "FS"), 1, "{what}: {frames:?}");
        self
    }
}

/// The spec's "Old reading received after the fall to 6 A", to its `$FE`.
#[test]
fn scenario_old_reading_received_after_the_fall_to_6_a() {
    let mut supply = Supply::on(60);
    supply.h.grid.as_mut().unwrap().settings.refresh_delay_s = 90;
    supply.advance(27_000);
    assert_eq!(supply.h.shedding_cap_ma(), Some(6_000));
    supply.read(10_360);
    // The turn that takes it: the current of the pause counts from the next one.
    supply.h.hand_over_grid();
    supply.h.ch.handle_tick(supply.h.now);
    assert_eq!(supply.h.shedding_cap_ma(), Some(86));
    supply.advance(3_000);
    assert_eq!(supply.h.ctl.state, 0xFE);
    supply.feed(40_000, 3_000);
    assert!(supply.h.shedding_cap_ma().unwrap() <= 86);
    tell(&mut supply.h, false);
    supply.h.advance(1);
    assert_eq!(supply.h.shedding_cap_ma(), Some(6_000));
    let supply = supply.restarts_at_6_a(3_000, "old reading");
    let frames = supply.frames();
    assert_eq!(frames[..4], ["SC 6 V", "FS", "SC 6 V", "FE"]);
    // Both the dwell and the minimum off time.
    assert!(supply.sent("FE").unwrap() >= 40_000 + DWELL_MS);
    assert!(supply.sent(frames[4]).unwrap() >= 40_000 + FILTER_MS);
}

/// The signal goes off after step 1, and a reading from before it arrives around that moment.
#[test]
fn scenario_old_reading_received_just_after_the_signal() {
    for (off_ms, back_ms) in [(25_000, 30_000), (27_000, 30_000), (25_000, 40_000)] {
        let mut supply = Supply::on(60);
        supply.h.grid.as_mut().unwrap().settings.refresh_delay_s = 90;
        for at in [25_000, 26_000, 27_000] {
            supply.advance(at - supply.at());
            if at == off_ms {
                tell(&mut supply.h, false);
            } else if at == 26_000 {
                supply.read(9_060);
            }
        }
        supply.advance(back_ms - 27_000);
        assert_eq!(supply.h.ctl.state, 0xFE, "{off_ms}");
        let supply = supply.restarts_at_6_a(1_700, "late reading");
        let frames = supply.frames();
        assert_eq!(frames[..4], ["SC 6 V", "FS", "SC 6 V", "FE"]);
        assert!(supply.sent("FE").unwrap() >= back_ms + DWELL_MS);
        assert!(supply.sent(frames[4]).unwrap() >= back_ms + FILTER_MS);
    }
}

/// S9: whatever the filter, the relay closes at 6 A after every pause under the signal, at any
/// moment of its end.
#[test]
fn scenario_restart_at_6_a_with_a_short_filter() {
    for rise_filter_s in [0, 10, 30, 60] {
        // No reading: the signal pauses the charge itself.
        for off_ms in (40_000..46_000).step_by(375) {
            let mut supply = Supply::on(rise_filter_s);
            supply.advance(35_000);
            assert_eq!(supply.h.ctl.state, 0xFE);
            supply.feed(off_ms, 1_700);
            tell(&mut supply.h, false);
            supply.restarts_at_6_a(1_700, &format!("pause, {rise_filter_s} s, {off_ms}"));
        }
        // A reading pauses it, before or after step 1, and the signal ends at once or later.
        for over_ms in [3_000, 14_000, 20_000] {
            for off_ms in (over_ms + 250..over_ms + 8_000).step_by(375) {
                let mut supply = Supply::on(rise_filter_s);
                supply.feed(over_ms, 500);
                supply.read(16_500);
                supply.advance(250);
                supply.feed(off_ms, 1_700);
                tell(&mut supply.h, false);
                let what = format!("reading at {over_ms}, {rise_filter_s} s, {off_ms}");
                supply.restarts_at_6_a(1_700, &what);
            }
        }
    }
}

/// The line loses the frames before the start, or the start itself.
#[test]
fn a_lost_frame_does_not_raise_the_restart() {
    for lost in ["SC", "GS", "FE"] {
        let mut supply = Supply::on(0);
        supply.advance(35_000);
        supply.feed(45_000, 1_700);
        tell(&mut supply.h, false);
        supply.feed(81_000, 1_700);
        assert_eq!(supply.sent("FE"), None);
        supply.h.ctl.override_next(lost, Override::Mute);
        supply.restarts_at_6_a(1_700, lost);
    }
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
