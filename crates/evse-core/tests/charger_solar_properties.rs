//! Solar charging on the charger under random sun, meters, commands, wakes and faults (change
//! `m2-solar-divert`): INV1, INV4 to INV7, INV11, INV13 and INV15 to INV17 (task 3.3 and 3.4). The
//! oracle knows the readings given on each topic, what the car drew and the commands, not the state of the cap.
mod charger_support;
#[path = "../../rapi/tests/link_support/mod.rs"]
mod link_support;

use std::cell::RefCell;

use charger_support::config;
use charger_support::house::{controller, option_on, House, Sun};
use evse_core::charger::{Command, Mode};
use evse_core::shedding::{
    ev_current::{HIGH_WINDOW_MS, METER_SILENT_MS},
    Settings as Shedding,
};
use evse_core::solar::{Battery, Reference, Settings};
use link_support::{Cause, Override};
use proptest::prelude::*;
use proptest::test_runner::{TestError, TestRunner};

const DELAY_MS: u64 = Shedding::DISABLED.refresh_delay_s as u64 * 1_000;
/// The longest step of [`House::run_with`].
const STEP_MS: u64 = 500;
const START_MAX_MS: u64 = 15_000;
const DOUBT_MS: u64 = 15_000;
const GG_PERIOD_MS: u64 = 1_000;
/// Nova has read a state that lasts for longer, some replies lost.
const STATE_KNOWN_MS: u64 = 20_000;
/// For how long the current of before may still count.
const FOLLOW_MS: u64 = 15_000;

#[derive(Clone, Copy, Debug)]
enum Op {
    Run(u64),
    Sun(Sun, u64),
    /// What the battery gives.
    Discharge(Sun, u64),
    /// The messages of one topic, the battery's or the other, say by turns no sun and 4 kW.
    Turns(bool, u8),
    /// The sun falls to this while nothing is drawn, and the car draws again this long after.
    LateCar(i32, u64),
    Cmd(Command),
    Press,
    LocalWake,
    ConsoleWake,
    /// A fault, ended by the controller this long after.
    Fault(u64),
    /// No pilot is read for this long: a wake stays in 0x00.
    Stuck(u64),
    Reboot,
    /// The next frames of this kind get no reply.
    Mute(&'static str, u8),
    /// The car takes what it is offered, or is full.
    Car(bool),
    /// A vehicle is there or not.
    Plug(bool),
    /// Mode Solar is chosen without a vehicle, which comes this long after.
    PlugAfterSolar(u64),
    /// `$GG` has a value or not.
    GgLost(bool),
    Accepted(u32),
    Hold(u16),
    Battery(Battery),
    Reference(Reference),
    Phases(u8),
    PowerLimit(Option<u32>),
    Restart,
}

fn sun() -> impl Strategy<Value = Sun> {
    prop_oneof![
        5 => (1_400i32..5_000).prop_map(Sun::Spare),
        4 => (-2_000i32..1_379).prop_map(Sun::Spare),
        1 => Just(Sun::Bad),
        1 => Just(Sun::Silent),
    ]
}

fn discharge() -> impl Strategy<Value = Sun> {
    prop_oneof![
        3 => Just(Sun::Spare(0)),
        6 => (-3_000i32..3_000).prop_map(Sun::Spare),
        1 => Just(Sun::Bad),
        1 => Just(Sun::Silent),
    ]
}

fn battery() -> impl Strategy<Value = Battery> {
    prop_oneof![
        Just(Battery::None),
        Just(Battery::CarFirst),
        Just(Battery::BatteryFirst)
    ]
}

fn reference() -> impl Strategy<Value = Reference> {
    prop_oneof![5 => Just(Reference::Grid), 1 => Just(Reference::SolarPower)]
}

fn op() -> impl Strategy<Value = Op> {
    let mode = prop_oneof![4 => Just(Mode::Solar), 1 => Just(Mode::Off), 1 => Just(Mode::Normal)];
    prop_oneof![
        8 => (sun(), 1_000u64..250_000).prop_map(|(sun, ms)| Op::Sun(sun, ms)),
        3 => (discharge(), 1_000u64..250_000).prop_map(|(power, ms)| Op::Discharge(power, ms)),
        1 => (any::<bool>(), 4u8..12).prop_map(|(battery, times)| Op::Turns(battery, times)),
        1 => (0i32..1_379, 500u64..12_000).prop_map(|(w, ms)| Op::LateCar(w, ms)),
        4 => (1_000u64..60_000).prop_map(Op::Run),
        2 => mode.prop_map(|m| Op::Cmd(Command::SetMode(m))),
        2 => prop_oneof![Just(Command::Pause), Just(Command::Resume), Just(Command::Resume)].prop_map(Op::Cmd),
        1 => (6_000u32..32_000).prop_map(|limit_ma| Op::Cmd(Command::SetPermanentLimit { limit_ma })),
        1 => Just(Op::Press),
        2 => Just(Op::LocalWake),
        1 => Just(Op::ConsoleWake),
        1 => (0u64..20_000).prop_map(Op::Fault),
        1 => (0u64..40_000).prop_map(Op::Stuck),
        1 => Just(Op::Reboot),
        2 => (prop_oneof![Just("FE"), Just("SC"), Just("GS"), Just("FS")], 1u8..3).prop_map(|(n, k)| Op::Mute(n, k)),
        1 => any::<bool>().prop_map(Op::Car),
        2 => any::<bool>().prop_map(Op::Plug),
        1 => (0u64..60_000).prop_map(Op::PlugAfterSolar),
        1 => any::<bool>().prop_map(Op::GgLost),
        1 => (0u32..2_000).prop_map(Op::Accepted),
        1 => prop_oneof![Just(0u16), 0u16..600].prop_map(Op::Hold),
        1 => battery().prop_map(Op::Battery),
        1 => reference().prop_map(Op::Reference),
        1 => prop_oneof![Just(1u8), Just(3u8)].prop_map(Op::Phases),
        1 => proptest::option::of(2_000u32..12_000).prop_map(Op::PowerLimit),
        1 => Just(Op::Restart),
    ]
}

/// The car stops just as a rise is due: the rise that 60 s allowed still comes, nothing more.
#[test]
fn a_car_that_stops_as_the_current_rises() {
    let ops = [
        Op::Accepted(1_361),
        Op::PowerLimit(None),
        Op::Fault(10_313),
        Op::Sun(Sun::Spare(1_400), 144_684),
        Op::Reboot,
        Op::Sun(Sun::Spare(3_680), 213_998),
        Op::Car(false),
        Op::Sun(Sun::Spare(1_400), 1_000),
    ];
    let plan = Plan {
        power_ms: 1_000,
        hold_s: 0,
        reference: Reference::Grid,
        battery: Battery::None,
        battery_ms: 10_000,
        offset_ms: 0,
    };
    if let Err(e) = run_ops(plan, &ops) {
        panic!("{e}");
    }
}

/// The car stops as `$GG` is lost: its last current counts until `$GG` is silent, and a rise due in
/// that time counts it.
#[test]
fn a_car_that_stops_as_its_current_is_lost() {
    let ops = [
        Op::Turns(false, 11),
        Op::Discharge(Sun::Bad, 110_078),
        Op::Turns(false, 4),
        Op::Run(4_583),
        Op::Discharge(Sun::Spare(0), 58_334),
        Op::Car(false),
        Op::GgLost(true),
        Op::Discharge(Sun::Spare(91), 1_998),
    ];
    let plan = Plan {
        power_ms: 1_000,
        hold_s: 300,
        reference: Reference::Grid,
        battery: Battery::CarFirst,
        battery_ms: 1_000,
        offset_ms: 0,
    };
    if let Err(e) = run_ops(plan, &ops) {
        panic!("{e}");
    }
}

/// The settings and the two topics at the start of a run.
#[derive(Clone, Copy, Debug)]
struct Plan {
    power_ms: u64,
    hold_s: u16,
    reference: Reference,
    battery: Battery,
    battery_ms: u64,
    offset_ms: u64,
}

prop_compose! {
    fn plan()(
        power_ms in period_ms(),
        hold_s in prop_oneof![Just(0u16), Just(300), 0u16..600],
        reference in reference(),
        battery in battery(),
        battery_ms in period_ms(),
        offset in 0u64..1_000,
    ) -> Plan {
        let offset_ms = battery_ms * offset / 1_000;
        Plan { power_ms, hold_s, reference, battery, battery_ms, offset_ms }
    }
}

fn period_ms() -> impl Strategy<Value = u64> {
    prop_oneof![Just(1_000u64), Just(10_000), 1_000u64..120_000]
}

/// The two topics, by index: the grid power or the solar power for the car, then the battery.
const TOPICS: [usize; 2] = [0, 1];

/// One or two messages of the same moment, and the newest value of each topic after them.
#[derive(Clone, Copy, Debug)]
struct Reading {
    at: u64,
    new: [bool; 2],
    /// Receipt and value in W, `None` for a bad one.
    newest: [Option<(u64, Option<i32>)>; 2],
}

/// What the targets are computed with.
#[derive(Clone, Copy, PartialEq)]
struct Basis {
    reference: Reference,
    battery: Battery,
    accepted_w: u32,
    phases: u8,
}

impl Basis {
    fn needs(&self, topic: usize) -> bool {
        topic == 0 || self.reference == Reference::Grid && self.battery != Battery::None
    }

    fn battery_first(&self) -> bool {
        self.needs(1) && self.battery == Battery::BatteryFirst
    }

    fn accepted_w(&self) -> i64 {
        if self.battery_first() {
            0
        } else {
            i64::from(self.accepted_w)
        }
    }

    /// The needed messages of `r`.
    fn has_new(&self, r: &Reading) -> bool {
        r.new[0] || r.new[1] && self.needs(1)
    }

    /// What is there for the car, W: `None` with a bad or missing value.
    fn spare_w(&self, r: &Reading) -> Option<i32> {
        let value = |topic: usize| r.newest[topic]?.1;
        let power_w = value(0)?;
        Some(match (self.reference, self.battery) {
            (Reference::SolarPower, _) => power_w.max(0),
            (Reference::Grid, Battery::None) => power_w,
            (Reference::Grid, Battery::CarFirst) => power_w - value(1)?,
            (Reference::Grid, Battery::BatteryFirst) => power_w - value(1)?.max(0) - 200,
        })
    }

    /// mA that the sun alone, or 6 A with the accepted power, allows a car that draws nothing.
    fn target(&self, spare_w: i32) -> i64 {
        let ma = |w: i64| w * 1_000 / 230 / i64::from(self.phases);
        let spare_w = i64::from(spare_w);
        ma(spare_w).max(ma(spare_w + self.accepted_w()).min(6_000))
    }
}

/// What the car drew, mA, from `from` to `to`: the least and the most.
fn drawn(house: &House, from: u64, to: u64) -> (u32, u32) {
    let before = house.car.iter().rev().skip_while(|c| c.0 > to);
    before
        .take_while(|c| c.0 >= from)
        .fold((u32::MAX, 0), |(least, most), c| {
            (least.min(c.1), most.max(c.1))
        })
}

#[derive(Clone, Copy, Debug, Default)]
struct Reached {
    starts: usize,
    starts_on_two_topics: usize,
    holds: usize,
    paused_by_hold: usize,
    wakes_at_night: usize,
    resumed_without_sun: usize,
    entered_empty: usize,
}

/// What the oracle follows from step to step.
struct Oracle {
    /// The last time something else than the sun allowed no proof: a restart, another mode, a
    /// change of what the targets are computed with.
    unproven_until: u64,
    basis: Basis,
    readings: Vec<Reading>,
    cap: Option<u32>,
    sent: usize,
    /// The first reading that was certainly not enough, or the moment a reading was missing.
    bad_since: Option<u64>,
    /// The first turn with a reading that was not enough but bought nothing, since the last that may
    /// have been enough: Nova counts from the turn that judges a reading, not from its receipt.
    doubt_since: Option<u64>,
    /// The end of the last doubt that no enough reading ended.
    doubt_ended: u64,
    /// The first reading of the first topic since that may have been enough.
    good_since: Option<u64>,
    longest_hold_ms: u64,
    judged: usize,
    /// The readings until then were of a charger with another phase count.
    other_phases_until: Option<u64>,
    /// The first `$FE` or `$SB` since the cap was last 0.
    woken_at: Option<u64>,
    asleep_since: Option<u64>,
    /// The last time that `$GG` had no value.
    gg_lost_at: Option<u64>,
    /// The controller is awake without a vehicle since then.
    empty_since: Option<u64>,
    /// Mode Solar was entered then without a vehicle: the cap has to be 0 first.
    entered_empty: Option<u64>,
    open_since: Option<u64>,
    reached: Reached,
}

impl Oracle {
    fn new(house: &House) -> Oracle {
        Oracle {
            unproven_until: house.h.now,
            basis: Basis {
                reference: Reference::Grid,
                battery: Battery::None,
                accepted_w: 0,
                phases: 0,
            },
            readings: Vec::new(),
            cap: None,
            sent: 0,
            bad_since: None,
            doubt_since: None,
            doubt_ended: 0,
            good_since: None,
            longest_hold_ms: 0,
            judged: 0,
            other_phases_until: None,
            woken_at: None,
            asleep_since: None,
            gg_lost_at: None,
            empty_since: None,
            entered_empty: None,
            open_since: None,
            reached: Reached::default(),
        }
    }

    /// The messages of this step, joined by their time.
    fn receive(&mut self, house: &House) {
        let none = Vec::new();
        let batteries = house.battery.as_ref().map_or(&none, |b| &b.readings);
        let topics = [&house.readings, batteries];
        loop {
            let newest = self.readings.last().map_or([None; 2], |r| r.newest);
            let next = TOPICS.map(|topic| {
                let after = newest[topic].map_or(0, |(at, _)| at + 1);
                let fresh = topics[topic].iter().rev().take_while(|r| r.0 >= after);
                fresh.last()
            });
            let Some(at) = next.iter().flatten().map(|r| r.0).min() else {
                return;
            };
            let new = next.map(|r| r.is_some_and(|r| r.0 == at));
            self.readings.push(Reading {
                at,
                new,
                newest: TOPICS.map(|t| if new[t] { next[t].copied() } else { newest[t] }),
            });
        }
    }

    /// The place of the reading before the newest one of each needed topic.
    fn proof(&self) -> Option<usize> {
        let needed = TOPICS.into_iter().filter(|&topic| self.basis.needs(topic));
        let before = needed.map(|topic| {
            let mut readings = self.readings.iter().enumerate().rev();
            let newest = readings.by_ref().find(|(_, r)| r.new[topic]);
            newest.and(readings.find(|(_, r)| r.new[topic]).map(|(n, _)| n))
        });
        before.min().flatten()
    }

    /// The needed readings since `from`, the one in force then included, and since the one before the
    /// newest of each needed topic.
    fn proof_since(&self, from: u64) -> Option<impl Iterator<Item = &Reading>> {
        let needed = |r: &&Reading| self.basis.has_new(r);
        let in_force = |r: &Reading| r.at <= from && self.basis.has_new(r);
        let proof = self.proof()?;
        let first = self.readings.iter().rposition(in_force).unwrap_or(proof);
        Some(self.readings[first.min(proof)..].iter().filter(needed))
    }

    /// The readings of [`Self::proof_since`] all allowed 6 A. No topic had a gap since its last reading at
    /// `from`, nor up to `until`.
    fn sunny_since(&self, from: u64, until: u64) -> bool {
        let Some(mut proof) = self.proof_since(from) else {
            return false;
        };
        let enough = proof.all(|r| {
            let spare_w = self.basis.spare_w(r);
            spare_w.is_some_and(|w| self.basis.target(w) >= 6_000)
        });
        let unbroken = |topic: usize| {
            let mut next = until;
            for r in self.readings.iter().rev().filter(|r| r.new[topic]) {
                if next.saturating_sub(r.at) > DELAY_MS {
                    return false;
                }
                if r.at <= from {
                    return true;
                }
                next = r.at;
            }
            false
        };
        let mut needed = TOPICS.into_iter().filter(|&topic| self.basis.needs(topic));
        enough && needed.all(unbroken)
    }

    fn end_doubt(&mut self, at: u64) {
        if let Some(since) = self.doubt_since.take() {
            self.bad_since.get_or_insert(since);
            self.doubt_ended = at.min(since + DOUBT_MS);
        }
    }

    fn step(&mut self, house: &House) -> Result<(), TestCaseError> {
        let now = house.h.now;
        let s = house.h.ch.state(now);
        let settings = house.h.grid.as_ref().unwrap().solar;
        let cap = house.h.solar_cap_ma();
        prop_assert_eq!(cap.is_some(), s.settings.mode == Mode::Solar);
        for other in s.caps.iter().filter_map(|c| c.state.value_ma()) {
            // INV7.
            prop_assert!(s.permitted_ma <= other);
        }
        let basis = Basis {
            reference: settings.reference,
            battery: settings.battery,
            accepted_w: settings.accepted_w,
            phases: house.h.ch.config().installer_phases,
        };
        let changed = basis != self.basis;
        let known = self.readings.len();
        if basis.phases != self.basis.phases {
            self.other_phases_until = self.readings.last().map(|r| r.at);
        }
        self.basis = basis;
        if changed || cap.is_none() {
            self.unproven_until = now;
            // The newest reading is judged again, by the new settings or the new mode. It may be
            // too low now, but proves nothing.
            self.judged = known.saturating_sub(1);
            self.good_since = None;
        }
        if house.gg_lost {
            self.gg_lost_at = Some(now);
        }
        self.empty_since = if house.h.ctl.state == 0x01 {
            self.empty_since.or(Some(now))
        } else {
            None
        };
        if changed || cap.is_none() {
            let known = |at| now - at > STATE_KNOWN_MS;
            self.entered_empty = self.empty_since.is_some_and(known).then_some(now);
        }
        if let Some(entered) = self.entered_empty.filter(|_| cap.is_some()) {
            if cap == Some(0) {
                self.reached.entered_empty += 1;
                self.entered_empty = None;
            } else if self.empty_since.is_none() {
                self.entered_empty = None;
            } else {
                prop_assert!(now - entered <= 1_500, "{cap:?} without a vehicle at {now}");
            }
        }
        self.receive(house);
        if cap.is_none() {
            self.bad_since = None;
            self.doubt_since = None;
        }
        let first_wake = house.h.wakes_from(self.sent).next();

        // The readings of this step.
        let mut low = false;
        for n in self.judged..self.readings.len() {
            let r = self.readings[n];
            let again = n < known;
            // The current that is in the reading, and any that may be taken for it: of the last
            // seconds before it, and until it was judged.
            let power_at = r.newest[0].map_or(r.at, |(at, _)| at);
            if !again && !basis.has_new(&r) || Some(power_at) <= self.other_phases_until {
                continue;
            }
            let drew = house.car.iter().rev().find(|c| c.0 <= power_at);
            let drew_ma = drew.map_or(0, |c| c.1);
            // A `$GG` that is lost keeps its last value as long, from when it was measured. Once it
            // is back, that value stays in the window of the highest current, however old it is.
            let late_ms = if house.gg_lost {
                GG_PERIOD_MS + STEP_MS
            } else {
                0
            };
            let recent = drawn(house, power_at.saturating_sub(FOLLOW_MS + late_ms), now);
            let is_back = |at| !house.gg_lost && power_at <= at + HIGH_WINDOW_MS + 2 * GG_PERIOD_MS;
            let highest_ma = if self.gg_lost_at.is_some_and(is_back) {
                32_000
            } else {
                recent.1.max(drew_ma)
            };
            let car_mw = |ma: u32| i64::from(ma) * 230 * i64::from(basis.phases);
            let by_grid = basis.reference == Reference::Grid;
            let spare_w = basis.spare_w(&r);
            let certainly_not = spare_w.is_none_or(|w| {
                let extra_mw = car_mw(highest_ma) - car_mw(drew_ma);
                let may_be = i64::from(w) + if by_grid { extra_mw / 1_000 } else { 0 };
                basis.target(w) < 6_000 && basis.target(may_be as i32) < 6_000
            });
            // New settings act at the next turn, which may not have come yet.
            low = certainly_not && !again;
            let buys = spare_w.is_none_or(|w| {
                !by_grid || car_mw(drew_ma) - i64::from(w) * 1_000 > basis.accepted_w() * 1_000
            });
            if certainly_not {
                self.doubt_since.get_or_insert(now);
                self.good_since = None;
                if buys {
                    self.end_doubt(r.at);
                }
            } else if !again {
                if r.new[0] {
                    self.doubt_since = None;
                    self.good_since.get_or_insert(r.at);
                }
                let steady = |since: u64| {
                    let mut needed = TOPICS.into_iter().filter(|&topic| basis.needs(topic));
                    needed.all(|topic| r.newest[topic].is_some_and(|(at, _)| at >= since + 60_000))
                };
                if self.good_since.is_some_and(steady) {
                    self.bad_since = None;
                }
            }
        }
        self.judged = self.readings.len();
        // A reading at the very end of a doubt still ends it: the next step has it.
        if self.doubt_since.is_some_and(|at| now > at + DOUBT_MS) {
            self.end_doubt(now);
        }
        // INV17, and the fall to 6 A of any other low reading.
        prop_assert!(!low || cap.is_none_or(|ma| ma <= 6_000), "{cap:?} at {now}");
        // The oldest of the newest good values that are needed.
        let needed = TOPICS.into_iter().filter(|&topic| basis.needs(topic));
        let good_at = |topic: usize| {
            let (at, value) = self.readings.last()?.newest[topic]?;
            value.map(|_| at)
        };
        let newest = needed.map(good_at).min().flatten();
        let live = newest.is_some_and(|at| now - at <= DELAY_MS);
        if !live {
            self.doubt_since.get_or_insert(now);
            self.end_doubt(now);
            self.good_since = None;
        }

        let first_pause = house.h.index_of(self.sent, "FS");
        let paused_first =
            first_pause.is_some_and(|fs| (self.sent..fs).all(|i| !house.h.is_wake(i)));
        // A pause ends the start before it.
        if paused_first {
            self.woken_at = None;
        }
        // Nova's own wakes in this step.
        if let Some(wake) = first_wake.filter(|_| cap.is_some()) {
            if self.woken_at.is_none() {
                // INV15.
                let from = wake.at_ms.saturating_sub(60_000);
                prop_assert!(
                    self.sunny_since(from, wake.at_ms),
                    "{} at {}",
                    wake.body,
                    wake.at_ms
                );
                prop_assert!(
                    self.unproven_until <= from + STEP_MS,
                    "unproven {} at {}",
                    wake.body,
                    wake.at_ms
                );
                self.woken_at = Some(wake.at_ms);
                self.reached.starts += 1;
                self.reached.starts_on_two_topics += usize::from(basis.needs(1));
            }
        }
        if first_pause.is_some() && !paused_first {
            self.woken_at = None;
        }
        // INV9: only a decision taken since the gates opened spares the dwell.
        let open = s.closed.is_empty();
        if let Some(wake) = first_wake {
            let since = self.open_since.unwrap_or(now);
            let decided = house.h.resumes.iter().any(|r| *r + STEP_MS >= since);
            prop_assert!(
                decided
                    || wake.at_ms + STEP_MS >= since + 30_000
                    || !matches!(wake.body.as_str(), "FE"),
                "{} at {}, open since {since}",
                wake.body,
                wake.at_ms
            );
        }
        self.open_since = if open {
            self.open_since.or(Some(now))
        } else {
            None
        };
        self.sent = house.h.sent.len();

        let asleep = matches!(house.h.ctl.state, 0x00 | 0xFE);
        self.asleep_since = if asleep {
            self.asleep_since.or(Some(now))
        } else {
            None
        };

        if let Some(cap) = cap {
            prop_assert!(settings.enabled || cap == 0);
            if cap > 0 && self.cap == Some(0) {
                // INV5, INV13 and INV16.
                let from = now.saturating_sub(60_000);
                prop_assert!(self.sunny_since(from, now), "opened at {now}");
                prop_assert!(self.unproven_until <= from + STEP_MS, "opened at {now}");
                self.bad_since = None;
                self.doubt_since = None;
            }
            if cap > 6_000 && self.cap.is_some_and(|before| before < cap) {
                // INV1.
                let proof = self.proof_since(now.saturating_sub(60_000));
                let highest = proof.into_iter().flatten().map(|r| {
                    // `$GG` still shows a car that stopped a moment ago, for longer if it is lost.
                    let at = r.newest[0].map_or(r.at, |(at, _)| at);
                    let lost = |lost_at| at <= lost_at + METER_SILENT_MS;
                    let late_ms = if self.gg_lost_at.is_some_and(lost) {
                        METER_SILENT_MS
                    } else {
                        GG_PERIOD_MS
                    };
                    let shown = drawn(house, at.saturating_sub(late_ms + STEP_MS), now);
                    let gone_w = shown.1.saturating_sub(shown.0) * 230 * u32::from(basis.phases);
                    let gone_w = match basis.reference {
                        Reference::Grid => gone_w as i32 / 1_000,
                        Reference::SolarPower => 0,
                    };
                    basis.spare_w(r).map_or(0, |w| basis.target(w + gone_w))
                });
                let highest = highest.min().unwrap_or(0);
                prop_assert!(
                    live && i64::from(cap) <= highest,
                    "{cap} mA at {now}, {highest} mA of sun"
                );
            }
            // A turn comes each second at least.
            if !newest.is_some_and(|at| now - at <= DELAY_MS + 1_000) {
                // INV4.
                prop_assert!(cap <= 6_000, "{cap} mA without a reading at {now}");
                let started = self.woken_at.is_some_and(|at| now - at <= START_MAX_MS);
                let long_asleep = self.asleep_since.is_some_and(|at| now - at > 6_000);
                prop_assert!(
                    cap == 0 || started || !long_asleep,
                    "{cap} mA asleep at {now}"
                );
            }
            if cap == 0 {
                self.woken_at = None;
                if matches!(self.cap, Some(6_000))
                    && self.bad_since.is_some_and(|at| now - at > 1_000)
                {
                    self.reached.paused_by_hold += 1;
                }
            }
            // INV6.
            let hold_ms = u64::from(settings.hold_s) * 1_000;
            if let Some(since) = self.bad_since {
                self.longest_hold_ms = self.longest_hold_ms.max(hold_ms);
                let start_ends = self.woken_at.map_or(0, |at| at + START_MAX_MS + STEP_MS);
                let until = (since + self.longest_hold_ms).max(start_ends);
                let until = until.max(self.doubt_ended);
                prop_assert!(
                    cap == 0 || now <= until,
                    "{cap} mA at {now}, no sun since {since}, until {until}"
                );
                self.reached.holds += usize::from(cap == 6_000);
            } else {
                self.longest_hold_ms = hold_ms;
            }
        } else {
            // A start of mode Normal goes on in mode Solar.
            self.woken_at = first_wake.map(|w| w.at_ms).or(self.woken_at);
        }
        self.cap = cap;
        Ok(())
    }
}

fn run_ops(plan: Plan, ops: &[Op]) -> Result<Reached, TestCaseError> {
    let settings = Settings {
        hold_s: plan.hold_s,
        reference: plan.reference,
        battery: plan.battery,
        ..option_on()
    };
    let mut house = House::with(
        config(),
        settings,
        Mode::Solar,
        Sun::Spare(2_500),
        controller(),
    )
    .with_every_topic(plan.battery_ms, plan.offset_ms);
    house.period_ms = plan.power_ms;
    house.start();
    let mut oracle = Oracle::new(&house);
    let mut result = Ok(());
    let mut run = |house: &mut House, oracle: &mut Oracle, ms: u64| {
        house.run_with(ms, |house| {
            if result.is_ok() {
                result = oracle.step(house);
            }
        });
        result.clone()
    };
    run(&mut house, &mut oracle, 150_000)?;
    for &op in ops {
        match op {
            Op::Run(ms) => run(&mut house, &mut oracle, ms)?,
            Op::Sun(sun, ms) => {
                house.sun = sun;
                run(&mut house, &mut oracle, ms)?;
            }
            Op::Discharge(power, ms) => {
                house.battery.as_mut().unwrap().power = power;
                run(&mut house, &mut oracle, ms)?;
            }
            Op::Turns(battery, times) => {
                let steady = Sun::Spare(0);
                house.sun = steady;
                house.battery.as_mut().unwrap().power = steady;
                for n in 0..times {
                    let on = n % 2 == 1;
                    let ms = if battery {
                        let battery = house.battery.as_mut().unwrap();
                        battery.power = Sun::Spare(if on { -4_000 } else { 0 });
                        battery.period_ms
                    } else {
                        house.sun = Sun::Spare(if on { 4_000 } else { 0 });
                        house.period_ms
                    };
                    run(&mut house, &mut oracle, ms)?;
                }
            }
            Op::LateCar(w, ms) => {
                house.car_max_ma = 0;
                run(&mut house, &mut oracle, 2_000)?;
                house.sun = Sun::Spare(w);
                let read = house.readings.len();
                for _ in 0..240 {
                    if house.readings.len() > read {
                        break;
                    }
                    run(&mut house, &mut oracle, 500)?;
                }
                run(&mut house, &mut oracle, ms)?;
                house.car_max_ma = 32_000;
                run(&mut house, &mut oracle, 20_000)?;
            }
            Op::Cmd(cmd) => {
                let accepted = house.h.command(cmd).is_ok();
                if accepted && cmd == Command::Resume && house.h.waits_for_sun() {
                    oracle.reached.resumed_without_sun += 1;
                }
            }
            Op::Press => {
                let bytes = house.h.ctl.press_button(house.h.now, false);
                house.h.inject(&bytes);
            }
            Op::LocalWake => {
                if house.h.ctl.wake_locally(house.h.now, Cause::Own)
                    && house.h.solar_cap_ma() == Some(0)
                {
                    oracle.reached.wakes_at_night += 1;
                }
            }
            Op::ConsoleWake => {
                let _ = house.h.console("$FE");
            }
            Op::Fault(ms) => {
                if matches!(house.h.ctl.state, 0x01..=0x03 | 0xFE) && !house.h.ctl.boot_locked {
                    let at = house.h.ctl.enter_fault(house.h.now, 0x06);
                    house.h.inject(&at);
                    run(&mut house, &mut oracle, ms)?;
                    house.h.ctl.recover_through_zero(house.h.now);
                }
            }
            Op::Stuck(ms) => {
                let awake_state = house.h.ctl.awake_state;
                house.h.ctl.awake_state = 0x00;
                run(&mut house, &mut oracle, ms)?;
                house.h.ctl.awake_state = awake_state;
                if house.h.ctl.state == 0x00 && !house.h.ctl.boot_locked {
                    // The pilot is read at last.
                    house.h.ctl.state = 0xFF;
                    house.h.ctl.wake_locally(house.h.now, Cause::Own);
                }
            }
            Op::Reboot => {
                // It ends a start.
                oracle.woken_at = None;
                let bytes = house.h.ctl.boot(house.h.now, false);
                house.h.inject(&bytes);
            }
            Op::Mute(name, n) => {
                for _ in 0..n {
                    house.h.ctl.override_next(name, Override::Mute);
                }
            }
            Op::Car(takes) => house.car_max_ma = if takes { 32_000 } else { 0 },
            Op::Plug(there) => house.plug(there),
            Op::PlugAfterSolar(ms) => {
                house.plug(false);
                let _ = house.h.command(Command::SetMode(Mode::Normal));
                run(&mut house, &mut oracle, 60_000)?;
                let _ = house.h.command(Command::SetMode(Mode::Solar));
                run(&mut house, &mut oracle, ms)?;
                house.plug(true);
            }
            Op::GgLost(lost) => house.gg_lost = lost,
            Op::Accepted(w) => house.settings().accepted_w = w,
            Op::Hold(s) => house.settings().hold_s = s,
            Op::Battery(battery) => house.settings().battery = battery,
            Op::Reference(reference) => house.settings().reference = reference,
            Op::Phases(phases) => {
                let max_ma = house.h.installer_max_ma;
                house.h.set_installer(max_ma, phases);
            }
            Op::PowerLimit(limit_w) => {
                *house.shedding() = Shedding {
                    enabled: limit_w.is_some(),
                    power_limit_w: limit_w.unwrap_or(0),
                    rise_filter_s: 0,
                    ..Shedding::DISABLED
                }
            }
            Op::Restart => {
                let settings = house.h.ch.settings();
                house.h.restart_nova(settings);
                oracle.unproven_until = house.h.now;
                oracle.sent = house.h.sent.len();
                oracle.cap = None;
                oracle.woken_at = None;
                oracle.open_since = None;
            }
        }
        run(&mut house, &mut oracle, 1)?;
    }
    Ok(oracle.reached)
}

fn cases(least: u32) -> u32 {
    let asked = std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|n| n.parse().ok());
    asked.unwrap_or(least)
}

/// Longer by hand: `PROPTEST_CASES=20000`.
#[test]
fn property_only_steady_sun_starts_and_no_sun_ends_with_the_hold() {
    let cases = cases(400);
    let mut runner = TestRunner::new(ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::with_cases(cases)
    });
    let sum = RefCell::new(Reached::default());
    let strategy = (plan(), prop::collection::vec(op(), 5..40));
    let result = runner.run(&strategy, |(plan, ops)| {
        let r = run_ops(plan, &ops)?;
        let mut sum = sum.borrow_mut();
        sum.starts += r.starts;
        sum.starts_on_two_topics += r.starts_on_two_topics;
        sum.holds += r.holds;
        sum.paused_by_hold += r.paused_by_hold;
        sum.wakes_at_night += r.wakes_at_night;
        sum.resumed_without_sun += r.resumed_without_sun;
        sum.entered_empty += r.entered_empty;
        Ok(())
    });
    match result {
        Ok(()) => {}
        Err(TestError::Fail(reason, input)) => panic!("{reason}\n{input:?}"),
        Err(e) => panic!("{e}"),
    }
    let r = sum.into_inner();
    eprintln!("{cases} cases: {r:?}");
    let n = cases as usize;
    assert!(r.starts > n / 2 && r.starts_on_two_topics > n / 10, "{r:?}");
    assert!(r.holds > n && r.paused_by_hold > n / 10, "{r:?}");
    assert!(r.entered_empty > n / 10, "{r:?}");
    assert!(
        r.wakes_at_night > n / 10 && r.resumed_without_sun > n / 20,
        "{r:?}"
    );
}

/// Found by the property above (20,000 cases, seed 1). The low reading of 300040 is judged by the turn
/// of 300540, where its doubt begins. The good one of 315042 is judged by the turn of 315540, as the
/// 15 s end: in time.
#[test]
fn regression_good_reading_judged_as_the_doubt_ends() {
    let plan = Plan {
        power_ms: 7_501,
        hold_s: 0,
        reference: Reference::Grid,
        battery: Battery::CarFirst,
        battery_ms: 10_000,
        offset_ms: 0,
    };
    let ops = [
        Op::Plug(false),
        Op::Sun(Sun::Spare(1_400), 35_524),
        Op::Discharge(Sun::Spare(0), 6_103),
        Op::Sun(Sun::Spare(1_400), 100_909),
        Op::Turns(true, 4),
    ];
    if let Err(e) = run_ops(plan, &ops) {
        panic!("{e}");
    }
}
